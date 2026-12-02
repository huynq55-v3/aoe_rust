//! Benchmarks `skills::elephant` (SănVoi): the lure way against the direct way, on the
//! same settings. Per episode: a real 1v1 start (`hunt::template`, no wildlife), one
//! elephant 10–30 tiles from P1's TC, a Storage Pit 3–12 tiles from it in half the
//! episodes, 5 villagers 2–6 tiles from the TC. Ends when the skill is done (carcass empty
//! and delivered), or after 6 game minutes.
//!
//!   cargo run --release -p aoe-rl --bin bench_elephant -- [--episodes 400]

use aoe_core::fog::SightArea;
use aoe_core::{PlayerId, UnitKind, World};
use aoe_env::scenario::open_tile_near;
use aoe_rl::envs::hunt::template;
use aoe_rl::envs::hunt_one::free_spot;
use aoe_rl::rng::Rng;
use aoe_rl::skills::elephant::{ElephantHunt, Way};
use aoe_rl::skills::{Belief, Ctx, EmitStats, P1, Skill, Status};
use glam::Vec2;
use rayon::prelude::*;

#[derive(Default, Clone, Copy)]
struct Res {
    ok: bool,
    food: f32,
    secs: f32,
    dead: u32,
    lurer_dead: u32,
    gave_up: bool,
    dist: f32,
    pit: bool,
}

fn setup(base: &World, seed: u64) -> (World, aoe_core::EntityId, Vec<aoe_core::EntityId>, f32, bool) {
    let mut rng = Rng::new(seed);
    let mut w = base.clone();
    w.retain_entities(|e| !(e.owner == P1 && e.kind == UnitKind::Villager));
    let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().pos;
    let (mw, mh) = (w.map.width as f32, w.map.height as f32);
    let inside = |p: Vec2| p.clamp(Vec2::splat(4.0), Vec2::new(mw - 4.0, mh - 4.0));
    let a = rng.range(0.0, std::f32::consts::TAU);
    let at = open_tile_near(&w, inside(tc + Vec2::from_angle(a) * rng.range(10.0, 30.0)));
    let el = w.spawn_entity(PlayerId::GAIA, UnitKind::Elephant, at, 0, 1.0, (at.x as i32, at.y as i32));
    let mut pit = false;
    if rng.below(2) == 0 {
        let b = rng.range(0.0, std::f32::consts::TAU);
        if let Some(tile) = free_spot(&w, UnitKind::StoragePit, at + Vec2::from_angle(b) * rng.range(3.0, 12.0), 5) {
            let (fw, fh) = UnitKind::StoragePit.footprint();
            w.map.set_building_footprint(tile, (fw, fh), UnitKind::StoragePit, true);
            let pos = Vec2::new(tile.0 as f32 + fw as f32 * 0.5, tile.1 as f32 + fh as f32 * 0.5);
            w.spawn_entity(P1, UnitKind::StoragePit, pos, 0, 1.0, tile);
            pit = true;
        }
    }
    let vils = (0..5)
        .map(|_| {
            let b = rng.range(0.0, std::f32::consts::TAU);
            let p = open_tile_near(&w, inside(tc + Vec2::from_angle(b) * rng.range(2.0, 6.0)));
            w.spawn_entity(P1, UnitKind::Villager, p, 0, 1.0, (p.x as i32, p.y as i32))
        })
        .collect();
    (w, el, vils, at.distance(tc), pit)
}

fn run(base: &World, seed: u64, way: Way) -> Res {
    let (mut w, el, vils, dist, pit) = setup(base, seed);
    let el_pos = w.entity(el).unwrap().pos;
    let scout = SightArea::Circle { player: P1.0, x: el_pos.x as i32, y: el_pos.y as i32, r: 5 };
    w.fog.explore(scout);
    let mut belief = Belief::new(&w, P1);
    w.fog.unexplore(scout);
    belief.update(&w);

    let food0 = w.player(P1).resources.food;
    let mut res = Res { dist, pit, secs: 360.0, ..Default::default() };
    let Some(mut sk) = ElephantHunt::new(&w, &belief, el, &vils, way) else { return res };
    let mut cmds = Vec::new();
    let mut stats = EmitStats::default();
    for f in 0..30 * 360 {
        let now = std::mem::take(&mut cmds);
        w.step(&now);
        belief.update(&w);
        let trace = std::env::var("ELE_TRACE").ok().and_then(|s| s.parse::<u64>().ok()) == Some(seed);
        let mut ctx = Ctx::new(&mut w, P1, &mut cmds, &mut stats);
        let st = sk.step(&mut ctx, &belief);
        if trace && f % 15 == 0 {
            let e = w.entity(el);
            let l = w.entity(vils[0]);
            let ws: Vec<String> = vils[1..].iter().map(|&v| w.entity(v).map_or("-".into(), |u| format!("{:.1}", u.pos.distance(sk.wait_at)))).collect();
            eprintln!(
                "t {:.1} {} el {:?} hp {:.1} d_el {:.1} | lurer {:?} hp {:.1} gap {:.1} {:?} | waiters {:?} | cmds {:?}",
                f as f32 / 30.0, sk.phase_name(),
                e.map(|e| e.pos), e.map_or(0.0, |e| e.hp), e.map_or(0.0, |e| e.pos.distance(sk.wait_at)),
                l.map(|l| l.pos), l.map_or(0.0, |l| l.hp), match (e, l) { (Some(e), Some(l)) => e.pos.distance(l.pos), _ => 0.0 },
                l.map(|l| l.state.clone()), ws, cmds,
            );
        }
        match st {
            Status::Running => {}
            s => {
                res.ok = s == Status::Done;
                res.secs = f as f32 / 30.0;
                break;
            }
        }
    }
    res.food = w.player(P1).resources.food - food0;
    res.dead = vils.iter().filter(|&&v| w.entity(v).is_none_or(|e| e.is_dying() || e.hp <= 0.0)).count() as u32;
    res.lurer_dead = w.entity(vils[0]).is_none_or(|e| e.is_dying() || e.hp <= 0.0) as u32;
    res.gave_up = sk.gave_up;
    res
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: u64 = args.iter().position(|a| a == "--episodes").and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(400);
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    let maps: Vec<World> = (1..=16).map(|s| template(s, dat.as_ref())).collect();
    for way in [Way::Direct, Way::Lure] {
        if std::env::var("ELE_DEATHS").is_ok() {
            for k in 0..n {
                let r = run(&maps[k as usize % maps.len()], 1000 + k, way);
                if r.lurer_dead > 0 {
                    println!("{way:?} seed {} pit {} dist {:.1}", 1000 + k, r.pit, r.dist);
                }
            }
        }
        let rs: Vec<Res> = (0..n).into_par_iter().map(|k| run(&maps[k as usize % maps.len()], 1000 + k, way)).collect();
        for (name, keep) in [("all", None), ("TC only", Some(false)), ("with pit", Some(true))] {
            let rs: Vec<&Res> = rs.iter().filter(|r| keep.is_none_or(|p| r.pit == p)).collect();
            let m = rs.len().max(1) as f32;
            let food: f32 = rs.iter().map(|r| r.food).sum();
            let vmin: f32 = rs.iter().map(|r| r.secs * 5.0 / 60.0).sum();
            println!(
                "{way:?} {name:<8}: {} eps; done {:.0}%, food {:.0}/ep, {:.1} food per villager-minute, {:.0} s/ep, villagers dead {:.2}/ep (lurer {:.2}), gave up the chase {}",
                rs.len(),
                rs.iter().filter(|r| r.ok).count() as f32 / m * 100.0,
                food / m,
                food / vmin.max(1e-3),
                rs.iter().map(|r| r.secs).sum::<f32>() / m,
                rs.iter().map(|r| r.dead).sum::<u32>() as f32 / m,
                rs.iter().map(|r| r.lurer_dead).sum::<u32>() as f32 / m,
                rs.iter().filter(|r| r.gave_up).count()
            );
        }
        // By distance.
        for (lo, hi) in [(10.0, 17.0), (17.0, 24.0), (24.0, 31.0)] {
            let rs: Vec<&Res> = rs.iter().filter(|r| r.dist >= lo && r.dist < hi).collect();
            let food: f32 = rs.iter().map(|r| r.food).sum();
            let vmin: f32 = rs.iter().map(|r| r.secs * 5.0 / 60.0).sum();
            println!("    {lo:.0}–{hi:.0} tiles: {} eps, {:.1} food per villager-minute", rs.len(), food / vmin.max(1e-3));
        }
    }
}
