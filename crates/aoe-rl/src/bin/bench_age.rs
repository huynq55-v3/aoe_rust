//! Benchmarks the scripted `LênĐời2` (`skills::age`): a real 1v1 start with the map's own
//! wildlife (Tiny or Small, Hill Country or Highland, Greek; TC and 3 villagers, the
//! start resources), the enemy doing nothing. Runs until the Tool Age, or 30 game minutes.
//! Sweeps how many villagers the TC makes.
//!
//!   cargo run --release -p aoe-rl --bin bench_age -- [--maps 32] [--vils 8,10,12,14,16,20]

use aoe_core::{Age, CivChoice, CivId, MapSize, MapType, UnitKind, World};
use aoe_env::scenario::two_side_config;
use aoe_rl::skills::age::AgeUp;
use aoe_rl::skills::{Belief, Ctx, EmitStats, P1, Skill, Status};
use rayon::prelude::*;

const MAX_SECS: u32 = 30 * 60;
/// Time in the engine, belief update, and the script (AGE_PROF prints them).
static STEP_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static BELIEF_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static SKILL_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn start(seed: u64, dat: Option<&aoe_assets::DatFile>) -> World {
    let size = if seed % 2 == 0 { MapSize::Tiny } else { MapSize::Small };
    let mut cfg = two_side_config(size, 1, 1, seed);
    cfg.map_type = match std::env::var("AGE_MAP").as_deref() {
        Ok("highland") => MapType::Highland,
        Ok("mix") => [MapType::HillCountry, MapType::Highland][(seed / 2 % 2) as usize],
        _ => MapType::HillCountry,
    };
    for s in &mut cfg.players {
        s.civ = CivChoice::Fixed(CivId::Shang);
    }
    World::new(cfg, dat)
}

#[derive(Default, Clone)]
struct Res {
    tool: Option<f32>,
    clicked: Option<f32>,
    vils: usize,
    dead: usize,
    log: Vec<String>,
    /// Food in stock the moment the Bronze Age buildings are done (the script's end).
    food: f32,
    /// Seconds to the Bronze Age buildings done.
    bronze: Option<f32>,
    emit: EmitStats,
    /// Gap (tiles) from each gazelle, the frame it dies, to the nearest completed drop.
    gz_gaps: Vec<f32>,
    /// Same for elephants.
    el_gaps: Vec<f32>,
    /// First tick an elephant was known (belief), if ever.
    el_seen: Option<f32>,
    /// TC idle seconds before the Tool Age click while short of the target villagers:
    /// [food < 50, no pop room, other]; and the house-wait spans' longest.
    tc_idle: [f32; 3],
    /// Seconds when the target villager count was first reached.
    full_at: Option<f32>,
    /// TC idle seconds before the click with the target villagers reached.
    idle_full: f32,
}

/// Straight gap from `p` to the nearest edge of P1's completed TC / Storage Pit.
fn drop_gap(w: &World, p: glam::Vec2) -> f32 {
    w.entities
        .iter()
        .filter(|e| e.owner == P1 && matches!(e.kind, UnitKind::TownCenter | UnitKind::StoragePit) && e.is_completed() && !e.is_dying())
        .map(|e| {
            let (fw, fh) = e.kind.footprint();
            let half = glam::Vec2::new(fw as f32, fh as f32) * 0.5;
            ((p - e.pos).abs() - half).max(glam::Vec2::ZERO).length()
        })
        .fold(f32::MAX, f32::min)
}

fn run(seed: u64, dat: Option<&aoe_assets::DatFile>, target: usize) -> Res {
    let mut w = start(seed, dat);
    let mut belief = Belief::new(&w, P1);
    let mut stats = EmitStats::default();
    let mut sk = AgeUp::new(&belief, target);
    sk.bronze_prep = std::env::var("AGE_BRONZE").is_ok();
    sk.random = std::env::var("AGE_RANDOM").ok().and_then(|p| p.parse().ok()).unwrap_or(0.0);
    sk.seed(seed * 7919 + std::env::var("AGE_RSEED").ok().and_then(|p| p.parse().ok()).unwrap_or(0));
    let mut cmds = Vec::new();
    let mut res = Res::default();
    let mut ever: Vec<aoe_core::EntityId> = Vec::new();
    let mut gz_dead: Vec<aoe_core::EntityId> = Vec::new();
    for f in 0..30 * MAX_SECS {
        let now = std::mem::take(&mut cmds);
        let t0 = std::time::Instant::now();
        w.step(&now);
        STEP_NS.fetch_add(t0.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
        if f % 30 == 0 {
            for e in w.entities.iter().filter(|e| e.owner == P1 && e.kind == UnitKind::Villager) {
                if !ever.contains(&e.id) {
                    ever.push(e.id);
                }
            }
        }
        for e in w.entities.iter().filter(|e| matches!(e.kind, UnitKind::Gazelle | UnitKind::Elephant) && (e.is_dying() || e.is_carcass || e.hp <= 0.0)) {
            if !gz_dead.contains(&e.id) {
                gz_dead.push(e.id);
                let g = drop_gap(&w, e.pos);
                if e.kind == UnitKind::Gazelle { res.gz_gaps.push(g) } else { res.el_gaps.push(g) }
            }
        }
        if res.el_seen.is_none() && belief.live_wildlife(UnitKind::Elephant).next().is_some() {
            res.el_seen = Some(f as f32 / 30.0);
        }
        let n_vils = belief.own_villagers().count();
        if res.full_at.is_none() && n_vils >= target {
            res.full_at = Some(f as f32 / 30.0);
        }
        if sk.clicked_at.is_none()
            && n_vils >= target
            && belief.own_buildings().any(|e| e.kind == UnitKind::TownCenter && e.train_queue_len == 0)
        {
            res.idle_full += 1.0 / 30.0;
        }
        if sk.clicked_at.is_none()
            && let Some(tc) = belief.own_buildings().find(|e| e.kind == UnitKind::TownCenter)
            && tc.train_queue_len == 0
            && n_vils < target
        {
            let k = if belief.resources_stock.food < 50.0 {
                0
            } else if belief.pop >= belief.pop_cap {
                1
            } else {
                2
            };
            res.tc_idle[k] += 1.0 / 30.0;
        }
        let t1 = std::time::Instant::now();
        belief.update(&w);
        BELIEF_NS.fetch_add(t1.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
        let t2 = std::time::Instant::now();
        let mut ctx = Ctx::new(&mut w, P1, &mut cmds, &mut stats);
        let st = sk.step(&mut ctx, &belief);
        SKILL_NS.fetch_add(t2.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
        match st {
            Status::Running => {}
            Status::Done => {
                res.bronze = sk.bronze_at.map(|_| f as f32 / 30.0);
                res.food = belief.resources_stock.food;
                break;
            }
            Status::Failed | Status::Cancelled => break,
        }
    }
    let alive = w.entities.iter().filter(|e| e.owner == P1 && e.kind == UnitKind::Villager && !e.is_dying()).count();
    res.vils = alive;
    res.dead = ever.len().saturating_sub(alive);
    res.clicked = sk.clicked_at.map(|t| t as f32 / 30.0);
    res.tool = sk.tool_at.map(|t| t as f32 / 30.0);
    res.log = sk.log.clone();
    res.emit = stats;
    let _ = w.player(P1).age == Age::Tool;
    res
}

/// Bronze Age's food cost (the user's goal: enough food for it on reaching Tool Age).
const BRONZE_FOOD: f32 = 800.0;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let maps: u64 = args.iter().position(|a| a == "--maps").and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(32);
    let vils: Vec<usize> = args
        .iter()
        .position(|a| a == "--vils")
        .and_then(|i| args.get(i + 1))
        .map_or(vec![8, 10, 12, 14, 16, 20], |s| s.split(',').filter_map(|x| x.parse().ok()).collect());
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    println!("dat: {} ({}), planner: {}", dat.is_some(), path.display(), aoe_rl::envs::hunt_group::planner_tag());
    for &target in &vils {
        let rs: Vec<Res> = (1..=maps).into_par_iter().map(|s| run(s, dat.as_ref(), target)).collect();
        let ok: Vec<&Res> = rs.iter().filter(|r| r.tool.is_some()).collect();
        let mut t: Vec<f32> = ok.iter().map(|r| r.tool.unwrap()).collect();
        t.sort_by(f32::total_cmp);
        let fmt = |s: f32| format!("{}:{:02}", (s / 60.0) as u32, (s % 60.0) as u32);
        let food_mean = ok.iter().map(|r| r.food).sum::<f32>() / ok.len().max(1) as f32;
        let food_500 = ok.iter().filter(|r| r.food >= 500.0).count();
        println!(
            "target {target:>2} villagers: Tool Age on {}/{} maps; time mean {} median {} (best {}, worst {}), clicked at {} mean, food mean {food_mean:.0} (>=500 on {food_500}/{}), villagers {:.1}, dead {:.2}/map",
            ok.len(),
            rs.len(),
            fmt(t.iter().sum::<f32>() / t.len().max(1) as f32),
            fmt(t.get(t.len() / 2).copied().unwrap_or(0.0)),
            fmt(t.first().copied().unwrap_or(0.0)),
            fmt(t.last().copied().unwrap_or(0.0)),
            fmt(ok.iter().filter_map(|r| r.clicked).sum::<f32>() / ok.len().max(1) as f32),
            ok.len(),
            rs.iter().map(|r| r.vils).sum::<usize>() as f32 / rs.len() as f32,
            rs.iter().map(|r| r.dead).sum::<usize>() as f32 / rs.len() as f32
        );
        // The user's goal: Bronze Age (800 food) clicked the moment its buildings are up.
        let br: Vec<&Res> = rs.iter().filter(|r| r.bronze.is_some()).collect();
        println!(
            "    Bronze Age buildings done on {}/{} maps, mean {}; food then: mean {:.0}, at least {BRONZE_FOOD:.0} on {}/{} maps",
            br.len(),
            rs.len(),
            fmt(br.iter().filter_map(|r| r.bronze).sum::<f32>() / br.len().max(1) as f32),
            br.iter().map(|r| r.food).sum::<f32>() / br.len().max(1) as f32,
            br.iter().filter(|r| r.food >= BRONZE_FOOD).count(),
            br.len()
        );
        let gaps: Vec<f32> = rs.iter().flat_map(|r| r.gz_gaps.iter().copied()).collect();
        let bin = |lo: f32, hi: f32| gaps.iter().filter(|&&g| g > lo && g <= hi).count();
        let mut per: Vec<String> = Vec::new();
        for (i, r) in rs.iter().enumerate() {
            let far = r.gz_gaps.iter().filter(|&&g| g > 4.0).count();
            if far > 0 {
                per.push(format!("{}:{far}/{}", i + 1, r.gz_gaps.len()));
            }
        }
        println!(
            "    gazelles killed: {} ({:.1}/map); gap to the nearest drop when killed: <=1 tile {}, 1-4 {}, 4-8 {}, 8-15 {}, >15 {}; maps with kills > 4 tiles away (far/all): {}",
            gaps.len(),
            gaps.len() as f32 / rs.len() as f32,
            bin(-1.0, 1.0),
            bin(1.0, 4.0),
            bin(4.0, 8.0),
            bin(8.0, 15.0),
            bin(15.0, f32::MAX),
            per.join(" ")
        );
        let n = rs.len().max(1) as f32;
        let idle: [f32; 3] = std::array::from_fn(|k| rs.iter().map(|r| r.tc_idle[k]).sum::<f32>() / n);
        let per: Vec<String> = rs.iter().enumerate().map(|(i, r)| format!("{}:{:.0}/{:.0}/{:.0}", i + 1, r.tc_idle[0], r.tc_idle[1], r.tc_idle[2])).collect();
        println!(
            "    TC idle before the click (s per game): no food {:.0}, no house room {:.0}, other {:.0}; per map (food/house/other): {}",
            idle[0], idle[1], idle[2], per.join(" ")
        );
        let fmt2 = |s: f32| format!("{}:{:02}", (s / 60.0) as u32, (s % 60.0) as u32);
        let full: Vec<String> = rs
            .iter()
            .enumerate()
            .map(|(i, r)| format!("{}:{}->{}", i + 1, r.full_at.map_or("-".into(), fmt2), r.clicked.map_or("-".into(), fmt2)))
            .collect();
        println!(
            "    TC idle with {target} villagers already, before the click: {:.0} s per game; per map (target reached -> click): {}",
            rs.iter().map(|r| r.idle_full).sum::<f32>() / n,
            full.join(" ")
        );
        let lures = |r: &Res| r.log.iter().filter(|l| l.contains("elephant lure")).count();
        let el: Vec<String> = rs
            .iter()
            .enumerate()
            .map(|(i, r)| {
                format!(
                    "{}:seen {} lures {} killed {}{}",
                    i + 1,
                    r.el_seen.map_or("-".into(), fmt2),
                    lures(r),
                    r.el_gaps.len(),
                    if r.el_gaps.is_empty() { String::new() } else { format!(" (gaps {:?})", r.el_gaps.iter().map(|g| g.round() as i32).collect::<Vec<_>>()) }
                )
            })
            .collect();
        println!(
            "    elephants: seen on {}/{} maps, lures started on {}, killed {} in all; per map: {}",
            rs.iter().filter(|r| r.el_seen.is_some()).count(),
            rs.len(),
            rs.iter().filter(|r| lures(r) > 0).count(),
            rs.iter().map(|r| r.el_gaps.len()).sum::<usize>(),
            el.join(" | ")
        );
        let sh = aoe_rl::envs::hunt_group::shot_stats();
        println!("    live gazelles shot (cumulative): home {}, push gave up {}, cornered {}, no walk home {}, other {}", sh[0], sh[1], sh[2], sh[3], sh[4]);
        {
            use aoe_rl::envs::hunt_one::{GIVE_UPS, GIVE_UP_DIST};
            let r = std::sync::atomic::Ordering::Relaxed;
            let d = GIVE_UP_DIST.lock().unwrap();
            let n = d.len().max(1) as f32;
            println!(
                "    pushes given up: stalled {}, too long {}; walk home at start mean {:.1}, at give-up mean {:.1} tiles",
                GIVE_UPS[0].load(r),
                GIVE_UPS[1].load(r),
                d.iter().map(|x| x.0).sum::<f32>() / n,
                d.iter().map(|x| x.1).sum::<f32>() / n
            );
        }
        let mut emit = EmitStats::default();
        for r in &rs {
            emit.merge(&r.emit);
        }
        println!(
            "    cmds: emitted {}, blocked {} (engine {}, policy {}; gather {}, build {}, train {}, move {}, age {})",
            emit.emitted,
            emit.blocked_total(),
            emit.blocked_engine,
            emit.blocked_policy,
            emit.blocked_gather,
            emit.blocked_build,
            emit.blocked_train,
            emit.blocked_move,
            emit.blocked_age
        );
        if std::env::var("AGE_PROF").is_ok() {
            let r = std::sync::atomic::Ordering::Relaxed;
            eprintln!(
                "CPU time: engine {:.1} s, belief {:.1} s, script {:.1} s",
                STEP_NS.load(r) as f64 * 1e-9,
                BELIEF_NS.load(r) as f64 * 1e-9,
                SKILL_NS.load(r) as f64 * 1e-9
            );
        }
        if std::env::var("AGE_TIMES").is_ok() {
            let t: Vec<String> = rs.iter().enumerate().map(|(i, r)| format!("{}:{:.0}", i + 1, r.tool.unwrap_or(-1.0))).collect();
            eprintln!("per map (s): {}", t.join(" "));
        }
        if std::env::var("AGE_LOG").is_ok() {
            for (i, r) in rs.iter().enumerate().take(3) {
                eprintln!("map {}: {:?} | {}", i + 1, r.tool, r.log.join("; "));
            }
            for (i, r) in rs.iter().enumerate().filter(|(_, r)| r.tool.is_none()) {
                eprintln!("FAILED map {}: {}", i + 1, r.log.join("; "));
            }
        }
    }
}
