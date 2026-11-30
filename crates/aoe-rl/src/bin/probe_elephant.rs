//! Luring an elephant home, measured on the engine (with the DAT): one villager throws a
//! spear at an elephant `D` tiles from P1's TC, then walks back to 4 villagers waiting
//! by the TC; when the elephant comes within reach of them, all 5 hunt it.
//! Each distance runs in 24 directions on each of 16 Tiny maps (Greek, P1 human), where
//! the ground at both ends is open.
//!
//!   cargo run --release -p aoe-rl --bin probe_elephant

use aoe_core::{CivChoice, CivId, Command, EntityId, MapSize, PlayerId, UnitKind, World};
use aoe_env::scenario::two_side_config;
use glam::Vec2;

const P1: PlayerId = PlayerId(1);

fn world(seed: u64, dat: Option<&aoe_assets::DatFile>) -> World {
    let mut cfg = two_side_config(MapSize::Tiny, 1, 1, seed);
    for s in &mut cfg.players {
        s.civ = CivChoice::Fixed(CivId::Greek);
        s.is_human = true;
    }
    let mut w = World::new(cfg, dat);
    w.retain_entities(|e| !(e.owner.is_gaia() && matches!(e.kind, UnitKind::Lion | UnitKind::Elephant | UnitKind::Gazelle)));
    w.retain_entities(|e| !(e.owner == P1 && e.kind == UnitKind::Villager));
    w
}

fn open(w: &World, p: Vec2) -> Option<Vec2> {
    let (x, y) = (p.x as i32, p.y as i32);
    let ok = (-1..=1).all(|dy| (-1..=1).all(|dx| w.map.is_walkable(x + dx, y + dy)));
    ok.then(|| Vec2::new(x as f32 + 0.5, y as f32 + 0.5))
}

#[derive(Debug, Default, Clone, Copy)]
struct Run {
    lured: bool,
    killed: bool,
    dead: u32,
    secs: f32,
    /// Carcass distance from the TC centre.
    carcass_tc: f32,
    lurer_hp: f32,
}

fn lure(base: &World, tc: Vec2, spot: Vec2, wait: Vec2, trace: bool) -> Run {
    let mut w = base.clone();
    let el = w.spawn_entity(PlayerId::GAIA, UnitKind::Elephant, spot, 0, 1.0, (spot.x as i32, spot.y as i32));
    let toward = (tc - spot).normalize();
    let start = spot + toward * 6.0;
    let lurer = w.spawn_entity(P1, UnitKind::Villager, start, 0, 1.0, (start.x as i32, start.y as i32));
    let side = Vec2::new(-toward.y, toward.x);
    let waiters: Vec<EntityId> = (0..4)
        .map(|k| {
            let p = wait + side * (k as f32 - 1.5) * 0.8;
            w.spawn_entity(P1, UnitKind::Villager, p, 0, 1.0, (p.x as i32, p.y as i32))
        })
        .collect();
    let all: Vec<EntityId> = std::iter::once(lurer).chain(waiters.iter().copied()).collect();
    let hp0 = w.entity(el).unwrap().hp;
    let mut run = Run { secs: 120.0, ..Default::default() };
    let mut phase = 0; // 0 throw, 1 walk home, 2 all hunt
    let mut calm = 0; // frames the elephant has not been after anyone while lured
    let mut next: Vec<(PlayerId, Command)> = vec![(P1, Command::Gather { units: vec![lurer], target: el })];
    for f in 0..30 * 120 {
        let now = std::mem::take(&mut next);
        w.step(&now);
        let e = w.entity(el).filter(|e| !e.is_dying() && !e.is_carcass && e.hp > 0.0);
        let Some(e) = e else {
            run.killed = true;
            run.secs = f as f32 / 30.0;
            run.carcass_tc = w.entity(el).map_or(-1.0, |c| c.pos.distance(tc));
            break;
        };
        match phase {
            0 if e.hp < hp0 => {
                phase = 1;
                run.lured = true;
                next.push((P1, Command::Move { units: vec![lurer], target: wait - toward * 1.0 }));
            }
            1 if e.pos.distance(wait) < 5.0 => {
                phase = 2;
                next.push((P1, Command::Gather { units: all.clone(), target: el }));
            }
            1 => {
                // Gave up the chase (for a second running).
                calm = if e.wildlife_aggro.is_none() { calm + 1 } else { 0 };
                if calm >= 30 {
                    run.secs = f as f32 / 30.0;
                    break;
                }
            }
            _ => {}
        }
        if trace && f % 30 == 0 {
            let l = w.entity(lurer);
            eprintln!("  {}s phase {phase} el {:.1?} hp {} aggro {:?} | lurer {:.1?} hp {:?} gap {:.1}", f / 30, e.pos, e.hp, e.wildlife_aggro, l.map(|l| l.pos), l.map(|l| l.hp), l.map_or(-1.0, |l| l.pos.distance(e.pos)));
        }
        if all.iter().all(|&v| w.entity(v).is_none_or(|v| v.is_dying())) {
            run.secs = f as f32 / 30.0;
            break;
        }
    }
    run.dead = all.iter().filter(|&&v| w.entity(v).is_none_or(|v| v.is_dying() || v.hp <= 0.0)).count() as u32;
    run.lurer_hp = w.entity(lurer).filter(|v| !v.is_dying()).map_or(0.0, |v| v.hp);
    run
}

fn main() {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    let worlds: Vec<World> = (1..=16).map(|s| world(s, dat.as_ref())).collect();
    let trace = std::env::var("EL_TRACE").ok().and_then(|v| v.parse::<f32>().ok());
    for d in [10.0f32, 15.0, 20.0, 25.0, 30.0] {
        let mut rs = Vec::new();
        for w in &worlds {
            let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().pos;
            for k in 0..24 {
                let a = Vec2::from_angle(k as f32 * std::f32::consts::TAU / 24.0);
                let (Some(spot), Some(wait)) = (open(w, tc + a * d), open(w, tc + a * 3.5)) else { continue };
                let r = lure(w, tc, spot, wait, trace == Some(d));
                if trace == Some(d) {
                    eprintln!("{r:?}");
                }
                rs.push(r);
            }
        }
        let n = rs.len().max(1) as f32;
        let killed: Vec<&Run> = rs.iter().filter(|r| r.killed).collect();
        println!(
            "elephant {d:>4} tiles from the TC: {} runs; hit {:.0}%, killed {:.0}%, villagers dead {:.2} per run, {:.1} s to the kill, carcass {:.1} tiles from the TC centre, lurer hp left {:.1}",
            rs.len(),
            rs.iter().filter(|r| r.lured).count() as f32 / n * 100.0,
            killed.len() as f32 / n * 100.0,
            rs.iter().map(|r| r.dead).sum::<u32>() as f32 / n,
            killed.iter().map(|r| r.secs).sum::<f32>() / killed.len().max(1) as f32,
            killed.iter().map(|r| r.carcass_tc).sum::<f32>() / killed.len().max(1) as f32,
            rs.iter().map(|r| r.lurer_hp).sum::<f32>() / n
        );
    }
}
