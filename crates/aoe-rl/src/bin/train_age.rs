//! RL `LênĐời2` v2 (spatial CNN + factored verb/cell actions, Hill Country):
//!
//!   PLAN_FAST=spot cargo run --release -p aoe-rl --bin train_age -- \
//!       [--minutes 120] [--train-maps 96] [--ns 20,24,28] [--envs 16] [--bc-epochs 20] [--stream [8765]]
//!
//! 1. Script times on training maps (seeds 1001..) and eval maps (1..32), plus BC samples
//!    cached in `target/age_base_<tag>.csv` and `target/age_bc_<tag>.bin`.
//! 2. Spatial PPO (`SpatialPpo`, `10×16×16` grid + scalars), learning job assignment plus
//!    where/when to build Storage Pits (`build_bs`) and Granaries (`build_bg`).
//! 3. Eval on maps 1..32 (n = 24), greedy and sampled: time vs script, food >= 500, BS/BG
//!    built, idle time, and verb mix.

use aoe_core::UnitKind;
use aoe_rl::envs::age_up::{
    AsyncAgeEnv, Base, GRID, GRID_C, Game, MASK_LEN, N_VERBS, OBS, SCALAR_OBS, SIDES, SpatialAction, Verb,
};
use aoe_rl::ppo::PpoConfig;
use aoe_rl::spatial_ppo::SpatialPpo;
use aoe_rl::vecenv::Episode;
use burn::module::Module;
use burn::tensor::Device;
use rayon::prelude::*;
use std::io::Write;
use std::time::Instant;

fn arg<T: std::str::FromStr>(args: &[String], name: &str, def: T) -> T {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(def)
}

fn stream_port(args: &[String]) -> Option<u16> {
    let i = args.iter().position(|a| a == "--stream")?;
    Some(args.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(8765))
}

const EVAL_N: usize = 24;

/// One eval game: seed, seconds to Tool Age, food then, idle villager-s, choices, BS count, BG count.
type Res = (u64, Option<f32>, f32, f32, u32, usize, usize);

fn eval(
    ppo: &mut SpatialPpo,
    seeds: &[u64],
    n: usize,
    greedy: bool,
    dat: Option<&aoe_assets::DatFile>,
) -> (Vec<Res>, [usize; N_VERBS]) {
    let mut games: Vec<Game> = seeds.par_iter().map(|&s| Game::new(s, n, [None; SIDES], dat)).collect();
    let mut hist = [0usize; N_VERBS];
    loop {
        let live: Vec<usize> = (0..games.len()).filter(|&i| !games[i].done).collect();
        if live.is_empty() {
            break;
        }
        let (mut o, mut m) = (vec![0.0; live.len() * OBS], vec![false; live.len() * MASK_LEN]);
        for (k, &i) in live.iter().enumerate() {
            games[i].obs(&mut o[k * OBS..(k + 1) * OBS], &mut m[k * MASK_LEN..(k + 1) * MASK_LEN]);
        }
        let a: Vec<SpatialAction> = ppo.act(&o, &m, greedy).0;
        for &x in &a {
            hist[x.verb] += 1;
        }
        let mut refs: Vec<&mut Game> = games.iter_mut().filter(|g| !g.done).collect();
        refs.par_iter_mut().zip(a.par_iter()).for_each(|(g, &x)| g.act(x));
    }
    // One result per (map, side), in map order then side order (as `side_base`).
    let out = games
        .iter()
        .flat_map(|g| {
            g.sides.iter().map(move |sd| {
                let bs = sd.belief.own_buildings().filter(|e| e.kind == UnitKind::StoragePit).count();
                let bg = sd.belief.own_buildings().filter(|e| e.kind == UnitKind::Granary).count();
                (g.seed, sd.tool, sd.food, sd.idle as f32 / 30.0, sd.steps, bs, bg)
            })
        })
        .collect();
    (out, hist)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let minutes: f64 = arg(&args, "--minutes", 120.0);
    let train_maps: u64 = arg(&args, "--train-maps", 96);
    let n_envs: usize = arg(&args, "--envs", 16);
    let seed: u64 = arg(&args, "--seed", 1);
    let bc_epochs: usize = arg(&args, "--bc-epochs", 20);
    let ns: Vec<usize> = arg(&args, "--ns", "20,24,28".to_string()).split(',').filter_map(|x| x.parse().ok()).collect();
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    let tag = aoe_rl::envs::hunt_group::planner_tag();
    println!("dat: {} ({}), planner: {tag}, obs: {OBS} ({SCALAR_OBS} + {GRID_C}x{GRID}x{GRID}), mask: {MASK_LEN}", dat.is_some(), path.display());
    let stream = stream_port(&args).map(|port| {
        let hub = aoe_rl::stream::StreamHub::start(port).expect("failed to bind stream port");
        println!("stream: http://127.0.0.1:{} (open in browser to watch training live)", hub.port());
        hub.push_status("Starting", 0.0, &format!("planner={tag}, train_maps={train_maps}, envs={n_envs}"));
        hub
    });
    let map_tag = std::env::var("AGE_MAP").map(|m| format!("_{m}")).unwrap_or_else(|_| "_hill".into());
    let base_path = format!("target/age_base_{tag}{map_tag}_2p.csv");
    let bc_path = format!("target/age_bc_{tag}{map_tag}_2p.bin");
    let t_all = Instant::now();

    // 1. Script baselines and BC samples.
    let train_seeds: Vec<u64> = (1001..1001 + train_maps).collect();
    let eval_seeds: Vec<u64> = (1..=32).collect();
    let mut base = Base::load(&base_path);
    let train_pairs: Vec<(u64, usize)> = train_seeds.iter().flat_map(|&s| ns.iter().map(move |&n| (s, n))).collect();
    let eval_pairs: Vec<(u64, usize)> = eval_seeds.iter().map(|&s| (s, EVAL_N)).collect();
    let train_todo = train_pairs.iter().filter(|p| !base.times.contains_key(p)).count();
    let eval_todo = eval_pairs.iter().filter(|p| !base.times.contains_key(p)).count();
    println!("script times ({base_path}): train {} cached/{train_todo} to run, eval {} cached/{eval_todo} to run", train_pairs.len() - train_todo, eval_pairs.len() - eval_todo);
    if let Some(hub) = &stream {
        hub.push_status("Baselines", t_all.elapsed().as_secs_f64(), &format!("collecting {train_todo} train + {eval_todo} eval runs"));
    }
    let bc = if bc_epochs > 0 {
        let (s, cached) = base.load_or_collect_bc(&base_path, &bc_path, &train_pairs, &tag, dat.as_ref());
        println!("BC samples ({bc_path}): {} choices ({})", s.verb.len(), if cached { "from cache" } else { "collected" });
        s
    } else {
        base.fill(&base_path, &train_pairs, dat.as_ref());
        aoe_rl::envs::age_up::Samples::default()
    };
    base.fill(&base_path, &eval_pairs, dat.as_ref());
    // Per (map, side), as `eval` returns its results.
    let side_base = |m: &std::collections::HashMap<(u64, usize), [f32; SIDES]>| -> Vec<f32> { eval_seeds.iter().flat_map(|&s| m[&(s, EVAL_N)]).collect() };
    let ev_base: Vec<f32> = side_base(&base.times);
    let ev_n = ev_base.len() as f32;
    println!(
        "script: eval maps mean {:.0} s; {} BC samples ({:.1} min)",
        ev_base.iter().sum::<f32>() / ev_base.len() as f32,
        bc.verb.len(),
        t_all.elapsed().as_secs_f64() / 60.0
    );

    let ev_food = side_base(&base.food);
    println!(
        "script on the eval maps (both sides): food at the click mean {:.0}, idle {:.0} villager-s per side",
        ev_food.iter().sum::<f32>() / ev_n,
        side_base(&base.idle).iter().sum::<f32>() / ev_n
    );
    if args.iter().any(|a| a == "--script-only") {
        return;
    }

    let cfg = PpoConfig {
        seed,
        n_steps: arg(&args, "--steps", 64),
        epochs: 4,
        minibatch: 128,
        lr: arg(&args, "--lr", 3e-4),
        gamma: 1.0,
        lam: arg(&args, "--lam", 0.9f32),
        ent_coef: arg(&args, "--ent", 0.005f32),
        hidden: 128,
        ..Default::default()
    };
    let mut ppo = SpatialPpo::new(
        cfg,
        SCALAR_OBS,
        GRID_C,
        GRID,
        N_VERBS,
        Verb::BuildBS as usize,
        Verb::BuildBG as usize,
        Device::flex(),
    );
    if bc_epochs > 0 {
        assert!(!bc.verb.is_empty(), "BC requested (--bc-epochs {bc_epochs}) but no samples were collected");
        if let Some(hub) = &stream {
            hub.push_status("Behaviour cloning", t_all.elapsed().as_secs_f64(), &format!("{bc_epochs} epochs on {} choices", bc.verb.len()));
        }
        let acc = ppo.bc_update(&bc.obs, &bc.mask, &bc.verb, &bc.cell, &bc.ret, bc_epochs, 1.0);
        println!("behaviour cloning: {bc_epochs} epochs on {} choices, accuracy (not Wait) {:.1}%", bc.verb.len(), acc * 100.0);
        ppo.reference = Some(ppo.model().valid());
        ppo.kl_coef = arg(&args, "--kl", 0.01f32);
    } else {
        println!("behaviour cloning disabled (--bc-epochs 0); reference policy and KL term disabled (kl_coef = 0)");
    }
    let vf_warm: usize = arg(&args, "--vf-warm", 10);

    let no_eval = args.iter().any(|a| a == "--no-eval");
    let train_base: std::collections::HashMap<(u64, usize), [f32; SIDES]> =
        base.times.iter().filter(|(k, _)| train_seeds.contains(&k.0)).map(|(k, v)| (*k, *v)).collect();
    if !no_eval && !args.iter().any(|a| a == "--skip-pre-eval") {
        if let Some(hub) = &stream {
            hub.push_status("Pre-PPO eval", t_all.elapsed().as_secs_f64(), "evaluating 32 maps before PPO");
        }
        let (before, _) = eval(&mut ppo, &eval_seeds, EVAL_N, true, dat.as_ref());
        let d0: Vec<f32> = before.iter().zip(&ev_base).map(|(r, b)| r.1.unwrap_or(1800.0) - b).collect();
        println!(
            "before PPO (greedy, both sides): {:+.1} s vs script ({} of {ev_n} slower); food >= 500 on {}/{ev_n}; BS {:.2} BG {:.2}; {:.0} choices",
            d0.iter().sum::<f32>() / ev_n,
            d0.iter().filter(|&&d| d > 0.5).count(),
            before.iter().filter(|r| r.1.is_some() && r.2 >= aoe_rl::envs::age_up::FOOD_GOAL).count(),
            before.iter().map(|r| r.5 as f32).sum::<f32>() / ev_n,
            before.iter().map(|r| r.6 as f32).sum::<f32>() / ev_n,
            before.iter().map(|r| r.4 as f32).sum::<f32>() / ev_n
        );
    }

    // 2. Async PPO (micro-batched per-env workers + variable-length GAE).
    let min_batch: usize = arg(&args, "--min-batch", (n_envs / 2).clamp(1, 8));
    let batch_wait_us: u64 = arg(&args, "--batch-wait-us", 1500);
    let model_out: String = arg(&args, "--model-out", "target/age_model".to_string());
    let csv_out: String = arg(&args, "--csv-out", "target/train_age.csv".to_string());
    let mut env = AsyncAgeEnv::new(
        n_envs,
        train_seeds.clone(),
        ns.clone(),
        train_base,
        seed,
        dat.clone(),
        stream.clone(),
    );
    if let Some(hub) = &stream {
        hub.push_status("PPO (VF warm-up)", t_all.elapsed().as_secs_f64(), "starting async rollout collection");
    }
    let target_samples = env.n_envs() * ppo.cfg.n_steps;
    println!("async PPO: envs={n_envs}, target_samples={target_samples}, min_batch={min_batch}, batch_wait_us={batch_wait_us}");
    let mut eps: Vec<Episode> = Vec::new();
    let mut csv = std::fs::File::create(&csv_out).unwrap();
    writeln!(csv, "samples,secs,episodes,mean_ret_50,finished_50,entropy,approx_kl,clip_frac,explained_var").unwrap();
    let t0 = Instant::now();
    let (mut samples, mut upd) = (0usize, 0usize);
    while t0.elapsed().as_secs_f64() < minutes * 60.0 {
        ppo.value_only = upd < vf_warm;
        let (r, cstats) = env.collect(&mut ppo, target_samples, min_batch, batch_wait_us, &mut eps);
        samples += r.rew.len();
        let t_ppo = Instant::now();
        let st = ppo.update(&r);
        let ppo_s = t_ppo.elapsed().as_secs_f64();
        upd += 1;
        let k = eps.len().min(50);
        let ret = eps.iter().rev().take(k).map(|e| e.ret).sum::<f32>() / k.max(1) as f32;
        let fin = eps.iter().rev().take(k).filter(|e| e.success).count() as f32 / k.max(1) as f32;
        writeln!(
            csv,
            "{samples},{:.0},{},{ret:.3},{fin:.3},{:.4},{:.5},{:.4},{:.4}",
            t0.elapsed().as_secs_f64(),
            eps.len(),
            st.entropy,
            st.approx_kl,
            st.clip_frac,
            st.explained_var
        )
        .unwrap();
        csv.flush().ok();
        if let Some(hub) = &stream {
            hub.push_metrics(
                upd,
                samples,
                t0.elapsed().as_secs_f64(),
                eps.len(),
                ret,
                fin,
                st.entropy,
                st.approx_kl,
                st.clip_frac,
                st.explained_var,
                ppo.value_only,
            );
            let phase = if ppo.value_only { "PPO (VF warm-up)" } else { "PPO training" };
            hub.push_status(phase, t_all.elapsed().as_secs_f64(), &format!("upd {upd} | {samples} samples | {} games | score50 {ret:+.2}m", eps.len()));
        }
        if upd == 1 || upd % 5 == 0 {
            let avg_b = cstats.infer_items as f64 / cstats.infer_calls.max(1) as f64;
            println!(
                "{:>6.1} min  {samples:>7} samples  {:>4} games  score50 {ret:>+6.2} min  done50 {:.2}  ent {:.3}  kl {:.4}  ev {:.2}  [wait {:.1}s infer {:.1}s (b={avg_b:.1}) drain {:.1}s ppo {ppo_s:.1}s max_step {:.0}ms]",
                t0.elapsed().as_secs_f64() / 60.0,
                eps.len(),
                fin,
                st.entropy,
                st.approx_kl,
                st.explained_var,
                cstats.sim_wait_s,
                cstats.infer_s,
                cstats.drain_s,
                cstats.max_step_ms,
            );
        }
        if let Err(e) = Module::save_file(ppo.model().clone(), &model_out) {
            eprintln!("model not saved: {e:?}");
        }
    }
    println!("trained {samples} samples ({} games) in {:.1} min", eps.len(), t0.elapsed().as_secs_f64() / 60.0);
    if let Err(e) = Module::save_file(ppo.model().clone(), &model_out) {
        eprintln!("model not saved: {e:?}");
    }

    // 3. Eval.
    if !no_eval {
        if let Some(hub) = &stream {
            hub.push_status("Final eval", t_all.elapsed().as_secs_f64(), "evaluating greedy + sampled on 32 maps");
        }
        for greedy in [true, false] {
            let (res, hist) = eval(&mut ppo, &eval_seeds, EVAL_N, greedy, dat.as_ref());
            let d: Vec<f32> = res.iter().zip(&ev_base).map(|(r, b)| r.1.unwrap_or(1800.0) - b).collect();
            let per: Vec<String> = res.iter().zip(&d).map(|(r, d)| format!("{}:{d:+.0}/{:.0}", r.0, r.2)).collect();
            let choices = res.iter().map(|r| r.4 as f32).sum::<f32>() / ev_n;
            let bs_mean = res.iter().map(|r| r.5 as f32).sum::<f32>() / ev_n;
            let bg_mean = res.iter().map(|r| r.6 as f32).sum::<f32>() / ev_n;
            let food_ok = res.iter().filter(|r| r.1.is_some() && r.2 >= aoe_rl::envs::age_up::FOOD_GOAL).count();
            let idle = res.iter().map(|r| r.3).sum::<f32>() / res.len() as f32;
            let tot = hist.iter().sum::<usize>().max(1) as f32;
            let mix: Vec<String> = Verb::NAMES.iter().zip(&hist).map(|(nm, &h)| format!("{nm} {:.0}%", h as f32 / tot * 100.0)).collect();
            println!(
                "EVAL {}: {:+.1} s vs script (faster {}, slower {} of {ev_n} map-sides); food >= 500 on {food_ok}/{ev_n}; BS {bs_mean:.2} BG {bg_mean:.2}; idle {idle:.0}s; {choices:.0} choices; per map (s/food): {}; verbs: {}",
                if greedy { "greedy" } else { "sampled" },
                d.iter().sum::<f32>() / ev_n,
                d.iter().filter(|&&x| x < -0.5).count(),
                d.iter().filter(|&&x| x > 0.5).count(),
                per.join(" "),
                mix.join(", ")
            );
        }
    }
    if let Some(hub) = &stream {
        hub.push_status("Done", t_all.elapsed().as_secs_f64(), &format!("finished {samples} samples ({} games)", eps.len()));
    }
    println!("total {:.1} min", t_all.elapsed().as_secs_f64() / 60.0);
}
