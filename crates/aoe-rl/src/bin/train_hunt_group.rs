//! M1b v5: 1–4 villagers hunt one herd, each with a given gazelle (envs/hunt_group.rs).
//!
//!   cargo run --release -p aoe-rl --bin train_hunt_group -- [--minutes 10] [--gamma 0.999] [--baselines]
//!
//! Trains PPO for a wall-clock budget on 128 map seeds, then evaluates the sampled policy
//! and two scripts on 300 episodes over 32 unseen map seeds. CSV per update:
//! target/train_hunt_group.csv; model: target/hunt_group_model.

use aoe_rl::envs::hunt_group::{ACT, GroupOutcome, HuntGroup, OBS, push_group};
use aoe_rl::envs::hunt_one::{gather_target, push_home_hl};
use aoe_rl::ppo::{Ppo, PpoConfig, collect};
use aoe_rl::vecenv::{Episode, VecEnv};
use burn::tensor::Device;
use std::io::Write;
use std::time::Instant;

fn arg<T: std::str::FromStr>(args: &[String], name: &str, def: T) -> T {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(def)
}

fn report(name: &str, o: &[GroupOutcome]) -> f32 {
    let n = o.len() as f32;
    let rate: Vec<f32> = o.iter().map(|x| x.rate()).collect();
    let mean = rate.iter().sum::<f32>() / n;
    let sd = (rate.iter().map(|f| (f - mean).powi(2)).sum::<f32>() / (n - 1.0)).sqrt();
    let by = |f: &dyn Fn(&GroupOutcome) -> bool| {
        let v: Vec<f32> = o.iter().filter(|x| f(x)).map(|x| x.rate()).collect();
        format!("{:.1} (n={})", v.iter().sum::<f32>() / v.len().max(1) as f32, v.len())
    };
    let lost = o.iter().map(|x| x.lost).sum::<usize>();
    let dropped = o.iter().map(|x| x.dropped).sum::<usize>();
    let hunters = o.iter().map(|x| x.hunters).sum::<usize>();
    println!(
        "EVAL {name:<9} food per villager-minute {mean:.1} ± {:.1} (95% CI); hunters 1: {} 2: {} 3-4: {}; all on one: {} all different: {} random: {}; Storage Pit with {} without {}; lost {lost}/{hunters} hunters, left {dropped}",
        1.96 * sd / n.sqrt(),
        by(&|x| x.hunters == 1),
        by(&|x| x.hunters == 2),
        by(&|x| x.hunters >= 3),
        by(&|x| x.mode == 0 && x.hunters > 1),
        by(&|x| x.mode == 1 && x.hunters > 1),
        by(&|x| x.mode == 2 && x.hunters > 1),
        by(&|x| x.pit),
        by(&|x| !x.pit),
    );
    mean
}

fn eval(env: &mut HuntGroup, episodes: usize, mut pol: impl FnMut(&[f32], &[bool]) -> Vec<usize>) -> Vec<GroupOutcome> {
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

fn script(f: fn(&[f32], &[bool]) -> usize) -> impl FnMut(&[f32], &[bool]) -> Vec<usize> {
    move |o, m| (0..o.len() / OBS).map(|i| f(&o[i * OBS..(i + 1) * OBS], &m[i * ACT..(i + 1) * ACT])).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let minutes: f64 = arg(&args, "--minutes", 10.0);
    let seed: u64 = arg(&args, "--seed", 1);
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    let eval_seed = seed + 5000;
    let ev = || HuntGroup::new(32, eval_seed, 32, dat.as_ref());
    // Scripts: measured once (`--baselines`); otherwise the best one's food/min from the
    // last measurement (push-hl, 300 episodes, seed 5001).
    // Scripts, every villager on its own: measured with `--baselines`, otherwise the best
    // one's rate from the last measurement.
    let best = if args.iter().any(|a| a == "--baselines") {
        let b0 = report("gather", &eval(&mut ev(), 300, script(gather_target)));
        let b1 = report("push-hl", &eval(&mut ev(), 300, script(push_home_hl)));
        let b2 = report("push-grp", &eval(&mut ev(), 300, script(push_group)));
        b0.max(b1).max(b2)
    } else {
        arg(&args, "--best", 0.0f32)
    };
    if minutes <= 0.0 {
        return;
    }

    let mut env = HuntGroup::new(64, seed, 128, dat.as_ref());
    let cfg = PpoConfig {
        seed,
        n_steps: 128,
        epochs: 4,
        minibatch: 2048,
        lr: 3e-4,
        gamma: arg(&args, "--gamma", 0.995f32),
        lam: arg(&args, "--lam", 0.95f32),
        ent_coef: 0.01,
        hidden: 128,
        // +2 on "keep going": an untrained policy lets the gather loop finish.
        logit_prior: {
            let mut v = vec![0.0; ACT];
            v[0] = 2.0;
            v
        },
        ..Default::default()
    };
    let mut ppo = Ppo::new(cfg, OBS, ACT, Device::flex());
    let n = env.n_envs();
    let (mut obs, mut mask) = (vec![0.0; n * OBS], vec![false; n * ACT]);
    env.reset(&mut obs, &mut mask);
    let t_bc = Instant::now();
    let bc_steps: usize = arg(&args, "--bc", 600);
    if bc_steps > 0 {
        // Behavior cloning from the push script on the training maps, then PPO.
        let (mut bo, mut bm, mut ba, mut br, mut bd) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut rew, mut done) = (vec![0.0; n], vec![false; n]);
        let mut pol = script(push_group);
        for _ in 0..bc_steps {
            let a = pol(&obs, &mask);
            bo.extend_from_slice(&obs);
            bm.extend_from_slice(&mask);
            ba.extend_from_slice(&a);
            env.step(&a, &mut obs, &mut mask, &mut rew, &mut done);
            br.extend_from_slice(&rew);
            bd.extend_from_slice(&done);
        }
        // Discounted returns, time-major, cut at the end of the collection.
        let mut ret = vec![0.0f32; br.len()];
        let mut g = vec![0.0f32; n];
        for t in (0..bc_steps).rev() {
            for e in 0..n {
                let i = t * n + e;
                g[e] = br[i] + if bd[i] { 0.0 } else { ppo.cfg.gamma * g[e] };
                ret[i] = g[e];
            }
        }
        let acc = ppo.bc_update(&bo, &bm, &ba, &ret, 20, 8.0);
        println!("behavior cloning: {} samples from the push script, accuracy on actions other than keep-going {:.1}% ({:.1} min)", ba.len(), acc * 100.0, t_bc.elapsed().as_secs_f64() / 60.0);
        env.outcomes.clear();
        env.reset(&mut obs, &mut mask);
    }
    let mut eps: Vec<Episode> = Vec::new();
    let mut csv = std::fs::File::create("target/train_hunt_group.csv").unwrap();
    let minutes = (minutes - t_bc.elapsed().as_secs_f64() / 60.0).max(0.0);
    writeln!(csv, "samples,secs,episodes,mean_ret_100,rate_100,finished_100,entropy,approx_kl,clip_frac,explained_var").unwrap();
    let t0 = Instant::now();
    let (mut samples, mut upd) = (0usize, 0usize);
    while t0.elapsed().as_secs_f64() < minutes * 60.0 {
        let r = collect(&mut ppo, &mut env, &mut obs, &mut mask, &mut eps);
        samples += r.rew.len();
        let st = ppo.update(&r);
        upd += 1;
        let k = env.outcomes.len().min(100);
        let last = &env.outcomes[env.outcomes.len() - k..];
        let rate = last.iter().map(|x| x.rate()).sum::<f32>() / k.max(1) as f32;
        let fin = last.iter().map(|x| x.lost).sum::<usize>() as f32 / k.max(1) as f32;
        let ret = eps.iter().rev().take(100).map(|e| e.ret).sum::<f32>() / eps.len().clamp(1, 100) as f32;
        writeln!(csv, "{samples},{:.0},{},{ret:.3},{rate:.2},{fin:.3},{:.4},{:.5},{:.4},{:.4}", t0.elapsed().as_secs_f64(), eps.len(), st.entropy, st.approx_kl, st.clip_frac, st.explained_var).unwrap();
        if upd % 5 == 0 {
            println!(
                "{:>6.1} min  {samples:>9} samples  {} episodes  ret100 {ret:>6.2}  food/min100 {rate:>5.1}  lost/ep100 {:.2}  ent {:.3}  kl {:.4}  ev {:.2}",
                t0.elapsed().as_secs_f64() / 60.0,
                eps.len(),
                fin,
                st.entropy,
                st.approx_kl,
                st.explained_var
            );
        }
    }
    println!("trained {samples} samples ({} episodes) in {:.1} min", eps.len(), t0.elapsed().as_secs_f64() / 60.0);
    if let Err(e) = burn::module::Module::save_file(ppo.model.clone(), "target/hunt_group_model") {
        eprintln!("model not saved: {e:?}");
    }
    let mut hist = [0usize; ACT];
    let rl = eval(&mut ev(), 300, |o, m| {
        let a = ppo.act(o, m, false).0;
        for (i, &x) in a.iter().enumerate() {
            if o[i * OBS] > 0.0 {
                hist[x] += 1;
            }
        }
        a
    });
    let tot = hist.iter().sum::<usize>().max(1) as f32;
    println!(
        "rl actions: keep {:.0}%, step {:.1}%, gather {:.1}%, drop {:.1}%, walk-to-target {:.1}%, push {:.1}%",
        hist[0] as f32 / tot * 100.0,
        hist[1..9].iter().sum::<usize>() as f32 / tot * 100.0,
        hist[9] as f32 / tot * 100.0,
        hist[10] as f32 / tot * 100.0,
        hist[11] as f32 / tot * 100.0,
        hist[12] as f32 / tot * 100.0
    );
    let r = report("rl", &rl);
    let rg = report("rl-greedy", &eval(&mut ev(), 300, |o, m| ppo.act(o, m, true).0));
    let r = r.max(rg);
    println!("RESULT hunt_group: rl {r:.1} food per villager-minute; {:+.1}% vs the best script ({best:.1})", (r / best.max(1e-3) - 1.0) * 100.0);
}
