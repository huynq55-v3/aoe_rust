//! Headless performance benchmark for aoe-core (RL readiness audit).
//!
//! Usage:
//!   cargo run --release --bin bench                      # all scenarios, fallback stats
//!   cargo run --release --bin bench -- --dat ~/AOE1      # use empires.dat unit stats
//!   cargo run --release --bin bench -- --quick           # shorter runs
//!   cargo run --release --bin bench --features prof      # + phase / pathfinding breakdown
//!
//! "N units" in the combat scenario means N units in total (N/2 per side).

use aoe_assets::DatFile;
use aoe_core::{Command, PlayerId, ScriptedAi, UnitKind, World, find_path, prof};
use glam::Vec2;
use std::path::PathBuf;
use std::time::Instant;

const MAP: usize = 96;
/// Ticks per game minute (60 s at `TICK_RATE`).
const TPM: usize = 60 * aoe_core::TICK_RATE as usize;

struct Args {
    dat: Option<DatFile>,
    quick: bool,
    threads: Vec<usize>,
}

fn parse_args() -> Args {
    let mut dat_root: Option<PathBuf> = None;
    let mut quick = false;
    let mut threads: Option<Vec<usize>> = None;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--dat" => dat_root = it.next().map(PathBuf::from),
            "--quick" => quick = true,
            "--threads" => {
                threads = it
                    .next()
                    .map(|s| s.split(',').filter_map(|x| x.parse().ok()).collect())
            }
            other => eprintln!("ignoring unknown arg {other}"),
        }
    }
    let dat = dat_root.and_then(|root| {
        for rel in ["data2/empires.dat", "data/Empires.dat", "data/empires.dat"] {
            let p = root.join(rel);
            if p.exists() {
                match DatFile::load_file(&p) {
                    Ok(d) => {
                        println!("# using unit stats from {}", p.display());
                        return Some(d);
                    }
                    Err(e) => eprintln!("failed to load {}: {e}", p.display()),
                }
            }
        }
        None
    });
    let ncpu = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    let threads = threads.unwrap_or_else(|| {
        let mut v = vec![1, 2, 4];
        if ncpu > 4 {
            v.push(ncpu);
        }
        v.dedup();
        v
    });
    Args { dat, quick, threads }
}

// ------------------------------------------------------------------ helpers

fn walkable_free(w: &World, p: Vec2, taken: &mut Vec<(i32, i32)>) -> Vec2 {
    for r in 0..20i32 {
        for dy in -r..=r {
            for dx in -r..=r {
                if dx.abs() != r && dy.abs() != r {
                    continue;
                }
                let (x, y) = (p.x as i32 + dx, p.y as i32 + dy);
                if w.map.is_walkable(x, y) && !taken.contains(&(x, y)) {
                    taken.push((x, y));
                    return Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                }
            }
        }
    }
    p
}

fn army_kind(i: usize) -> UnitKind {
    match i % 4 {
        0 | 1 => UnitKind::Axeman,
        2 => UnitKind::Bowman,
        _ => UnitKind::Scout,
    }
}

/// Spawns two armies of `per_side` units between the bases and orders them to attack-move.
fn setup_combat(per_side: usize, seed: u64, dat: Option<&DatFile>) -> (World, Vec<(PlayerId, Command)>) {
    let mut w = World::new_skirmish(MAP, MAP, seed, dat);
    let c = Vec2::new(MAP as f32 * 0.5, MAP as f32 * 0.5);
    let a1 = c + Vec2::new(-10.0, 10.0);
    let a2 = c + Vec2::new(10.0, -10.0);
    let mut taken = Vec::new();
    let mut ids1 = Vec::new();
    let mut ids2 = Vec::new();
    for (owner, center, ids) in [(PlayerId::PLAYER1, a1, &mut ids1), (PlayerId::PLAYER2, a2, &mut ids2)] {
        for i in 0..per_side {
            let p = walkable_free(&w, center, &mut taken);
            let id = w.spawn_entity(owner, army_kind(i), p, 0, 1.0, (p.x as i32, p.y as i32));
            ids.push(id);
        }
    }
    let cmds = vec![
        (PlayerId::PLAYER1, Command::AttackMove { units: ids1, target: a2 }),
        (PlayerId::PLAYER2, Command::AttackMove { units: ids2, target: a1 }),
    ];
    (w, cmds)
}

fn military_alive(w: &World, p: PlayerId) -> usize {
    w.entities
        .iter()
        .filter(|e| e.owner == p && e.kind.is_military() && !e.is_dying())
        .count()
}

struct CombatResult {
    engaged_ticks: u64,
    engaged_secs: f64,
    total_ticks: u64,
    total_secs: f64,
    survivors: (usize, usize),
    entities: usize,
}

fn run_combat(per_side: usize, seed: u64, max_ticks: u64, dat: Option<&DatFile>) -> CombatResult {
    let (mut w, cmds) = setup_combat(per_side, seed, dat);
    let entities = w.entities.len();
    let t0 = Instant::now();
    w.step(&cmds);
    let mut engaged_ticks = 1;
    let mut engaged_secs = 0.0;
    let mut resolved = false;
    for _ in 1..max_ticks {
        w.step(&[]);
        if !resolved {
            engaged_ticks += 1;
            if military_alive(&w, PlayerId::PLAYER1) == 0 || military_alive(&w, PlayerId::PLAYER2) == 0 {
                resolved = true;
                engaged_secs = t0.elapsed().as_secs_f64();
            }
        }
    }
    let total_secs = t0.elapsed().as_secs_f64();
    if !resolved {
        engaged_secs = total_secs;
    }
    CombatResult {
        engaged_ticks,
        engaged_secs,
        total_ticks: max_ticks,
        total_secs,
        survivors: (military_alive(&w, PlayerId::PLAYER1), military_alive(&w, PlayerId::PLAYER2)),
        entities,
    }
}

fn ai_step(w: &mut World, a1: &mut ScriptedAi, a2: &mut ScriptedAi) {
    let mut c = a1.decide(w);
    c.extend(a2.decide(w));
    w.step(&c);
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

fn print_prof(label: &str, ticks: u64) {
    if !prof::ENABLED {
        return;
    }
    let c = prof::snapshot();
    let total: u64 = c.phase_ns.iter().sum();
    println!("  [prof] {label}: {ticks} ticks, {:.1} µs/tick inside step()", total as f64 / ticks as f64 / 1e3);
    let mut phases: Vec<_> = prof::PHASE_NAMES.iter().zip(c.phase_ns.iter()).collect();
    phases.sort_by(|a, b| b.1.cmp(a.1));
    let line: Vec<String> = phases
        .iter()
        .filter(|(_, ns)| **ns > 0)
        .map(|(n, ns)| format!("{n} {:.1}%", **ns as f64 * 100.0 / total.max(1) as f64))
        .collect();
    println!("  [prof]   phases: {}", line.join(", "));
    println!(
        "  [prof]   find_path: {:.2} calls/tick, {:.1} µs/call, {:.0} nodes/call, {:.1}% of step time, {} returned empty",
        c.path_calls as f64 / ticks as f64,
        c.path_ns as f64 / c.path_calls.max(1) as f64 / 1e3,
        c.path_expanded as f64 / c.path_calls.max(1) as f64,
        c.path_ns as f64 * 100.0 / total.max(1) as f64,
        c.path_empty
    );
    println!(
        "  [prof]   spatial query: {:.1} calls/tick, {:.1} candidates/call; O(N) entity scans: {:.2}/tick",
        c.query_calls as f64 / ticks as f64,
        c.query_candidates as f64 / c.query_calls.max(1) as f64,
        c.linear_scans as f64 / ticks as f64
    );
}

// ------------------------------------------------------------------ scenarios

fn bench_combat(args: &Args) {
    println!("\n== 1. Combat (headless, 96x96 skirmish map, AttackMove into each other) ==");
    println!("   army mix per side: 50% Axeman, 25% Bowman, 25% Scout");
    println!(
        "   {:>6} {:>9} {:>11} {:>13} {:>11} {:>10} {:>9}",
        "units", "entities", "engaged_t", "engaged_tps", "total_tps", "survivors", "x_realtime"
    );
    let max_ticks = if args.quick { 600 } else { 1200 };
    let reps = if args.quick { 1 } else { 3 };
    for total in [20usize, 50, 200] {
        let mut eng = Vec::new();
        let mut tot = Vec::new();
        let mut last = None;
        prof::reset();
        for r in 0..reps {
            let res = run_combat(total / 2, 100 + r as u64, max_ticks, args.dat.as_ref());
            eng.push(res.engaged_ticks as f64 / res.engaged_secs);
            tot.push(res.total_ticks as f64 / res.total_secs);
            last = Some(res);
        }
        let res = last.unwrap();
        let tps = median(tot);
        println!(
            "   {:>6} {:>9} {:>11} {:>13.0} {:>11.0} {:>10} {:>8.0}x",
            total,
            res.entities,
            res.engaged_ticks,
            median(eng),
            tps,
            format!("{}/{}", res.survivors.0, res.survivors.1),
            tps / aoe_core::TICK_RATE as f64
        );
        print_prof(&format!("combat {total}"), max_ticks * reps as u64);
    }
}

fn bench_economy(args: &Args) -> World {
    let minutes = if args.quick { 5 } else { 10 };
    println!("\n== 2. Economy game: ScriptedAi vs ScriptedAi, {minutes} game-minutes, 96x96 ==");
    println!(
        "   {:>6} {:>9} {:>9} {:>9} {:>11} {:>10} {:>14}",
        "minute", "entities", "pop p1", "pop p2", "step_tps", "ai_us/t", "age p1/p2"
    );
    let mut w = World::new_skirmish(MAP, MAP, 42, args.dat.as_ref());
    let mut a1 = ScriptedAi::new(PlayerId::PLAYER1);
    let mut a2 = ScriptedAi::new(PlayerId::PLAYER2);
    prof::reset();
    let mut total_step = 0.0;
    for m in 1..=minutes {
        let mut step_s = 0.0;
        let mut ai_s = 0.0;
        for _ in 0..TPM {
            let t = Instant::now();
            let mut c = a1.decide(&w);
            c.extend(a2.decide(&w));
            let t1 = Instant::now();
            w.step(&c);
            step_s += t1.elapsed().as_secs_f64();
            ai_s += (t1 - t).as_secs_f64();
        }
        total_step += step_s;
        println!(
            "   {:>6} {:>9} {:>9} {:>9} {:>11.0} {:>10.2} {:>14}",
            m,
            w.entities.len(),
            format!("{}/{}", w.player(PlayerId::PLAYER1).pop, w.player(PlayerId::PLAYER1).pop_cap),
            format!("{}/{}", w.player(PlayerId::PLAYER2).pop, w.player(PlayerId::PLAYER2).pop_cap),
            TPM as f64 / step_s,
            ai_s / TPM as f64 * 1e6,
            format!("{:?}/{:?}", w.player(PlayerId::PLAYER1).age, w.player(PlayerId::PLAYER2).age),
        );
    }
    println!(
        "   overall: {:.0} ticks/s (step only) = {:.0}x realtime; winner={:?}",
        (minutes * TPM) as f64 / total_step,
        (minutes * TPM) as f64 / total_step / aoe_core::TICK_RATE as f64,
        w.winner
    );
    let r1 = w.player(PlayerId::PLAYER1).resources;
    println!(
        "   P1 bank at end: food {:.0} wood {:.0} gold {:.0} stone {:.0}",
        r1.food, r1.wood, r1.gold, r1.stone
    );
    print_prof("economy", (minutes * TPM) as u64);
    w
}

fn approx_bytes(w: &World) -> usize {
    use std::mem::size_of;
    let ents: usize = w
        .entities
        .iter()
        .map(|e| size_of::<aoe_core::Entity>() + e.path.capacity() * 8 + e.train_queue.capacity() * 16)
        .sum();
    let cells = w.map.width * w.map.height;
    ents + w.projectiles.len() * size_of::<aoe_core::Projectile>() + cells * 4 + cells * 2
        + w.entities.len() * 16 /* id index */ + w.entities.len() * 8 /* spatial */
}

fn bench_clone(args: &Args, late: &World) {
    println!("\n== 3. Snapshot cost (World::clone; World does NOT implement Serialize) ==");
    let mut early = World::new_skirmish(MAP, MAP, 42, args.dat.as_ref());
    let mut mid = early.clone();
    let mut a1 = ScriptedAi::new(PlayerId::PLAYER1);
    let mut a2 = ScriptedAi::new(PlayerId::PLAYER2);
    for _ in 0..3600 {
        ai_step(&mut mid, &mut a1, &mut a2);
    }
    let (combat, _) = setup_combat(100, 7, args.dat.as_ref());
    for (label, w) in [
        ("tick 0", &mut early),
        ("3 min", &mut mid),
        ("end of eco game", &mut late.clone()),
        ("combat 200", &mut combat.clone()),
    ] {
        let n = 2000;
        let t = Instant::now();
        let mut keep = 0usize;
        for _ in 0..n {
            let c = std::hint::black_box(w.clone());
            keep += c.entities.len();
        }
        let us = t.elapsed().as_secs_f64() / n as f64 * 1e6;
        // clone_from reuses allocations (closer to resetting a pooled env).
        let mut target = w.clone();
        let t = Instant::now();
        for _ in 0..n {
            target.clone_from(std::hint::black_box(w));
        }
        let us_from = t.elapsed().as_secs_f64() / n as f64 * 1e6;
        println!(
            "   {:<16} entities {:>5}  clone {:>7.1} µs  clone_from {:>7.1} µs  ~{:>5} KiB  ({})",
            label,
            w.entities.len(),
            us,
            us_from,
            approx_bytes(w) / 1024,
            keep / n
        );
    }
}

fn bench_parallel(args: &Args) {
    println!("\n== 4. Parallel envs (one World per OS thread, independent seeds) ==");
    let ticks: u64 = if args.quick { 2400 } else { 6000 };
    println!("   eco env: ScriptedAi x2 for {ticks} ticks; combat env: 50 units for 600 ticks");
    println!("   {:>8} {:>16} {:>12} {:>18} {:>12}", "threads", "eco agg tps", "eco/thread", "combat50 agg tps", "efficiency");
    let mut base = 0.0;
    for &n in &args.threads {
        let dat = args.dat.clone();
        let t = Instant::now();
        let hs: Vec<_> = (0..n)
            .map(|i| {
                let dat = dat.clone();
                std::thread::spawn(move || {
                    let mut w = World::new_skirmish(MAP, MAP, 1000 + i as u64, dat.as_ref());
                    let mut a1 = ScriptedAi::new(PlayerId::PLAYER1);
                    let mut a2 = ScriptedAi::new(PlayerId::PLAYER2);
                    for _ in 0..ticks {
                        ai_step(&mut w, &mut a1, &mut a2);
                    }
                    w.tick
                })
            })
            .collect();
        let done: u64 = hs.into_iter().map(|h| h.join().unwrap()).sum();
        let eco = done as f64 / t.elapsed().as_secs_f64();

        let t = Instant::now();
        let hs: Vec<_> = (0..n)
            .map(|i| {
                let dat = dat.clone();
                std::thread::spawn(move || run_combat(25, 500 + i as u64, 600, dat.as_ref()).total_ticks)
            })
            .collect();
        let done: u64 = hs.into_iter().map(|h| h.join().unwrap()).sum();
        let cmb = done as f64 / t.elapsed().as_secs_f64();
        if n == 1 {
            base = eco;
        }
        println!(
            "   {:>8} {:>16.0} {:>12.0} {:>18.0} {:>11.0}%",
            n,
            eco,
            eco / n as f64,
            cmb,
            eco / (base * n as f64) * 100.0
        );
    }
}

fn bench_pathfinding(args: &Args) {
    println!("\n== 5. find_path micro-benchmark (96x96 skirmish map, max_nodes=900 as in Move) ==");
    let w = World::new_skirmish(MAP, MAP, 42, args.dat.as_ref());
    let mut rng = 0x1234_5678_u64;
    let mut next = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    for dist in [5.0f32, 15.0, 40.0, 80.0] {
        let mut n = 0;
        let mut empty = 0;
        let mut short = 0;
        let t = Instant::now();
        while n < 2000 {
            let s = Vec2::new((next() % MAP as u64) as f32 + 0.5, (next() % MAP as u64) as f32 + 0.5);
            let ang = (next() % 6283) as f32 / 1000.0;
            let g = s + Vec2::new(ang.cos(), ang.sin()) * dist;
            if !w.map.is_walkable(s.x as i32, s.y as i32)
                || g.x < 1.0
                || g.y < 1.0
                || g.x > MAP as f32 - 1.0
                || g.y > MAP as f32 - 1.0
            {
                continue;
            }
            let p = std::hint::black_box(find_path(&w.map, s, g, 900));
            if p.is_empty() {
                empty += 1;
            } else if p.last().unwrap().distance(g) > 1.5 {
                short += 1;
            }
            n += 1;
        }
        println!(
            "   dist {:>4.0}: {:>7.1} µs/call   empty {:>4.1}%   ended >1.5 tiles from goal {:>4.1}%",
            dist,
            t.elapsed().as_secs_f64() / n as f64 * 1e6,
            empty as f64 * 100.0 / n as f64,
            short as f64 * 100.0 / n as f64
        );
    }
}

fn bench_observe(args: &Args, late: &World) {
    println!("\n== 6. World::observe() cost (fog-masked entity lists + full fog grid copy) ==");
    let (combat, _) = setup_combat(100, 7, args.dat.as_ref());
    for (label, w) in [("end of eco game", late), ("combat 200", &combat)] {
        let n = 2000;
        let t = Instant::now();
        let mut k = 0;
        for _ in 0..n {
            let o = std::hint::black_box(w.observe(PlayerId::PLAYER1));
            k += o.own_entities.len() + o.visible_enemies.len() + o.known_resources.len();
        }
        println!(
            "   {:<16} {:>6.1} µs/call  ({} observed entities, fog grid {} cells)",
            label,
            t.elapsed().as_secs_f64() / n as f64 * 1e6,
            k / n,
            w.map.width * w.map.height
        );
    }
}

fn main() {
    let args = parse_args();
    println!(
        "# aoe-core headless benchmark | map {MAP}x{MAP} | TICK_RATE {:.0} Hz | prof counters: {} | stats: {}",
        aoe_core::TICK_RATE,
        if prof::ENABLED { "ON (adds overhead)" } else { "off" },
        if args.dat.is_some() { "empires.dat" } else { "built-in fallback" }
    );
    println!(
        "# cpus available: {}",
        std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0)
    );
    bench_combat(&args);
    let late = bench_economy(&args);
    bench_clone(&args, &late);
    bench_observe(&args, &late);
    bench_parallel(&args);
    bench_pathfinding(&args);
}
