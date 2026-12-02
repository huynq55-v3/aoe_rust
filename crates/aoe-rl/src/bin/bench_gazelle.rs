//! Benchmarks `skills::gazelle` (SănHươu as a skill, on a world it does not own): per
//! episode a real 1v1 start (`hunt::template`, no wildlife), a herd of 4–7 gazelles 12–27
//! tiles from P1's TC, a Storage Pit 3–16 tiles from the herd in half the episodes (as the
//! hunt_group env), and 1–4 villagers 2–6 tiles from the TC hunting the whole herd.
//! Ends when the skill is done or after 15 game minutes.
//!
//!   [PLAN_NET=target/plan_net.bpk PLAN_TOPK=5] cargo run --release -p aoe-rl --bin bench_gazelle -- [--episodes 200]

use aoe_core::fog::SightArea;
use aoe_core::{EntityId, PlayerId, UnitKind, World};
use aoe_env::scenario::open_tile_near;
use aoe_rl::envs::hunt::template;
use aoe_rl::envs::hunt_group::HuntEnd;
use aoe_rl::envs::hunt_one::free_spot;
use aoe_rl::rng::Rng;
use aoe_rl::skills::gazelle::{GazelleHunt, HuntWay};
use aoe_rl::skills::{Belief, Ctx, EmitStats, P1, Skill, Status};
use glam::Vec2;
use rayon::prelude::*;

#[derive(Default, Clone)]
struct Res {
    n: usize,
    food: f32,
    secs: f32,
    done: bool,
    ends: Vec<HuntEnd>,
    gazelles: usize,
    pit: bool,
    /// Food delivered in the first 4 game minutes.
    food4: f32,
    /// Herd distance from the TC.
    dist: f32,
}

const MAX_SECS: u32 = 15 * 60;

fn run(base: &World, seed: u64, way: HuntWay) -> Res {
    let mut rng = Rng::new(seed);
    let mut w = base.clone();
    w.retain_entities(|e| !(e.owner == P1 && e.kind == UnitKind::Villager));
    let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().pos;
    let (mw, mh) = (w.map.width as f32, w.map.height as f32);
    let inside = |p: Vec2| p.clamp(Vec2::splat(4.0), Vec2::new(mw - 4.0, mh - 4.0));
    let at = open_tile_near(&w, inside(tc + Vec2::from_angle(rng.range(0.0, std::f32::consts::TAU)) * rng.range(12.0, 27.0)));
    let n_gz = 4 + rng.below(4);
    let herd: Vec<EntityId> = (0..n_gz)
        .map(|_| {
            let p = open_tile_near(&w, at);
            w.spawn_entity(PlayerId::GAIA, UnitKind::Gazelle, p, 0, 1.0, (p.x as i32, p.y as i32))
        })
        .collect();
    let mut pit = false;
    if rng.below(2) == 0 {
        let b = rng.range(0.0, std::f32::consts::TAU);
        if let Some(tile) = free_spot(&w, UnitKind::StoragePit, at + Vec2::from_angle(b) * rng.range(3.0, 16.0), 5) {
            let (fw, fh) = UnitKind::StoragePit.footprint();
            w.map.set_building_footprint(tile, (fw, fh), UnitKind::StoragePit, true);
            let pos = Vec2::new(tile.0 as f32 + fw as f32 * 0.5, tile.1 as f32 + fh as f32 * 0.5);
            w.spawn_entity(P1, UnitKind::StoragePit, pos, 0, 1.0, tile);
            pit = true;
        }
    }
    let n = 1 + rng.below(4);
    let vils: Vec<EntityId> = (0..n)
        .map(|_| {
            let p = open_tile_near(&w, tc + Vec2::from_angle(rng.range(0.0, std::f32::consts::TAU)) * rng.range(2.0, 6.0));
            w.spawn_entity(P1, UnitKind::Villager, p, 0, 1.0, (p.x as i32, p.y as i32))
        })
        .collect();
    let areas: Vec<SightArea> = herd
        .iter()
        .filter_map(|&g| w.entity(g))
        .map(|e| SightArea::Circle { player: P1.0, x: e.pos.x as i32, y: e.pos.y as i32, r: 4 })
        .collect();
    for &a in &areas {
        w.fog.explore(a);
    }
    let mut belief = Belief::new(&w, P1);
    for &a in &areas {
        w.fog.unexplore(a);
    }
    belief.update(&w);

    let food0 = w.player(P1).resources.food;
    let mut sk = GazelleHunt::new(&w, &belief, &vils, herd, way);
    let mut res = Res { n, gazelles: n_gz, pit, dist: at.distance(tc), secs: MAX_SECS as f32, ..Default::default() };
    let mut cmds = Vec::new();
    let mut stats = EmitStats::default();
    for f in 0..30 * MAX_SECS {
        let now = std::mem::take(&mut cmds);
        w.step(&now);
        belief.update(&w);
        if f == 30 * 240 {
            res.food4 = belief.resources_stock.food - food0;
        }
        let mut ctx = Ctx::new(&mut w, P1, &mut cmds, &mut stats);
        if sk.step(&mut ctx, &belief) != Status::Running {
            res.done = true;
            res.secs = f as f32 / 30.0;
            break;
        }
    }
    res.food = w.player(P1).resources.food - food0;
    if res.secs < 240.0 {
        res.food4 = res.food;
    }
    res.ends = sk.ends.clone();
    res
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: u64 = args.iter().position(|a| a == "--episodes").and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(200);
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    let maps: Vec<World> = (1..=16).map(|s| template(s, dat.as_ref())).collect();
    let t0 = std::time::Instant::now();
    let ways = if args.iter().any(|a| a == "--in-place-only") { vec![HuntWay::InPlace] } else { vec![HuntWay::InPlace, HuntWay::Push] };
    for way in ways {
        println!("{way:?}");
        let rs: Vec<Res> = (0..n).into_par_iter().map(|k| run(&maps[k as usize % maps.len()], 3000 + k, way)).collect();
        for h in 1..=4 {
            let part: Vec<&Res> = rs.iter().filter(|r| r.n == h).collect();
            if part.is_empty() {
                continue;
            }
            let m = part.len() as f32;
            let food: f32 = part.iter().map(|r| r.food).sum();
            let vmin: f32 = part.iter().map(|r| r.secs * r.n as f32 / 60.0).sum();
            let count = |e: HuntEnd| part.iter().map(|r| r.ends.iter().filter(|&&x| x == e).count()).sum::<usize>();
            println!(
                "{h} hunter(s): {} eps; done {:.0}%, food in 4 min {:.0}, food {:.0}/ep of {:.0}, {:.1} food per villager-minute, {:.0} s/ep; jobs finished {}, lost {}, left {}, dead {}",
                part.len(),
                part.iter().filter(|r| r.done).count() as f32 / m * 100.0,
                part.iter().map(|r| r.food4).sum::<f32>() / m,
                food / m,
                part.iter().map(|r| r.gazelles as f32 * 150.0).sum::<f32>() / m,
                food / vmin.max(1e-3),
                part.iter().map(|r| r.secs).sum::<f32>() / m,
                count(HuntEnd::Finished),
                count(HuntEnd::Lost),
                count(HuntEnd::Dropped),
                count(HuntEnd::Dead)
            );
        }
        for (name, f) in [("no pit, herd 12–20 tiles", (false, 0.0, 20.0)), ("no pit, herd 20–28 tiles", (false, 20.0, 99.0)), ("pit, herd 12–20 tiles", (true, 0.0, 20.0)), ("pit, herd 20–28 tiles", (true, 20.0, 99.0))] {
            let part: Vec<&Res> = rs.iter().filter(|r| r.pit == f.0 && r.dist >= f.1 && r.dist < f.2).collect();
            let food: f32 = part.iter().map(|r| r.food).sum();
            let vmin: f32 = part.iter().map(|r| r.secs * r.n as f32 / 60.0).sum();
            println!("  {name}: {} eps, {:.1} food per villager-minute", part.len(), food / vmin.max(1e-3));
        }
    }
    let wall = t0.elapsed().as_secs_f32();
    println!("wall {wall:.0} s");
    {
        use aoe_rl::envs::hunt_one::{GIVE_UPS, GIVE_UP_DIST};
        let r = std::sync::atomic::Ordering::Relaxed;
        let d = GIVE_UP_DIST.lock().unwrap();
        let n = d.len().max(1) as f32;
        let sh = aoe_rl::envs::hunt_group::shot_stats();
        println!(
            "live gazelles shot: home {}, push gave up {}, cornered {}, no walk home {}, other {}; pushes given up: stalled {}, too long {}; walk home at start {:.1}, at give-up {:.1}",
            sh[0], sh[1], sh[2], sh[3], sh[4], GIVE_UPS[0].load(r), GIVE_UPS[1].load(r),
            d.iter().map(|x| x.0).sum::<f32>() / n,
            d.iter().map(|x| x.1).sum::<f32>() / n
        );
    }
}
