//! Env throughput (M0 step 6): `cargo run --release -p aoe-env --bin env_bench -- [--dat ~/AOE1]`.
//!
//! Each case runs an `EnvPool` for a fixed wall budget at 1 and 4 threads and reports world
//! ticks/s, env steps/s (= decisions/s per agent) and finished episodes. Policies are
//! computed in parallel next to the pool, as a batched network would be.

use aoe_assets::DatFile;
use aoe_core::{Command, EntityId, MapSize, PlayerId, World};
use aoe_env::{Controller, EnvConfig, EnvPool, Scenario, policy::greedy_raid};
use glam::Vec2;
use rayon::prelude::*;
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, Copy)]
enum Pol {
    None,
    Greedy,
    /// Every own unit gets a new command every env step: random Move nearby or attack a
    /// random visible enemy (stress for pathing and the mask).
    Spam,
}

fn spam(w: &World, p: PlayerId, salt: u64) -> Vec<(PlayerId, Command)> {
    let mut x = salt ^ w.tick.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32;
    let mut rnd = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let foes: Vec<EntityId> = w
        .entities
        .iter()
        .enumerate()
        .filter(|(i, e)| !e.owner.is_gaia() && w.is_hostile(p, e.owner) && !e.is_dying() && w.shown_to(p, *i))
        .map(|(_, e)| e.id)
        .collect();
    w.entities
        .iter()
        .filter(|e| e.owner == p && e.kind.is_mobile() && !e.is_dying())
        .map(|e| {
            let cmd = if !foes.is_empty() && rnd() % 2 == 0 {
                Command::AttackUnit { units: vec![e.id], target: foes[(rnd() % foes.len() as u64) as usize] }
            } else {
                let d = Vec2::new((rnd() % 13) as f32 - 6.0, (rnd() % 13) as f32 - 6.0);
                Command::Move { units: vec![e.id], target: e.pos + d }
            };
            (p, cmd)
        })
        .collect()
}

fn run(name: &str, cfg: &EnvConfig, n_envs: usize, pol: Pol, threads: usize, secs: f64, dat: Option<Arc<DatFile>>) {
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
    pool.install(|| {
        let t0 = Instant::now();
        let mut p = EnvPool::new(cfg.clone(), n_envs, 1000, dat);
        let build_ms = t0.elapsed().as_secs_f64() * 1e3 / n_envs as f64;
        let t = Instant::now();
        let (mut steps, mut ticks_done, mut sent) = (0u64, 0u64, 0u64);
        let mut dropped = 0u64;
        while t.elapsed().as_secs_f64() < secs {
            let acts: Vec<Vec<(PlayerId, Command)>> = p
                .envs
                .par_iter()
                .map(|e| {
                    e.rl_players()
                        .flat_map(|pl| match pol {
                            Pol::None => Vec::new(),
                            Pol::Greedy => greedy_raid(&e.world, pl),
                            Pol::Spam => spam(&e.world, pl, e.seed),
                        })
                        .collect()
                })
                .collect();
            sent += acts.iter().map(|a| a.len() as u64).sum::<u64>();
            let before: Vec<u64> = p.envs.iter().map(|e| e.world.tick).collect();
            let mut fin = p.finished.len();
            let res = p.step(&acts);
            for (i, r) in res.iter().enumerate() {
                dropped += r.dropped.iter().map(|&d| d as u64).sum::<u64>();
                // A finished env has been reset; its ticks are in the summary.
                let end = if r.done {
                    fin += 1;
                    p.finished[fin - 1].ticks
                } else {
                    p.envs[i].world.tick
                };
                ticks_done += end - before[i];
            }
            steps += n_envs as u64;
        }
        let el = t.elapsed().as_secs_f64();
        println!(
            "{name:<34} thr {threads}  {:>8.0} ticks/s  {:>7.0} env-steps/s  {:>6.0} cmds/s  dropped {:>4.1}%  episodes {:>4}  build {:>5.1} ms/env",
            ticks_done as f64 / el,
            steps as f64 / el,
            sent as f64 / el,
            100.0 * dropped as f64 / sent.max(1) as f64,
            p.finished.len(),
            build_ms,
        );
    });
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dat_dir = args
        .iter()
        .position(|a| a == "--dat")
        .and_then(|i| args.get(i + 1).cloned())
        .unwrap_or_else(|| format!("{}/AOE1", std::env::var("HOME").unwrap_or_default()));
    let secs: f64 = args.iter().position(|a| a == "--secs").and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(6.0);
    let path = std::path::Path::new(&dat_dir).join("data2/empires.dat");
    let dat = path.exists().then(|| Arc::new(DatFile::load_file(&path).unwrap()));
    println!("# DAT: {}   wall budget per case: {secs} s", if dat.is_some() { "yes" } else { "no (built-in stats)" });

    let raid = |scouts| EnvConfig {
        scenario: Scenario::ScoutRaid { scouts, villagers: 6 },
        frame_skip: 10,
        max_secs: 240,
        value_scale: 50.0,
    };
    use Controller::*;
    let mat = |size, a: Vec<Controller>, b: Vec<Controller>| EnvConfig {
        scenario: Scenario::Match { map_size: size, side_a: a, side_b: b, pop_limit: 50 },
        frame_skip: 10,
        max_secs: 100_000,
        value_scale: 50.0,
    };
    for threads in [1, 4] {
        run("ScoutRaid 2 scouts, no commands", &raid(2), 32, Pol::None, threads, secs, dat.clone());
        run("ScoutRaid 2 scouts, greedy", &raid(2), 32, Pol::Greedy, threads, secs, dat.clone());
        run("ScoutRaid 2 scouts, spam", &raid(2), 32, Pol::Spam, threads, secs, dat.clone());
        run("ScoutRaid 10 scouts, spam", &raid(10), 32, Pol::Spam, threads, secs, dat.clone());
        run("Match 1v1 Tiny, scripts", &mat(MapSize::Tiny, vec![Script], vec![Script]), 8, Pol::None, threads, secs, dat.clone());
        run("Match 1v1 Tiny, RL slot spam", &mat(MapSize::Tiny, vec![Rl], vec![Script]), 8, Pol::Spam, threads, secs, dat.clone());
        run("Match 4v4 Large, scripts", &mat(MapSize::Large, vec![Script; 4], vec![Script; 4]), 4, Pol::None, threads, secs, dat.clone());
    }
}
