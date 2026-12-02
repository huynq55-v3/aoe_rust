//! Records the elephant lures of scripted `LênĐời2` games (the `bench_age` setting) as JSON
//! clips for a replay page: from 5 s before each lure until 20 s after the elephant dies
//! (at most 150 s), 3 frames a second.
//!
//!   AGE_MAP=hill PLAN_FAST=spot cargo run --release -p aoe-rl --bin replay_lure -- \
//!       [--maps 2,4,6,8,10] [--vils 24] [--out target/replay_lure.json]

use aoe_core::{CivChoice, CivId, MapSize, MapType, UnitKind, World};
use aoe_env::scenario::two_side_config;
use aoe_rl::skills::age::AgeUp;
use aoe_rl::skills::{Belief, Ctx, EmitStats, P1, Skill, Status};
use rayon::prelude::*;

fn start(seed: u64, dat: Option<&aoe_assets::DatFile>) -> World {
    let size = if seed % 2 == 0 { MapSize::Tiny } else { MapSize::Small };
    let mut cfg = two_side_config(size, 1, 1, seed);
    cfg.map_type = match std::env::var("AGE_MAP").as_deref() {
        Ok("highland") => MapType::Highland,
        Ok("mix") => [MapType::HillCountry, MapType::Highland][(seed / 2 % 2) as usize],
        _ => MapType::HillCountry,
    };
    for s in &mut cfg.players {
        s.civ = CivChoice::Fixed(CivId::Greek);
    }
    World::new(cfg, dat)
}

fn bkind(k: UnitKind) -> Option<&'static str> {
    Some(match k {
        UnitKind::TownCenter => "tc",
        UnitKind::House => "house",
        UnitKind::Granary => "granary",
        UnitKind::StoragePit => "pit",
        UnitKind::Barracks => "barracks",
        UnitKind::BerryBush => "bush",
        UnitKind::Gazelle => "gazelle",
        UnitKind::Lion => "lion",
        UnitKind::Elephant => "elephant",
        _ => return None,
    })
}

/// A lure: start second, the elephant, its death second and drop gap, the outcome.
struct Lure {
    t0: f32,
    el: aoe_core::EntityId,
    lurer: aoe_core::EntityId,
    dead_at: Option<f32>,
    gap: Option<f32>,
    lurer_died: bool,
    end: Option<f32>,
}

fn drop_gap(w: &World, p: glam::Vec2) -> f32 {
    w.entities
        .iter()
        // A Storage Pit still being built counts: the lure may target it (built before the meat).
        .filter(|e| {
            e.owner == P1
                && !e.is_dying()
                && (e.kind == UnitKind::StoragePit || e.kind == UnitKind::TownCenter && e.is_completed())
        })
        .map(|e| {
            let (fw, fh) = e.kind.footprint();
            let half = glam::Vec2::new(fw as f32, fh as f32) * 0.5;
            ((p - e.pos).abs() - half).max(glam::Vec2::ZERO).length()
        })
        .fold(f32::MAX, f32::min)
}

fn record(seed: u64, vils: usize, dat: Option<&aoe_assets::DatFile>) -> String {
    let mut w = start(seed, dat);
    let mut belief = Belief::new(&w, P1);
    let mut stats = EmitStats::default();
    let mut sk = AgeUp::new(&belief, vils);
    sk.seed(seed * 7919);
    let (mw, mh) = (w.map.width, w.map.height);
    let mut grid = String::new();
    for y in 0..mh as i32 {
        for x in 0..mw as i32 {
            let water = w.map.terrain[y as usize * mw + x as usize].is_water();
            let tree = w.entities.iter().any(|e| e.kind == UnitKind::Tree && e.pos.x as i32 == x && e.pos.y as i32 == y);
            grid.push(if water { '~' } else if tree { 'T' } else if w.map.is_walkable(x, y) { '.' } else { '#' });
        }
    }
    let mut frames: Vec<(f32, String)> = Vec::new();
    let mut lures: Vec<Lure> = Vec::new();
    let mut logged = 0;
    let mut cmds = Vec::new();
    let mut tool = None;
    let mut seen: Vec<aoe_core::EntityId> = Vec::new();
    let mut deaths: Vec<(f32, String)> = Vec::new();
    for f in 0..30 * 30 * 60u32 {
        let now = std::mem::take(&mut cmds);
        w.step(&now);
        belief.update(&w);
        let mut ctx = Ctx::new(&mut w, P1, &mut cmds, &mut stats);
        let st = sk.step(&mut ctx, &belief);
        let t = f as f32 / 30.0;
        if let Some(h) = sk.elephant_hunt()
            && lures.last().is_none_or(|l| l.el != h.el || l.end.is_some())
            && sk.log[logged..].iter().any(|l| l.contains("elephant lure"))
        {
            lures.push(Lure { t0: t, el: h.el, lurer: h.lurer, dead_at: None, gap: None, lurer_died: false, end: None });
        }
        for l in lures.iter_mut() {
            if l.dead_at.is_none()
                && let Some(e) = w.entity(l.el)
                && (e.is_carcass || e.hp <= 0.0 || e.is_dying())
            {
                l.dead_at = Some(t);
                l.gap = Some(drop_gap(&w, e.pos));
            }
            if l.end.is_none() && sk.elephant_hunt().is_none_or(|h| h.el != l.el) {
                l.end = Some(t);
            }
        }
        if f % 10 == 0 || st != Status::Running {
            let hunt = sk.elephant_hunt();
            let mut alive = Vec::new();
            let units: Vec<String> = w
                .entities
                .iter()
                .filter(|e| e.owner == P1 && e.kind == UnitKind::Villager && !e.is_dying() && e.hp > 0.0)
                .map(|e| {
                    alive.push(e.id);
                    let role = if hunt.is_some_and(|h| h.lurer == e.id) { "lurer" } else { sk.job_of(e.id) };
                    format!("[{:.2},{:.2},\"{role}\",{:.2},{}]", e.pos.x, e.pos.y, e.hp / e.max_hp.max(1.0), e.id.0)
                })
                .collect();
            for id in &seen {
                if !alive.contains(id) {
                    let why = lures.iter().find(|l| l.lurer == *id).map_or("villager", |_| "lurer");
                    deaths.push((t, format!("{why} {} died", id.0)));
                    for l in lures.iter_mut().filter(|l| l.lurer == *id) {
                        l.lurer_died = true;
                    }
                }
            }
            seen = alive;
            let things: Vec<String> = w
                .entities
                .iter()
                .filter(|e| !e.is_dying() && (e.owner == P1 || e.owner.is_gaia()))
                .filter(|e| !(e.kind == UnitKind::BerryBush && e.resource_left <= 0.0))
                .filter(|e| !(e.is_carcass && e.resource_left <= 0.0))
                .filter_map(|e| {
                    let k = bkind(e.kind)?;
                    let k = if e.is_carcass { if e.kind == UnitKind::Elephant { "elcarcass" } else { "carcass" } } else { k };
                    let hp = if e.kind == UnitKind::Elephant { e.hp / e.max_hp.max(1.0) } else { 1.0 };
                    Some(format!("[\"{k}\",{:.2},{:.2},{},{:.2},{}]", e.pos.x, e.pos.y, u8::from(e.is_completed() || !e.kind.is_building()), hp, e.id.0))
                })
                .collect();
            let r = w.player(P1).resources;
            let mut logs: Vec<String> = sk.log[logged..].iter().filter(|l| !l.contains('[')).map(|l| format!("{l:?}")).collect();
            logs.extend(deaths.drain(..).map(|(_, d)| format!("{d:?}")));
            logged = sk.log.len();
            let phase = hunt.map_or("".to_string(), |h| h.phase_name().to_string());
            frames.push((
                t,
                format!(
                    "{{\"t\":{t:.2},\"food\":{:.0},\"wood\":{:.0},\"ph\":\"{phase}\",\"u\":[{}],\"o\":[{}],\"log\":[{}]}}",
                    r.food,
                    r.wood,
                    units.join(","),
                    things.join(","),
                    logs.join(",")
                ),
            ));
        } else {
            logged = logged.min(sk.log.len());
        }
        if tool.is_none() && w.player(P1).age == aoe_core::Age::Tool {
            tool = Some(t);
        }
        if st != Status::Running {
            break;
        }
    }
    let total = frames.last().map_or(0.0, |f| f.0);
    let clips: Vec<String> = lures
        .iter()
        .map(|l| {
            let a = (l.t0 - 5.0).max(0.0);
            let b = l.dead_at.map_or(l.end.unwrap_or(total) + 5.0, |d| d + 20.0).min(l.t0 + 150.0);
            let fr: Vec<&str> = frames.iter().filter(|(t, _)| *t >= a && *t <= b).map(|(_, s)| s.as_str()).collect();
            println!(
                "map {seed}: lure at {:.0}s, elephant {} , lurer {}",
                l.t0,
                l.dead_at.map_or("not killed".to_string(), |d| format!("dead at {d:.0}s, {:.1} tiles from the drop site", l.gap.unwrap_or(0.0))),
                if l.lurer_died { "died" } else { "alive" }
            );
            format!(
                "{{\"t0\":{:.1},\"el\":{},\"dead\":{},\"gap\":{},\"lurer\":{},\"lurer_died\":{},\"frames\":[{}]}}",
                l.t0,
                l.el.0,
                l.dead_at.map_or("null".into(), |d| format!("{d:.1}")),
                l.gap.map_or("null".into(), |g| format!("{g:.1}")),
                l.lurer.0,
                l.lurer_died,
                fr.join(",")
            )
        })
        .collect();
    format!(
        "{{\"map\":{seed},\"vils\":{vils},\"tool\":{},\"w\":{mw},\"h\":{mh},\"grid\":\"{grid}\",\"clips\":[{}]}}",
        tool.map_or("null".into(), |t| format!("{t:.0}")),
        clips.join(",")
    )
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1)).cloned();
    let maps: Vec<u64> = get("--maps").unwrap_or("2,4,6,8,10".into()).split(',').filter_map(|s| s.parse().ok()).collect();
    let vils: usize = get("--vils").and_then(|s| s.parse().ok()).unwrap_or(24);
    let out = get("--out").unwrap_or("target/replay_lure.json".into());
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    let games: Vec<String> = maps.par_iter().map(|&s| record(s, vils, dat.as_ref())).collect();
    std::fs::write(&out, format!("[{}]", games.join(","))).unwrap();
    println!("wrote {out} ({} games)", games.len());
}
