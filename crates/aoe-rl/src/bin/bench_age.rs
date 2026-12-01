//! Benchmarks the scripted `LênĐời2` (`skills::age`): a real 1v1 start with the map's own
//! wildlife (Tiny or Small, Hill Country or Highland, Greek; TC and 3 villagers, the
//! start resources), the enemy doing nothing. Runs until the Tool Age, or 30 game minutes.
//! Sweeps how many villagers the TC makes.
//!
//!   cargo run --release -p aoe-rl --bin bench_age -- [--maps 32] [--vils 8,10,12,14,16,20]

use aoe_core::{Age, CivChoice, CivId, MapSize, MapType, UnitKind, World};
use aoe_env::scenario::two_side_config;
use aoe_rl::skills::age::AgeUp;
use aoe_rl::skills::{P1, Status};
use rayon::prelude::*;

const MAX_SECS: u32 = 30 * 60;
/// Time in the engine and in the script (AGE_PROF prints them).
static STEP_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static SKILL_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn start(seed: u64, dat: Option<&aoe_assets::DatFile>) -> World {
    let size = if seed % 2 == 0 { MapSize::Tiny } else { MapSize::Small };
    let mut cfg = two_side_config(size, 1, 1, seed);
    cfg.map_type = [MapType::HillCountry, MapType::Highland][(seed / 2 % 2) as usize];
    for s in &mut cfg.players {
        s.civ = CivChoice::Fixed(CivId::Greek);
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
}

fn run(seed: u64, dat: Option<&aoe_assets::DatFile>, target: usize) -> Res {
    let mut w = start(seed, dat);
    let mut sk = AgeUp::new(&w, target);
    sk.bronze_prep = std::env::var("AGE_BRONZE").is_ok();
    sk.random = std::env::var("AGE_RANDOM").ok().and_then(|p| p.parse().ok()).unwrap_or(0.0);
    sk.seed(seed * 7919 + std::env::var("AGE_RSEED").ok().and_then(|p| p.parse().ok()).unwrap_or(0));
    let mut cmds = Vec::new();
    let mut res = Res::default();
    let mut ever: Vec<aoe_core::EntityId> = Vec::new();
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
        let t1 = std::time::Instant::now();
        let st = sk.tick(&mut w, &mut cmds);
        SKILL_NS.fetch_add(t1.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
        match st {
            Status::Running => {}
            Status::Done => {
                res.bronze = sk.bronze_at.map(|_| f as f32 / 30.0);
                res.food = w.player(P1).resources.food;
                break;
            }
            Status::Failed => break,
        }
    }
    let alive = w.entities.iter().filter(|e| e.owner == P1 && e.kind == UnitKind::Villager && !e.is_dying()).count();
    res.vils = alive;
    res.dead = ever.len().saturating_sub(alive);
    res.clicked = sk.clicked_at.map(|t| t as f32 / 30.0);
    res.tool = sk.tool_at.map(|t| t as f32 / 30.0);
    res.log = sk.log.clone();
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
    for &target in &vils {
        let rs: Vec<Res> = (1..=maps).into_par_iter().map(|s| run(s, dat.as_ref(), target)).collect();
        let ok: Vec<&Res> = rs.iter().filter(|r| r.tool.is_some()).collect();
        let mut t: Vec<f32> = ok.iter().map(|r| r.tool.unwrap()).collect();
        t.sort_by(f32::total_cmp);
        let fmt = |s: f32| format!("{}:{:02}", (s / 60.0) as u32, (s % 60.0) as u32);
        println!(
            "target {target:>2} villagers: Tool Age on {}/{} maps; time mean {} median {} (best {}, worst {}), clicked at {} mean, villagers {:.1}, dead {:.2}/map",
            ok.len(),
            rs.len(),
            fmt(t.iter().sum::<f32>() / t.len().max(1) as f32),
            fmt(t.get(t.len() / 2).copied().unwrap_or(0.0)),
            fmt(t.first().copied().unwrap_or(0.0)),
            fmt(t.last().copied().unwrap_or(0.0)),
            fmt(ok.iter().filter_map(|r| r.clicked).sum::<f32>() / ok.len().max(1) as f32),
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
        if std::env::var("AGE_PROF").is_ok() {
            let r = std::sync::atomic::Ordering::Relaxed;
            eprintln!("CPU time: engine {:.1} s, script {:.1} s", STEP_NS.load(r) as f64 * 1e-9, SKILL_NS.load(r) as f64 * 1e-9);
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
