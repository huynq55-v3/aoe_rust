//! What happens when a lion goes for villagers, measured on the engine (with the DAT):
//! the stats, then fights set up on open ground of real maps (Tiny, Greek, P1 human).
//! Each case runs at 8 spots on each of 8 maps.
//!
//!   cargo run --release -p aoe-rl --bin probe_lion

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
    // No other wildlife: only the lion of the case.
    w.retain_entities(|e| !(e.owner.is_gaia() && matches!(e.kind, UnitKind::Lion | UnitKind::Elephant | UnitKind::Gazelle)));
    w
}

/// An open spot `d` tiles from P1's TC at angle `a` with the 5×5 tiles round it walkable.
fn open_spot(w: &World, a: f32, d: f32) -> Option<Vec2> {
    let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter)?.pos;
    let p = tc + Vec2::from_angle(a) * d;
    let (x, y) = (p.x as i32, p.y as i32);
    let ok = (-3..=3).all(|dy| (-3..=3).all(|dx| w.map.is_walkable(x + dx, y + dy)));
    ok.then(|| Vec2::new(x as f32 + 0.5, y as f32 + 0.5))
}

#[derive(Default)]
struct Tally {
    runs: u32,
    lion_dead: u32,
    vil_dead: u32,
    secs: f32,
    hp_left: f32,
}

/// `n` villagers 2.5 tiles from a lion at `spot` (inside its 3-tile sight, on the TC side),
/// then `order` given at frame 0; runs 60 s.
fn fight(base: &World, spot: Vec2, n: usize, order: &str) -> (bool, u32, f32, f32) {
    let mut w = base.clone();
    let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().pos;
    let lion = w.spawn_entity(PlayerId::GAIA, UnitKind::Lion, spot, 0, 1.0, (spot.x as i32, spot.y as i32));
    let toward = (tc - spot).normalize();
    let side = Vec2::new(-toward.y, toward.x);
    let vils: Vec<EntityId> = (0..n)
        .map(|k| {
            let p = spot + toward * 2.5 + side * (k as f32 - (n as f32 - 1.0) / 2.0) * 0.8;
            w.spawn_entity(P1, UnitKind::Villager, p, 0, 1.0, (p.x as i32, p.y as i32))
        })
        .collect();
    let cmd: Vec<(PlayerId, Command)> = match order {
        "stand" => vec![],
        "attack" => vec![(P1, Command::Gather { units: vils.clone(), target: lion })],
        "walk past" => vec![(P1, Command::Move { units: vils.clone(), target: spot - toward * 6.0 + side * 1.5 })],
        "run home" => vec![(P1, Command::Move { units: vils.clone(), target: tc })],
        _ => unreachable!(),
    };
    let mut t_end = 60.0;
    let trace = std::env::var("LION_TRACE").is_ok_and(|v| v == order);
    for f in 0..30 * 60 {
        w.step(if f == 0 { &cmd } else { &[] });
        if trace && f % 15 == 0 {
            let l = w.entity(lion);
            let v = w.entity(vils[0]);
            eprintln!(
                "  {:.1}s lion {:?} hp {:?} {:?} | vil {:?} hp {:?} {:?} gap {:.2}",
                f as f32 / 30.0,
                l.map(|l| l.pos),
                l.map(|l| l.hp),
                l.map(|l| l.state.clone()),
                v.map(|v| v.pos),
                v.map(|v| v.hp),
                v.map(|v| v.state.clone()),
                l.zip(v).map_or(-1.0, |(l, v)| l.pos.distance(v.pos))
            );
        }
        let lion_dead = w.entity(lion).is_none_or(|l| l.is_dying() || l.is_carcass || l.hp <= 0.0);
        let all_dead = vils.iter().all(|&v| w.entity(v).is_none_or(|e| e.is_dying() || e.hp <= 0.0));
        if lion_dead || all_dead {
            t_end = f as f32 / 30.0;
            break;
        }
    }
    let lion_dead = w.entity(lion).is_none_or(|l| l.is_dying() || l.is_carcass || l.hp <= 0.0);
    let dead = vils.iter().filter(|&&v| w.entity(v).is_none_or(|e| e.is_dying() || e.hp <= 0.0)).count() as u32;
    let hp: f32 = vils.iter().filter_map(|&v| w.entity(v)).filter(|e| !e.is_dying()).map(|e| e.hp).sum();
    (lion_dead, dead, t_end, hp)
}

fn main() {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    let w0 = world(1, dat.as_ref());
    for k in [UnitKind::Lion, UnitKind::Villager, UnitKind::Elephant, UnitKind::Gazelle] {
        let s = w0.stats_for(if k == UnitKind::Villager { P1 } else { PlayerId::GAIA }).get(k);
        println!(
            "{k:?}: hp {} attack {} armor {} reload {} s range {} speed {} los {} food {}",
            s.max_hp, s.attack, s.armor, s.reload_time, s.range, s.speed, s.los, s.initial_resource
        );
    }
    let worlds: Vec<World> = (1..=8).map(|s| world(s, dat.as_ref())).collect();
    for (n, order) in [(1, "stand"), (1, "walk past"), (1, "run home"), (1, "attack"), (2, "stand"), (2, "attack"), (3, "attack")] {
        let mut t = Tally::default();
        for w in &worlds {
            for k in 0..8 {
                let Some(spot) = open_spot(w, k as f32 * std::f32::consts::TAU / 8.0, 12.0) else { continue };
                let (ld, vd, secs, hp) = fight(w, spot, n, order);
                if std::env::var("LION_TRACE").is_ok_and(|v| v == order) {
                    eprintln!("{n} {order}: lion dead {ld}, villagers dead {vd}, {secs:.1} s");
                }
                t.runs += 1;
                t.lion_dead += ld as u32;
                t.vil_dead += vd;
                t.secs += secs;
                t.hp_left += hp;
            }
        }
        let r = t.runs.max(1) as f32;
        println!(
            "{n} villager(s), {order:<9}: {} runs; lion killed {:.0}%, villagers dead {:.2} per run, {:.1} s, villager hp left {:.1} per run",
            t.runs,
            t.lion_dead as f32 / r * 100.0,
            t.vil_dead as f32 / r,
            t.secs / r,
            t.hp_left / r
        );
    }
}
