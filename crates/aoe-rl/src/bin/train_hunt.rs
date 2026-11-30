//! M1b / M1c: hunting gazelles / elephants (envs/hunt.rs).
//!
//!   cargo run --release -p aoe-rl --bin train_hunt -- gazelle|elephant [--minutes 30 | --minutes 0 (baselines only)] [--seed 1]
//!
//! Trains PPO for a wall-clock budget on 128 map seeds, then evaluates the sampled policy
//! and the hunt-in-place script on 200 episodes over 32 unseen map seeds. CSV per update:
//! target/train_<prey>.csv; model: target/<prey>_model.

use aoe_rl::envs::hunt::{ACT, Hunt, HuntOutcome, OBS, Prey, hunt_in_place, push_then_hunt};
use aoe_rl::ppo::{Ppo, PpoConfig, collect};
use aoe_rl::vecenv::{Episode, VecEnv};
use burn::tensor::Device;
use std::io::Write;
use std::time::Instant;

fn arg<T: std::str::FromStr>(args: &[String], name: &str, def: T) -> T {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(def)
}

fn report(name: &str, o: &[HuntOutcome]) -> (f32, f32) {
    let n = o.len() as f32;
    let food: Vec<f32> = o.iter().map(|x| x.food).collect();
    let mean = food.iter().sum::<f32>() / n;
    let sd = (food.iter().map(|f| (f - mean).powi(2)).sum::<f32>() / (n - 1.0)).sqrt();
    let lost = o.iter().map(|x| x.villagers_lost).sum::<u32>() as f32 / n;
    let pit = o.iter().filter(|x| x.pit_built).count();
    let fp = |b: bool| {
        let v: Vec<f32> = o.iter().filter(|x| x.pit_built == b).map(|x| x.food).collect();
        v.iter().sum::<f32>() / v.len().max(1) as f32
    };
    let bucket = |lo: f32, hi: f32| {
        let v: Vec<f32> = o.iter().filter(|x| x.herd_dist >= lo && x.herd_dist < hi).map(|x| x.food).collect();
        (v.iter().sum::<f32>() / v.len().max(1) as f32, v.len())
    };
    let (near, nn) = bucket(0.0, 16.0);
    let (mid, nm) = bucket(16.0, 24.0);
    let (far, nf) = bucket(24.0, 1e9);
    println!(
        "EVAL {name:<9} food at 4/8/16 min {:.0} / {:.0} / {mean:.0} ± {:.0} (95% CI); by herd distance <16: {near:.0} (n={nn}), 16-24: {mid:.0} (n={nm}), >24: {far:.0} (n={nf}); villagers lost {lost:.2}/episode; Storage Pit present {pit}/{} (food with {:.0}, without {:.0})",
        o.iter().map(|x| x.food4).sum::<f32>() / n,
        o.iter().map(|x| x.food8).sum::<f32>() / n,
        1.96 * sd / n.sqrt(),
        o.len(),
        fp(true),
        fp(false)
    );
    (mean, lost)
}

fn eval(env: &mut Hunt, episodes: usize, mut pol: impl FnMut(&[f32], &[bool]) -> Vec<usize>) -> Vec<HuntOutcome> {
    let n = env.n_envs();
    let (mut obs, mut mask) = (vec![0.0; n * OBS], vec![false; n * ACT]);
    let (mut rew, mut done) = (vec![0.0; n], vec![false; n]);
    env.reset(&mut obs, &mut mask);
    while env.outcomes.len() < episodes {
        let a = pol(&obs, &mask);
        env.step(&a, &mut obs, &mut mask, &mut rew, &mut done);
    }
    env.outcomes[..episodes].to_vec()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let prey = match args.get(1).map(String::as_str) {
        Some("elephant") => Prey::Elephant,
        _ => Prey::Gazelle,
    };
    let name = if prey == Prey::Gazelle { "gazelle" } else { "elephant" };
    let minutes: f64 = arg(&args, "--minutes", 30.0);
    let seed: u64 = arg(&args, "--seed", 1);
    let dat_dir: String = arg(&args, "--dat", format!("{}/AOE1", std::env::var("HOME").unwrap_or_default()));
    let path = std::path::Path::new(&dat_dir).join("data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());

    // One decision per second: γ = 0.997 looks about 5 game minutes ahead (a push takes 3).
    let gamma = 0.997;
    let mut env = Hunt::new(prey, 64, seed, 128, gamma, dat.as_ref());
    let cfg = PpoConfig {
        seed,
        n_steps: 128,
        epochs: 4,
        minibatch: 2048,
        lr: 3e-4,
        gamma,
        lam: 0.95,
        ent_coef: 0.015,
        hidden: 128,
        // +2 on "keep going": an untrained policy lets the gather loop finish.
        // +2 on "keep going": an untrained policy lets the gather loop finish. −3 on the
        // Storage Pit (elephants only) so it is not built by chance at t = 0.
        logit_prior: {
            let mut v = vec![0.0; ACT];
            v[0] = 2.0;
            v[12] = -3.0;
            v
        },
        ..Default::default()
    };
    let mut ppo = Ppo::new(cfg, OBS, ACT, Device::flex());

    let n = env.n_envs();
    let (mut obs, mut mask) = (vec![0.0; n * OBS], vec![false; n * ACT]);
    env.reset(&mut obs, &mut mask);
    let mut eps: Vec<Episode> = Vec::new();
    let mut csv = std::fs::File::create(format!("target/train_{name}.csv")).unwrap();
    writeln!(csv, "samples,secs,episodes,mean_ret_50,food_50,lost_50,entropy,approx_kl,clip_frac,explained_var").unwrap();
    let t0 = Instant::now();
    let (mut samples, mut upd) = (0usize, 0usize);
    let (mut tc, mut tu) = (0.0, 0.0);
    while t0.elapsed().as_secs_f64() < minutes * 60.0 {
        let a = Instant::now();
        let r = collect(&mut ppo, &mut env, &mut obs, &mut mask, &mut eps);
        tc += a.elapsed().as_secs_f64();
        samples += r.rew.len();
        let b = Instant::now();
        let st = ppo.update(&r);
        tu += b.elapsed().as_secs_f64();
        upd += 1;
        let k = env.outcomes.len().min(50);
        let last = &env.outcomes[env.outcomes.len() - k..];
        let explored = last.iter().map(|x| x.food).sum::<f32>() / k.max(1) as f32;
        let died = last.iter().map(|x| x.villagers_lost).sum::<u32>() as f32 / k.max(1) as f32;
        let ret = eps.iter().rev().take(50).map(|e| e.ret).sum::<f32>() / eps.len().clamp(1, 50) as f32;
        writeln!(
            csv,
            "{samples},{:.0},{},{ret:.3},{explored:.4},{died:.3},{:.4},{:.5},{:.4},{:.4}",
            t0.elapsed().as_secs_f64(),
            eps.len(),
            st.entropy,
            st.approx_kl,
            st.clip_frac,
            st.explained_var
        )
        .unwrap();
        if upd % 5 == 0 {
            println!(
                "{:>6.1} min  {samples:>9} samples  {} episodes  ret50 {ret:>6.2}  food50 {:>5.0}  lost50 {:.2}  ent {:.3}  kl {:.4}  ev {:.2}",
                t0.elapsed().as_secs_f64() / 60.0,
                eps.len(),
                explored,
                died,
                st.entropy,
                st.approx_kl,
                st.explained_var
            );
        }
    }
    println!(
        "trained {samples} samples ({} episodes) in {:.1} min: collect {:.0}s, update {:.0}s",
        eps.len(),
        t0.elapsed().as_secs_f64() / 60.0,
        tc,
        tu
    );
    if let Err(e) = burn::module::Module::save_file(ppo.model.clone(), format!("target/{name}_model")) {
        eprintln!("model not saved: {e:?}");
    }

    // Evaluation on unseen maps.
    let eval_seed = seed + 5000;
    let pusher = (prey == Prey::Gazelle).then(|| {
        eval(&mut Hunt::new(prey, 16, eval_seed, 32, gamma, dat.as_ref()), 200, |o, m| {
            (0..o.len() / OBS).map(|i| push_then_hunt(&o[i * OBS..(i + 1) * OBS], &m[i * ACT..(i + 1) * ACT])).collect()
        })
    });
    let base = eval(&mut Hunt::new(prey, 16, eval_seed, 32, gamma, dat.as_ref()), 200, |o, m| {
        (0..o.len() / OBS).map(|i| hunt_in_place(&o[i * OBS..(i + 1) * OBS], &m[i * ACT..(i + 1) * ACT])).collect()
    });
    let rl = eval(&mut Hunt::new(prey, 16, eval_seed, 32, gamma, dat.as_ref()), 200, |o, m| ppo.act(o, m, false).0);
    let (bf, bl) = report("in-place", &base);
    if let Some(p) = &pusher {
        report("pusher", p);
    }
    let (rf, rlost) = report("rl", &rl);
    println!("RESULT {name}: rl food {:+.1}% relative to hunt-in-place; villagers lost rl {rlost:.2} vs base {bl:.2} per episode", (rf / bf - 1.0) * 100.0);
}
