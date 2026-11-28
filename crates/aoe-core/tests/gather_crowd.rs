//! Gatherers sharing one resource must not queue behind each other.

use aoe_core::{Command, EntityState, PlayerId, UnitKind, VillagerAction, World};
use glam::Vec2;

/// Open 7x7 area near player 1's town center.
fn open_spot(w: &World) -> Vec2 {
    let c = w.p1_spawn + Vec2::new(5.0, 5.0);
    for r in 0..20i32 {
        for dy in -r..=r {
            for dx in -r..=r {
                let (x, y) = (c.x as i32 + dx, c.y as i32 + dy);
                if (-3..=3).all(|a| (-3..=3).all(|b| w.map.is_walkable(x + a, y + b))) {
                    return Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                }
            }
        }
    }
    panic!("no open spot");
}

/// Spawns `n` villagers in a clump on one side of a fresh resource, orders them all to
/// gather it, and returns the step at which each first started working.
fn first_work_steps(kind: UnitKind, n: usize, steps: usize) -> Vec<Option<usize>> {
    let mut w = World::new_skirmish(96, 96, 4, None);
    let c = open_spot(&w);
    let res = w.spawn_entity(PlayerId::GAIA, kind, c, 9, 1.0, (c.x as i32, c.y as i32));
    w.map.set_blocked(c.x as i32, c.y as i32, true);
    let vils: Vec<_> = (0..n)
        .map(|i| {
            let p = c + Vec2::new(-4.0 + (i % 3) as f32 * 0.5, (i / 3) as f32 * 0.5 - 0.25);
            w.spawn_entity(PlayerId::PLAYER1, UnitKind::Villager, p, 0, 1.0, (p.x as i32, p.y as i32))
        })
        .collect();
    w.step(&[(PlayerId::PLAYER1, Command::Gather { units: vils.clone(), target: res })]);
    let mut first = vec![None; n];
    for t in 0..steps {
        w.step(&[]);
        for (i, v) in vils.iter().enumerate() {
            let e = w.entity(*v).unwrap();
            let working = matches!(e.state, EntityState::Gather { .. })
                && matches!(e.villager_action, VillagerAction::Working | VillagerAction::Proceeding);
            if working && first[i].is_none() {
                first[i] = Some(t);
            }
        }
    }
    first
}

#[test]
fn six_foragers_on_one_bush_all_start_quickly() {
    let first = first_work_steps(UnitKind::BerryBush, 6, 300);
    // ~4 tiles at 1.1 tiles/s is ~110 steps; allow detours around the bush.
    assert!(first.iter().all(|f| f.is_some_and(|t| t < 200)), "start steps {first:?}");
}

#[test]
fn five_lumberjacks_on_one_tree_all_start_quickly() {
    let first = first_work_steps(UnitKind::Tree, 5, 300);
    assert!(first.iter().all(|f| f.is_some_and(|t| t < 200)), "start steps {first:?}");
}
