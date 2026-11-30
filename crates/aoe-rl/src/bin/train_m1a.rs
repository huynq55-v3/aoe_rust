//! M1a: villager scouting (envs/villager_scout.rs).
//!
//!   cargo run --release -p aoe-rl --bin train_m1a -- [--minutes 30] [--seed 1] [--dat ~/AOE1]
//!
//! Trains PPO for a wall-clock budget on 128 map seeds, then evaluates the sampled policy
//! and the frontier script on 200 episodes over 32 unseen map seeds. CSV per update:
//! target/train_m1a.csv; model: target/m1a_model.

use aoe_rl::envs::villager_scout::{ACT, OBS, ScoutOutcome, VillagerScout, frontier_action};
use aoe_rl::ppo::{Ppo, PpoConfig, collect};
use aoe_rl::vecenv::{Episode, VecEnv};
use burn::tensor::Device;
use std::io::Write;
use std::time::Instant;

fn arg<T: std::str::FromStr>(args: &[String], name: &str, def: T) -> T {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(def)
}

fn report(name: &str, o: &[ScoutOutcome]) -> (f32, f32) {
    let n = o.len() as f32;
    let fr: Vec<f32> = o.iter().map(|x| x.explored as f32 / x.tiles as f32).collect();
    let mean = fr.iter().sum::<f32>() / n;
    let sd = (fr.iter().map(|f| (f - mean).powi(2)).sum::<f32>() / (n - 1.0)).sqrt();
    let res = o.iter().map(|x| x.resources_seen as f32).sum::<f32>() / n;
    let tc = o.iter().filter(|x| x.enemy_tc_seen).count();
    let art = o.iter().map(|x| x.artifacts).sum::<u32>() as f32 / n;
    let died = o.iter().filter(|x| x.villager_died).count();
    let avg = |f: fn(&ScoutOutcome) -> usize| o.iter().map(f).sum::<usize>() as f32 / n;
    println!(
        "EVAL {name:<9} explored {:.1}% ± {:.1} (95% CI of mean), seen again {:.0} tiles, gazelles {:.1}, elephants {:.1}, berry bushes {:.1}, resources seen {res:.1}, enemy TC found {tc}/{}, artifacts {art:.2}/episode, villager died {died}/{}, lion fights {} (lions killed {})",
        mean * 100.0,
        196.0 * sd / n.sqrt(),
        avg(|x| x.again),
        avg(|x| x.gazelles),
        avg(|x| x.elephants),
        avg(|x| x.bushes),
        o.len(),
        o.len(),
        o.iter().map(|x| x.fights).sum::<u32>(),
        o.iter().map(|x| x.lions_killed).sum::<u32>()
    );
    (mean, died as f32 / n)
}

fn eval(env: &mut VillagerScout, episodes: usize, mut pol: impl FnMut(&[f32], &[bool]) -> Vec<usize>) -> Vec<ScoutOutcome> {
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
    let minutes: f64 = arg(&args, "--minutes", 30.0);
    let seed: u64 = arg(&args, "--seed", 1);
    let dat_dir: String = arg(&args, "--dat", format!("{}/AOE1", std::env::var("HOME").unwrap_or_default()));
    let path = std::path::Path::new(&dat_dir).join("data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());

    let mut env = VillagerScout::new(32, seed, 128, dat.as_ref());
    let cfg = PpoConfig {
        seed,
        n_steps: 128,
        epochs: 4,
        minibatch: 2048,
        lr: 3e-4,
        gamma: 0.995,
        lam: 0.95,
        ent_coef: 0.01,
        hidden: 128,
        ..Default::default()
    };
    let mut ppo = Ppo::new(cfg, OBS, ACT, Device::flex());

    let n = env.n_envs();
    let (mut obs, mut mask) = (vec![0.0; n * OBS], vec![false; n * ACT]);
    env.reset(&mut obs, &mut mask);
    let mut eps: Vec<Episode> = Vec::new();
    let mut csv = std::fs::File::create("target/train_m1a.csv").unwrap();
    writeln!(csv, "samples,secs,episodes,mean_ret_50,explored_50,died_50,entropy,approx_kl,clip_frac,explained_var").unwrap();
    let t0 = Instant::now();
    let (mut samples, mut upd) = (0usize, 0usize);
    let (mut tc, mut tu) = (0.0, 0.0);
    // `--eval-only`: load target/m1a_model.bpk and only evaluate.
    let eval_only = args.iter().any(|a| a == "--eval-only");
    if eval_only {
        ppo.model = burn::module::Module::load_file(ppo.model.clone(), "target/m1a_model.bpk");
    }
    while !eval_only && t0.elapsed().as_secs_f64() < minutes * 60.0 {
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
        let explored = last.iter().map(|x| x.explored as f32 / x.tiles as f32).sum::<f32>() / k.max(1) as f32;
        let died = last.iter().filter(|x| x.villager_died).count() as f32 / k.max(1) as f32;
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
                "{:>6.1} min  {samples:>9} samples  {} episodes  ret50 {ret:>6.2}  explored50 {:>5.1}%  died50 {:.2}  ent {:.3}  kl {:.4}  ev {:.2}",
                t0.elapsed().as_secs_f64() / 60.0,
                eps.len(),
                explored * 100.0,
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
    if !eval_only && let Err(e) = burn::module::Module::save_file(ppo.model.clone(), "target/m1a_model") {
        eprintln!("model not saved: {e:?}");
    }

    // Evaluation on unseen maps.
    let eval_seed = seed + 5000;
    let fr = eval(&mut VillagerScout::new(16, eval_seed, 32, dat.as_ref()), 200, |o, m| {
        (0..o.len() / OBS).map(|i| frontier_action(&o[i * OBS..(i + 1) * OBS], &m[i * ACT..(i + 1) * ACT])).collect()
    });
    let rl = eval(&mut VillagerScout::new(16, eval_seed, 32, dat.as_ref()), 200, |o, m| ppo.act(o, m, false).0);
    let (fe, fd) = report("frontier", &fr);
    let (re, rd) = report("rl", &rl);
    println!("RESULT m1a: rl explores {:+.1}% relative to frontier; death rate rl {:.1}% vs frontier {:.1}%", (re / fe - 1.0) * 100.0, rd * 100.0, fd * 100.0);
}
