//! Learns the push planner's scores from target/plan_data_*.bin (collect_plan) and measures,
//! on the last 20% of each file's picks (held out), how near the net's pick is to the planner's.
//!
//!   cargo run --release -p aoe-rl --bin train_plan -- [--epochs 60] [--hidden 256]
//!
//! Per held-out pick: regret = the true score of the way the net picks less the true best
//! (0: same as the planner); "top-k" = the planner's best is among the net's k best (what a
//! net-then-check-k planner would find). Compared with picking a way at random among those
//! the villager can get round for.

use aoe_rl::envs::hunt_group::{FEATURES, PLAN_ANGLES, PLAN_GRID, WAYS};
use aoe_rl::plan_net::PlanNet;
use aoe_rl::rng::Rng;
use burn::module::Module;
use burn::optim::{AdamConfig, GradientsParams};
use burn::tensor::activation::log_sigmoid;
use burn::tensor::{Device, Tensor, TensorData};

fn arg(args: &[String], n: &str, d: usize) -> usize {
    args.iter().position(|a| a == n).and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(d)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let epochs = arg(&args, "--epochs", 60);
    let hidden = arg(&args, "--hidden", 256);
    // Every target/plan_data_*.bin (one per collect_plan run); the last 20% of each is held out.
    let mut files: Vec<_> = std::fs::read_dir("target").unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("plan_data_") && n.to_string_lossy().ends_with(".bin"))).collect();
    files.sort();
    let row = FEATURES + WAYS;
    let mut all: Vec<f32> = Vec::new();
    let mut ends = Vec::new();
    for f in &files {
        let bytes = std::fs::read(f).unwrap();
        let rows = bytes.len() / 4 / row;
        all.extend(bytes[..rows * row * 4].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])));
        ends.push(all.len() / row);
        println!("{}: {rows} picks", f.display());
    }
    assert!(!files.is_empty(), "run collect_plan first");
    let n = all.len() / row;
    let aug = !args.iter().any(|a| a == "--no-aug");
    // Rows with no way the villager can get round for teach nothing about which way is best.
    let ways_of0 = |r: usize| if all[r * row] > 0.5 { PLAN_ANGLES as usize } else { WAYS };
    let rows: Vec<usize> = (0..n).filter(|&r| (0..ways_of0(r)).any(|w| !all[r * row + FEATURES + w].is_nan())).collect();
    let (mut train, mut test) = (Vec::new(), Vec::new());
    let mut start = 0;
    for &end in &ends {
        let mine: Vec<usize> = rows.iter().copied().filter(|&r| r >= start && r < end).collect();
        let cut = mine.len() * 4 / 5;
        train.extend_from_slice(&mine[..cut]);
        test.extend_from_slice(&mine[cut..]);
        start = end;
    }
    // The 7 other turns / mirrors of each training pick, appended.
    if aug {
        let base = train.clone();
        for t in 1..8 {
            for &r in &base {
                let x = sym(&all[r * row..(r + 1) * row], t);
                all.extend(x);
                train.push(all.len() / row - 1);
            }
        }
    }
    let all = all;
    let ways_of = |r: usize| if all[r * row] > 0.5 { PLAN_ANGLES as usize } else { WAYS };
    println!("{n} picks, {} with a way; train {} test {} (the later picks of each run)", rows.len(), train.len(), test.len());

    let dev = Device::flex();
    let ad = dev.clone().autodiff();
    let mut net = PlanNet::new(FEATURES, hidden, WAYS, &ad);
    let mut opt = AdamConfig::new().init();
    let batch = |idx: &[usize], d: &Device| {
        let b = idx.len();
        let mut x = Vec::with_capacity(b * FEATURES);
        let (mut y, mut ok, mut on) = (Vec::with_capacity(b * WAYS), Vec::with_capacity(b * WAYS), Vec::with_capacity(b * WAYS));
        for &r in idx {
            x.extend_from_slice(&all[r * row..r * row + FEATURES]);
            for w in 0..WAYS {
                let v = all[r * row + FEATURES + w];
                y.push(if v.is_nan() { 0.0 } else { v });
                ok.push(if v.is_nan() { 0.0 } else { 1.0 });
                on.push(if w < ways_of(r) { 1.0 } else { 0.0 });
            }
        }
        let t = |v: Vec<f32>, c: usize| Tensor::<2>::from_data(TensorData::new(v, [b, c]), d);
        (t(x, FEATURES), t(y, WAYS), t(ok, WAYS), t(on, WAYS))
    };
    let mut rng = Rng::new(1);
    let mb = 128;
    let t0 = std::time::Instant::now();
    for ep in 0..epochs {
        let mut order = train.clone();
        for i in (1..order.len()).rev() {
            order.swap(i, rng.below(i + 1));
        }
        let mut tot = 0.0;
        for chunk in order.chunks(mb) {
            let (x, y, ok, on) = batch(chunk, &ad);
            let (s, l) = net.forward(x);
            // Score error only where the way was tried and could be got round for; the
            // can-get-round guess on every way that exists.
            let mse = ((s - y).powi_scalar(2) * ok.clone()).sum() / ok.clone().sum().add_scalar(1e-6);
            let bce = ((log_sigmoid(l.clone()) * ok.clone() + log_sigmoid(l.neg()) * ok.neg().add_scalar(1.0)) * on.clone()).sum().neg() / on.sum();
            let loss = mse + bce;
            tot += loss.clone().into_scalar::<f32>();
            let g = GradientsParams::from_grads(loss.backward(), &net);
            net = opt.step(1e-3, net, g);
        }
        if ep % 10 == 9 || ep == epochs - 1 {
            println!("epoch {:>3}: train loss {:.3} ({:.0} s)", ep + 1, tot / (order.len() as f32 / mb as f32), t0.elapsed().as_secs_f64());
            evaluate(&net.valid(), &test, &batch, &all, row, &ways_of, &dev);
        }
    }
    // The env runs the net as plain arrays: check it gives what burn gives.
    let mlp = aoe_rl::plan_net::PlanMlp::from_net(&net.valid());
    let x = &all[test[0] * row..test[0] * row + FEATURES];
    let (s1, _) = net.valid().forward(Tensor::<2>::from_data(TensorData::new(x.to_vec(), [1, FEATURES]), &dev));
    let s1 = s1.into_data().try_to_vec::<f32>().unwrap();
    let (s2, _) = mlp.forward(x);
    let diff = s1.iter().zip(&s2).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    println!("plain-array net vs burn: largest difference {diff:.2e}");
    assert!(diff < 1e-3);
    if let Err(e) = net.valid().save_file("target/plan_net") {
        eprintln!("not saved: {e:?}");
    }
}

/// A pick turned by `t % 4` quarter turns, mirrored (y → -y) first when `t >= 4`: the
/// grid's tiles, the positions, and the ways (way k of a radius at angle k·30°) moved
/// alike. The map grid, A* and round sight look the same either way.
fn sym(r: &[f32], t: usize) -> Vec<f32> {
    let g = PLAN_GRID as usize;
    let h = (g / 2) as i32;
    let turn = |x: f32, y: f32| {
        let (mut x, mut y) = (x, if t >= 4 { -y } else { y });
        for _ in 0..t % 4 {
            (x, y) = (-y, x);
        }
        (x, y)
    };
    let mut o = r.to_vec();
    for i in (2..14).step_by(2) {
        let (x, y) = turn(r[i], r[i + 1]);
        o[i] = x;
        o[i + 1] = y;
    }
    for m in 0..4 {
        let at = 14 + m * g * g;
        for y in 0..g {
            for x in 0..g {
                let (nx, ny) = turn(x as f32 - h as f32, y as f32 - h as f32);
                let (nx, ny) = ((nx.round() as i32 + h) as usize, (ny.round() as i32 + h) as usize);
                o[at + ny * g + nx] = r[at + y * g + x];
            }
        }
    }
    let a = PLAN_ANGLES as usize;
    for w in 0..WAYS {
        let (ri, k) = (w / a, w % a);
        let k = if t >= 4 { (a - k) % a } else { k };
        let k = (k + (t % 4) * a / 4) % a;
        o[FEATURES + ri * a + k] = r[FEATURES + w];
    }
    o
}

#[allow(clippy::too_many_arguments)]
fn evaluate(
    net: &PlanNet,
    test: &[usize],
    batch: &dyn Fn(&[usize], &Device) -> (Tensor<2>, Tensor<2>, Tensor<2>, Tensor<2>),
    all: &[f32],
    row: usize,
    ways_of: &dyn Fn(usize) -> usize,
    dev: &Device,
) {
    let (x, _, _, _) = batch(test, dev);
    let (s, l) = net.forward(x);
    let s = s.into_data().try_to_vec::<f32>().unwrap();
    let l = l.into_data().try_to_vec::<f32>().unwrap();
    let (mut regret, mut regret_rand, mut bad_pick, mut ok_right, mut ok_n, mut mae, mut mae_n) = (0.0f64, 0.0f64, 0usize, 0usize, 0usize, 0.0f64, 0usize);
    let mut hit = [0usize; 4];
    let mut kreg = [0.0f64; 4];
    for (k, &r) in test.iter().enumerate() {
        let nw = ways_of(r);
        let truth: Vec<f32> = (0..nw).map(|w| all[r * row + FEATURES + w]).collect();
        let valid: Vec<usize> = (0..nw).filter(|&w| !truth[w].is_nan()).collect();
        let best = valid.iter().map(|&w| truth[w]).fold(f32::MAX, f32::min);
        let guess = |w: usize| s[k * WAYS + w];
        let can = |w: usize| l[k * WAYS + w] > 0.0;
        for w in 0..nw {
            ok_right += (can(w) == !truth[w].is_nan()) as usize;
            ok_n += 1;
            if !truth[w].is_nan() {
                mae += (guess(w) - truth[w]).abs() as f64;
                mae_n += 1;
            }
        }
        // The net's ranking: ways it thinks can be got round for, by guessed score.
        let mut rank: Vec<usize> = (0..nw).collect();
        rank.sort_by(|&a, &b| (!can(a)).cmp(&!can(b)).then(guess(a).total_cmp(&guess(b))));
        let pick = rank[0];
        if truth[pick].is_nan() {
            bad_pick += 1;
        } else {
            regret += (truth[pick] - best) as f64;
        }
        regret_rand += valid.iter().map(|&w| (truth[w] - best) as f64).sum::<f64>() / valid.len() as f64;
        for (i, kk) in [1usize, 2, 3, 5].iter().enumerate() {
            // Checking the net's k best on clones finds the best of them.
            let found = rank[..*kk].iter().filter(|&&w| !truth[w].is_nan()).map(|&w| truth[w]).fold(f32::MAX, f32::min);
            hit[i] += (found <= best + 0.05) as usize;
            kreg[i] += if found < f32::MAX { (found - best) as f64 } else { 4.0 };
        }
    }
    let n = test.len() as f64;
    println!(
        "  held out {}: can-get-round right {:.1}%, score error {:.2} tiles; net's pick: regret {:.2} tiles (random way {:.2}), can't get round {:.1}%; planner's best within net's top 1/2/3/5: {:.0}% {:.0}% {:.0}% {:.0}%",
        test.len(),
        ok_right as f64 / ok_n as f64 * 100.0,
        mae / mae_n as f64,
        regret / (n - bad_pick as f64),
        regret_rand / n,
        bad_pick as f64 / n * 100.0,
        hit[0] as f64 / n * 100.0,
        hit[1] as f64 / n * 100.0,
        hit[2] as f64 / n * 100.0,
        hit[3] as f64 / n * 100.0
    );
    println!("  checking the net's top 1/2/3/5 on clones: regret {:.2} {:.2} {:.2} {:.2} tiles (none of them got round for: counted 4)", kreg[0] / n, kreg[1] / n, kreg[2] / n, kreg[3] / n);
}
