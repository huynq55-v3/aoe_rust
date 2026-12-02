//! The Tool Age on the engine (with the DAT): which techs it needs, then on 16 maps two
//! villagers build a Granary and a Storage Pit (`skills::build`, real Build commands),
//! food is set to 500 and the age is advanced; reports `can_advance_age` before and after
//! the buildings and the seconds to the Tool Age. Also whether spawned (not built)
//! buildings count.
//!
//!   cargo run --release -p aoe-rl --bin probe_age

use aoe_core::{Age, Command, UnitKind, World};
use aoe_env::scenario::open_tile_near;
use aoe_rl::envs::hunt::template;
use aoe_rl::skills::build::Build;
use aoe_rl::skills::{Belief, Ctx, EmitStats, P1, Skill, Status};
use glam::Vec2;

fn main() {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = aoe_assets::DatFile::load_file(&path).unwrap();
    for id in [74usize, 101, 102] {
        let t = &dat.techs[id];
        println!("tech {id} {:?}: requires {:?} (any {}), costs {:?}, research {} s", t.name, t.required_techs, t.required_count, t.costs, t.research_time);
        for &r in t.required_techs.iter().filter(|&&r| r >= 0) {
            let q = &dat.techs[r as usize];
            println!("  needs tech {r} {:?}: requires {:?} (any {}), costs {:?}", q.name, q.required_techs, q.required_count, q.costs);
        }
    }
    let w0 = template(1, Some(&dat));
    for id in [26usize, 55, 67] {
        let t = &dat.techs[id];
        println!("tech {id} {:?}: requires {:?} (any {})", t.name, t.required_techs, t.required_count);
    }
    for k in [UnitKind::Granary, UnitKind::StoragePit, UnitKind::Barracks, UnitKind::House, UnitKind::Villager, UnitKind::Market, UnitKind::ArcheryRange, UnitKind::Stable] {
        println!("{k:?}: cost {:?}", w0.stats_for(P1).cost(k));
    }
    let mut secs = Vec::new();
    for seed in 1..=16 {
        let mut w: World = template(seed, Some(&dat));
        let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap();
        let (tcid, tcp) = (tc.id, tc.pos);
        let vils: Vec<_> = w.entities.iter().filter(|e| e.owner == P1 && e.kind == UnitKind::Villager).map(|e| e.id).take(2).collect();
        w.player_mut(P1).resources.wood = 1000.0;
        let mut belief = Belief::new(&w, P1);
        let mut stats = EmitStats::default();
        let before = w.can_advance_age(P1).err();
        let mut built = Vec::new();
        for kind in [UnitKind::Granary, UnitKind::StoragePit] {
            let mut b = Build::new(&vils, kind, tcp, 12);
            let mut cmds = Vec::new();
            let mut st = Status::Running;
            for _ in 0..30 * 300 {
                let now = std::mem::take(&mut cmds);
                w.step(&now);
                belief.update(&w);
                let mut ctx = Ctx::new(&mut w, P1, &mut cmds, &mut stats);
                st = b.step(&mut ctx, &belief);
                if st != Status::Running {
                    break;
                }
            }
            built.push(st);
        }
        w.player_mut(P1).resources.food = 500.0;
        let ready = w.can_advance_age(P1);
        w.step(&[(P1, Command::AdvanceAge { town_center: tcid })]);
        let t0 = w.tick;
        let mut done = None;
        for f in 0..30 * 600 {
            w.step(&[]);
            if w.player(P1).age == Age::Tool {
                done = Some(f as f32 / 30.0);
                break;
            }
        }
        let _ = t0;
        println!("map {seed}: before {before:?}, built {built:?}, then {ready:?}, Tool Age after {done:?} s");
        if let Some(s) = done {
            secs.push(s);
        }
    }
    println!("Tool Age reached on {}/16 maps, {:.1} s after the click", secs.len(), secs.iter().sum::<f32>() / secs.len().max(1) as f32);
    // Spawned buildings.
    let mut w = template(1, Some(&dat));
    for kind in [UnitKind::Granary, UnitKind::StoragePit] {
        let tcp = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().pos;
        let p = open_tile_near(&w, tcp + Vec2::new(6.0, if kind == UnitKind::Granary { 0.0 } else { 5.0 }));
        let tile = (p.x as i32 - 1, p.y as i32 - 1);
        w.map.set_building_footprint(tile, kind.footprint(), kind, true);
        w.spawn_entity(P1, kind, p, 0, 1.0, tile);
    }
    w.step(&[]);
    w.player_mut(P1).resources.food = 500.0;
    println!("spawned Granary + Storage Pit: can_advance_age {:?}", w.can_advance_age(P1));
    // At Tool Age: which Bronze Age buildings can be built (no Barracks on this map).
    let mut w: World = template(1, Some(&dat));
    w.player_mut(P1).resources.wood = 2000.0;
    w.player_mut(P1).resources.food = 500.0;
    let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap();
    let (tcid, tcp) = (tc.id, tc.pos);
    let vils: Vec<_> = w.entities.iter().filter(|e| e.owner == P1 && e.kind == UnitKind::Villager).map(|e| e.id).take(2).collect();
    let mut belief = Belief::new(&w, P1);
    let mut stats = EmitStats::default();
    for kind in [UnitKind::Granary, UnitKind::StoragePit] {
        let mut b = Build::new(&vils, kind, tcp, 12);
        let mut cmds = Vec::new();
        for _ in 0..30 * 300 {
            let now = std::mem::take(&mut cmds);
            w.step(&now);
            belief.update(&w);
            let mut ctx = Ctx::new(&mut w, P1, &mut cmds, &mut stats);
            if b.step(&mut ctx, &belief) != Status::Running {
                break;
            }
        }
    }
    w.step(&[(P1, Command::AdvanceAge { town_center: tcid })]);
    while w.player(P1).age != Age::Tool {
        w.step(&[]);
    }
    println!("Tool Age reached (real research)");
    for kind in [UnitKind::Market, UnitKind::ArcheryRange, UnitKind::Stable, UnitKind::Barracks, UnitKind::ArcheryRange, UnitKind::Stable] {
        let mut b = Build::new(&vils, kind, tcp, 14);
        let mut cmds = Vec::new();
        let mut st = Status::Running;
        for _ in 0..30 * 300 {
            let now = std::mem::take(&mut cmds);
            w.step(&now);
            belief.update(&w);
            let mut ctx = Ctx::new(&mut w, P1, &mut cmds, &mut stats);
            st = b.step(&mut ctx, &belief);
            if st != Status::Running {
                break;
            }
        }
        println!("at Tool Age: build {kind:?} -> {st:?}");
    }
}
