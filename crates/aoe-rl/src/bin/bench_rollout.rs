//! How fast can the env try a move by simulating it: the cost of cloning a hunt_group
//! world mid-hunt and of stepping the clone a few seconds, single-threaded.
//!
//!   cargo run --release -p aoe-rl --bin bench_rollout

use aoe_core::{Command, PlayerId, UnitKind};
use aoe_rl::envs::hunt_group::{ACT, HuntGroup, OBS, SLOTS, push_group};
use aoe_rl::vecenv::VecEnv;
use glam::Vec2;
use std::time::Instant;

fn main() {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    let mut env = HuntGroup::new(1, 7001, 1, dat.as_ref());
    let (mut obs, mut mask) = (vec![0.0; SLOTS * OBS], vec![false; SLOTS * ACT]);
    let (mut rew, mut done) = (vec![0.0; SLOTS], vec![false; SLOTS]);
    env.reset(&mut obs, &mut mask);
    // Play 20 decisions (20 s) so the hunt is under way.
    for _ in 0..20 {
        let act: Vec<usize> = (0..SLOTS).map(|s| push_group(&obs[s * OBS..(s + 1) * OBS], &mask[s * ACT..(s + 1) * ACT])).collect();
        env.step(&act, &mut obs, &mut mask, &mut rew, &mut done);
    }
    let w = env.world(0);
    let vil = w.entities.iter().find(|e| e.owner == PlayerId(1) && e.kind == UnitKind::Villager).unwrap();
    let (vid, vpos) = (vil.id, vil.pos);
    println!(
        "world: {}x{} tiles, {} entities ({} gazelles), dat {}",
        w.map.width,
        w.map.height,
        w.entities.len(),
        w.entities.iter().filter(|e| e.kind == UnitKind::Gazelle).count(),
        dat.is_some()
    );

    if std::env::args().any(|a| a == "--hit") {
        hit_probe(w);
        return;
    }
    if std::env::args().any(|a| a == "--flee") {
        flee_probe(w);
        return;
    }
    let n = 2000;
    let t = Instant::now();
    let mut keep = 0usize;
    for _ in 0..n {
        let c = w.clone();
        keep += c.entities.len();
    }
    let clone_us = t.elapsed().as_secs_f64() * 1e6 / n as f64;
    println!("clone: {clone_us:.1} µs ({keep})");

    for secs in [1u32, 2, 3, 5] {
        let n = 200;
        let t = Instant::now();
        for k in 0..n {
            let mut c = w.clone();
            let a = k as f32 * 0.7;
            let cmd = vec![(PlayerId(1), Command::Move { units: vec![vid], target: vpos + Vec2::from_angle(a) * 3.0 })];
            for f in 0..secs * 30 {
                c.step(if f == 0 { &cmd } else { &[] });
            }
        }
        let us = t.elapsed().as_secs_f64() * 1e6 / n as f64;
        println!("clone + move + {secs} s ({} frames): {:.0} µs per try", secs * 30, us);
    }
}

/// When does a gazelle bolt: a villager walks straight at it from 6 tiles away from 8
/// sides; prints, per side, the villager–gazelle distance and the frame when it first
/// moves, how far it runs within 3 s, and its speed and sight from the stats.
pub fn flee_probe(w: &aoe_core::World) {
    let vil = w.entities.iter().find(|e| e.owner == PlayerId(1) && e.kind == UnitKind::Villager).unwrap().id;
    let g = w.entities.iter().filter(|e| e.kind == UnitKind::Gazelle && !e.is_carcass).max_by(|a, b| {
        let d = |e: &aoe_core::Entity| w.entities.iter().filter(|o| o.owner == PlayerId(1) && o.kind == UnitKind::Villager).map(|o| o.pos.distance(e.pos)).fold(f32::MAX, f32::min);
        d(a).total_cmp(&d(b))
    }).unwrap();
    let st = w.stats.get(UnitKind::Gazelle);
    println!("gazelle {:?} at {:?}: speed {} los {}", g.id, g.pos, st.speed, st.los);
    for k in 0..8 {
        let dir = Vec2::from_angle(k as f32 * std::f32::consts::TAU / 8.0);
        let mut c = w.clone();
        // Put the villager 6 tiles out by walking it there first (gazelle out of reach).
        let start = g.pos + dir * 6.0;
        let cmd = [(PlayerId(1), Command::Move { units: vec![vil], target: start })];
        for f in 0..30 * 40 {
            c.step(if f == 0 { &cmd } else { &[] });
            if !matches!(c.entity(vil).unwrap().state, aoe_core::EntityState::Move(_)) {
                break;
            }
        }
        let gp = c.entity(g.id).unwrap().pos;
        if c.entity(vil).unwrap().pos.distance(gp) < 4.0 || gp.distance(g.pos) > 0.1 {
            println!("side {k}: could not set up (villager {:?}, gazelle moved {:.1})", c.entity(vil).unwrap().pos, gp.distance(g.pos));
            continue;
        }
        let cmd = [(PlayerId(1), Command::Move { units: vec![vil], target: gp })];
        let mut first = None;
        let mut nearest = f32::MAX;
        for f in 0..30 * 12 {
            c.step(if f == 0 { &cmd } else { &[] });
            nearest = nearest.min(c.entity(vil).unwrap().pos.distance(gp));
            let gn = c.entity(g.id).unwrap().pos;
            if first.is_none() && gn.distance(gp) > 0.02 {
                first = Some((f, c.entity(vil).unwrap().pos.distance(gp)));
            }
            if let Some((f0, _)) = first
                && f == f0 + 90
            {
                break;
            }
        }
        match first {
            Some((f, d)) => println!("side {k}: bolts at frame {f} with the villager {d:.2} tiles away; ran {:.2} tiles in 3 s", c.entity(g.id).unwrap().pos.distance(gp)),
            None => println!("side {k}: never bolted; villager got within {nearest:.2} tiles, ends at {:?} ({:?})", c.entity(vil).unwrap().pos, c.entity(vil).unwrap().state),
        }
    }
}

/// One spear: from 8 sides a villager 6 tiles out is ordered to hunt the gazelle and stopped
/// the frame its hp first drops; prints when it hit, the hp left, whether a second hit
/// followed anyway, how far the gazelle ran (3 s and 6 s after the hit, and in which
/// direction against the hunter's), and whether it regains hp within 30 s.
pub fn hit_probe(w: &aoe_core::World) {
    let vil = w.entities.iter().find(|e| e.owner == PlayerId(1) && e.kind == UnitKind::Villager).unwrap().id;
    let g = w.entities.iter().filter(|e| e.kind == UnitKind::Gazelle && !e.is_carcass).max_by(|a, b| {
        let d = |e: &aoe_core::Entity| w.entities.iter().filter(|o| o.owner == PlayerId(1) && o.kind == UnitKind::Villager).map(|o| o.pos.distance(e.pos)).fold(f32::MAX, f32::min);
        d(a).total_cmp(&d(b))
    }).unwrap();
    println!("gazelle {:?} hp {} / {}", g.id, g.hp, g.max_hp);
    for k in 0..8 {
        let dir = Vec2::from_angle(k as f32 * std::f32::consts::TAU / 8.0);
        let mut c = w.clone();
        let start = g.pos + dir * 6.0;
        let cmd = [(PlayerId(1), Command::Move { units: vec![vil], target: start })];
        for f in 0..30 * 40 {
            c.step(if f == 0 { &cmd } else { &[] });
            if !matches!(c.entity(vil).unwrap().state, aoe_core::EntityState::Move(_)) {
                break;
            }
        }
        let gp = c.entity(g.id).unwrap().pos;
        if c.entity(vil).unwrap().pos.distance(gp) < 4.0 || gp.distance(g.pos) > 0.1 {
            println!("side {k}: could not set up");
            continue;
        }
        let cmd = [(PlayerId(1), Command::Gather { units: vec![vil], target: g.id })];
        let stop = [(PlayerId(1), Command::Stop { units: vec![vil] })];
        let (mut hit, mut at_hit, mut vp) = (None, gp, Vec2::ZERO);
        let mut hits = 0;
        let mut hp_prev = c.entity(g.id).unwrap().hp;
        let mut ran = (0.0, 0.0);
        let mut min_hp = hp_prev;
        let mut end_hp = 0.0;
        for f in 0..30 * 40 {
            let mut cm: &[(PlayerId, Command)] = if f == 0 { &cmd } else { &[] };
            let e = c.entity(g.id).unwrap();
            if hit.is_some_and(|h| h == f) {
                cm = &stop;
            }
            let _ = e;
            c.step(cm);
            let e = c.entity(g.id).unwrap();
            if e.hp < hp_prev {
                hits += 1;
                if hit.is_none() {
                    hit = Some(f + 1);
                    at_hit = e.pos;
                    vp = c.entity(vil).unwrap().pos;
                }
            }
            hp_prev = e.hp;
            min_hp = min_hp.min(e.hp);
            if let Some(h) = hit {
                if f == h + 90 {
                    ran.0 = e.pos.distance(at_hit);
                }
                if f == h + 180 {
                    ran.1 = e.pos.distance(at_hit);
                    let away = (at_hit - vp).normalize();
                    let went = (e.pos - at_hit).normalize_or_zero();
                    print!("side {k}: hit at frame {h}, from {:.1} tiles; hp {min_hp}; hits {hits}; ran {:.1} tiles in 3 s, {:.1} in 6 s, {:.0}° off straight away", at_hit.distance(vp), ran.0, ran.1, away.angle_between(went).to_degrees().abs());
                }
            }
            end_hp = e.hp;
        }
        println!("; hp after 40 s {end_hp}");
    }
}
