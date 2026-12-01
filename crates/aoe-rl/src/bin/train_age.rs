//! RL `LênĐời2` v1 (envs/age_up.rs): the policy gives each free villager its job.
//!
//!   PLAN_NET=target/plan_net.bpk PLAN_TOPK=5 cargo run --release -p aoe-rl --bin train_age -- \
//!       [--minutes 120] [--train-maps 96] [--ns 20,24,28] [--envs 16] [--bc-epochs 3]
//!
//! 1. The script's time on every training map (seeds 1001..) and n, and on the eval maps
//!    (seeds 1..32, n = 24), cached in target/age_base.csv; the training runs' samples are
//!    used for behaviour cloning (the script's picks).
//! 2. PPO for the wall-clock budget; reward (script − own time) / 60 at the end.
//! 3. Eval on maps 1..32 (n = 24), greedy: own time vs the script per map.
//!
//! CSV per update: target/train_age.csv; model: target/age_model.

use aoe_rl::envs::age_up::{ACT, AgeEnv, Base, Game, OBS};
use aoe_rl::ppo::{Ppo, PpoConfig, collect};
use aoe_rl::vecenv::{Episode, VecEnv};
use burn::tensor::Device;
use rayon::prelude::*;
use std::io::Write;
use std::time::Instant;

fn arg<T: std::str::FromStr>(args: &[String], name: &str, def: T) -> T {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(def)
}

const BASE: &str = "target/age_base.csv";
const EVAL_N: usize = 24;

/// Greedy (or sampled) games on `seeds` with `n`: (seed, seconds to Tool Age or None).
fn eval(ppo: &mut Ppo, seeds: &[u64], n: usize, greedy: bool, dat: Option<&aoe_assets::DatFile>) -> (Vec<(u64, Option<f32>)>, [usize; ACT]) {
    let mut games: Vec<Game> = seeds.par_iter().map(|&s| Game::new(s, n, None, dat)).collect();
    let mut hist = [0usize; ACT];
    loop {
        let live: Vec<usize> = (0..games.len()).filter(|&i| !games[i].done).collect();
        if live.is_empty() {
            break;
        }
        let (mut o, mut m) = (vec![0.0; live.len() * OBS], vec![false; live.len() * ACT]);
        for (k, &i) in live.iter().enumerate() {
            games[i].obs(&mut o[k * OBS..(k + 1) * OBS], &mut m[k * ACT..(k + 1) * ACT]);
        }
        let a = ppo.act(&o, &m, greedy).0;
        for &x in &a {
            hist[x] += 1;
        }
        let mut refs: Vec<&mut Game> = games.iter_mut().filter(|g| !g.done).collect();
        refs.par_iter_mut().zip(a.par_iter()).for_each(|(g, &x)| g.act(x));
    }
    (games.iter().map(|g| (g.seed, g.tool)).collect(), hist)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let minutes: f64 = arg(&args, "--minutes", 120.0);
    let train_maps: u64 = arg(&args, "--train-maps", 96);
    let n_envs: usize = arg(&args, "--envs", 16);
    let seed: u64 = arg(&args, "--seed", 1);
    let bc_epochs: usize = arg(&args, "--bc-epochs", 3);
    let ns: Vec<usize> = arg(&args, "--ns", "20,24,28".to_string()).split(',').filter_map(|x| x.parse().ok()).collect();
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    let t_all = Instant::now();

    // 1. The script's times (and its samples, for the pairs not cached yet).
    let train_seeds: Vec<u64> = (1001..1001 + train_maps).collect();
    let eval_seeds: Vec<u64> = (1..=32).collect();
    let mut base = Base::load(BASE);
    let mut pairs: Vec<(u64, usize)> = train_seeds.iter().flat_map(|&s| ns.iter().map(move |&n| (s, n))).collect();
    pairs.extend(eval_seeds.iter().map(|&s| (s, EVAL_N)));
    let todo = pairs.iter().filter(|p| !base.times.contains_key(p)).count();
    println!("script times: {} cached, {todo} to run", pairs.len() - todo);
    let (bo, bm, ba) = base.fill(BASE, &pairs, dat.as_ref());
    let ev_base: Vec<f32> = eval_seeds.iter().map(|&s| base.times[&(s, EVAL_N)]).collect();
    println!(
        "script: eval maps mean {:.0} s; {} samples for behaviour cloning ({:.1} min)",
        ev_base.iter().sum::<f32>() / ev_base.len() as f32,
        ba.len(),
        t_all.elapsed().as_secs_f64() / 60.0
    );

    let cfg = PpoConfig {
        seed,
        n_steps: arg(&args, "--steps", 64),
        epochs: 4,
        minibatch: 256,
        lr: arg(&args, "--lr", 3e-4),
        gamma: 1.0,
        lam: arg(&args, "--lam", 0.95f32),
        ent_coef: arg(&args, "--ent", 0.01f32),
        hidden: 128,
        ..Default::default()
    };
    let mut ppo = Ppo::new(cfg, OBS, ACT, Device::flex());
    if bc_epochs > 0 && !ba.is_empty() {
        let ret = vec![0.0; ba.len()];
        let acc = ppo.bc_update(&bo, &bm, &ba, &ret, bc_epochs, 1.0);
        println!("behaviour cloning: {bc_epochs} epochs, accuracy (not Wait) {:.1}%", acc * 100.0);
    }
    let train_base: std::collections::HashMap<(u64, usize), f32> = base.times.iter().filter(|(k, _)| train_seeds.contains(&k.0)).map(|(k, v)| (*k, *v)).collect();
    let (before, _) = eval(&mut ppo, &eval_seeds, EVAL_N, true, dat.as_ref());
    let d0: Vec<f32> = before.iter().zip(&ev_base).map(|((_, t), b)| t.unwrap_or(1800.0) - b).collect();
    println!("before PPO (greedy): {:+.1} s vs the script on average ({} of 32 slower)", d0.iter().sum::<f32>() / 32.0, d0.iter().filter(|&&d| d > 0.5).count());

    // 2. PPO.
    let mut env = AgeEnv::new(n_envs, train_seeds.clone(), ns.clone(), train_base, seed, dat.clone());
    let n = env.n_envs();
    let (mut obs, mut mask) = (vec![0.0; n * OBS], vec![false; n * ACT]);
    env.reset(&mut obs, &mut mask);
    let mut eps: Vec<Episode> = Vec::new();
    let mut csv = std::fs::File::create("target/train_age.csv").unwrap();
    writeln!(csv, "samples,secs,episodes,mean_ret_50,finished_50,entropy,approx_kl,clip_frac,explained_var").unwrap();
    let t0 = Instant::now();
    let (mut samples, mut upd) = (0usize, 0usize);
    while t0.elapsed().as_secs_f64() < minutes * 60.0 {
        let r = collect(&mut ppo, &mut env, &mut obs, &mut mask, &mut eps);
        samples += r.rew.len();
        let st = ppo.update(&r);
        upd += 1;
        let k = eps.len().min(50);
        let ret = eps.iter().rev().take(k).map(|e| e.ret).sum::<f32>() / k.max(1) as f32;
        let fin = eps.iter().rev().take(k).filter(|e| e.success).count() as f32 / k.max(1) as f32;
        writeln!(csv, "{samples},{:.0},{},{ret:.3},{fin:.3},{:.4},{:.5},{:.4},{:.4}", t0.elapsed().as_secs_f64(), eps.len(), st.entropy, st.approx_kl, st.clip_frac, st.explained_var).unwrap();
        csv.flush().ok();
        if upd % 5 == 0 {
            println!(
                "{:>6.1} min  {samples:>7} samples  {:>4} games  ret50 {ret:>+6.2} min vs script  done50 {:.2}  ent {:.3}  kl {:.4}  ev {:.2}",
                t0.elapsed().as_secs_f64() / 60.0,
                eps.len(),
                fin,
                st.entropy,
                st.approx_kl,
                st.explained_var
            );
            if let Err(e) = burn::module::Module::save_file(ppo.model.clone(), "target/age_model") {
                eprintln!("model not saved: {e:?}");
            }
        }
    }
    println!("trained {samples} samples ({} games) in {:.1} min", eps.len(), t0.elapsed().as_secs_f64() / 60.0);
    if let Err(e) = burn::module::Module::save_file(ppo.model.clone(), "target/age_model") {
        eprintln!("model not saved: {e:?}");
    }

    // 3. Eval.
    let names = ["wait", "wood", "berries", "berries2", "gazelle", "scout"];
    for greedy in [true, false] {
        let (res, hist) = eval(&mut ppo, &eval_seeds, EVAL_N, greedy, dat.as_ref());
        let d: Vec<f32> = res.iter().zip(&ev_base).map(|((_, t), b)| t.unwrap_or(1800.0) - b).collect();
        let per: Vec<String> = res.iter().zip(&d).map(|((s, _), d)| format!("{s}:{d:+.0}")).collect();
        let tot = hist.iter().sum::<usize>().max(1) as f32;
        let mix: Vec<String> = names.iter().zip(&hist).map(|(nm, &h)| format!("{nm} {:.0}%", h as f32 / tot * 100.0)).collect();
        println!(
            "EVAL {}: {:+.1} s vs the script on average (faster on {}, slower on {} of 32); per map (s): {}; jobs: {}",
            if greedy { "greedy" } else { "sampled" },
            d.iter().sum::<f32>() / 32.0,
            d.iter().filter(|&&x| x < -0.5).count(),
            d.iter().filter(|&&x| x > 0.5).count(),
            per.join(" "),
            mix.join(", ")
        );
    }
    println!("total {:.1} min", t_all.elapsed().as_secs_f64() / 60.0);
}
