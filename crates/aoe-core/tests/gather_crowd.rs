//! Gatherers sharing one resource jam and queue, as in the original game.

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

/// Original behaviour: gatherers block each other (obstruction map, no exemption for own
/// units), so a crowd queues. The front ones start at once; blocked ones wait for room and
/// start later (or start where they stand once blocked within 0.5 tiles).
fn assert_queues(first: &[Option<usize>]) {
    let quick = first.iter().filter(|f| f.is_some_and(|t| t < 200)).count();
    let waited = first.iter().filter(|f| f.is_none_or(|t| t >= 300)).count();
    assert!(quick >= 3, "front gatherers should start quickly: {first:?}");
    assert!(waited >= 1, "a crowd of 6 should jam like the original: {first:?}");
    assert!(first.iter().all(|f| f.is_some()), "nobody may stay stuck forever: {first:?}");
}

#[test]
fn six_foragers_on_one_bush_queue() {
    assert_queues(&first_work_steps(UnitKind::BerryBush, 6, 3000));
}

#[test]
fn six_lumberjacks_on_one_tree_queue() {
    assert_queues(&first_work_steps(UnitKind::Tree, 6, 3000));
}
