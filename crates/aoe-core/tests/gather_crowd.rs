//! Gatherers sharing one resource jam and queue, as in the original game.

use aoe_core::{Command, EntityId, EntityState, PlayerId, ResourceType, UnitKind, VillagerAction, World};
use glam::Vec2;
use std::collections::HashSet;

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

fn clear_box(w: &mut World, min_x: i32, min_y: i32, max_x: i32, max_y: i32) {
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            w.map.set_blocked(x, y, false);
        }
    }
    let fmin_x = min_x as f32;
    let fmin_y = min_y as f32;
    let fmax_x = (max_x + 1) as f32;
    let fmax_y = (max_y + 1) as f32;
    w.retain_entities(|e| {
        !(e.pos.x >= fmin_x && e.pos.x <= fmax_x && e.pos.y >= fmin_y && e.pos.y <= fmax_y)
    });
}

#[test]
fn twelve_clubmen_attacking_town_center_auto_spread_around_sides() {
    let mut w = World::new_skirmish(96, 96, 19, None);
    clear_box(&mut w, 28, 28, 52, 52);

    let tc_tile = (39, 39);
    let tc_center = Vec2::new(40.5, 40.5);
    w.map
        .set_building_footprint(tc_tile, (3, 3), UnitKind::TownCenter, true);
    let p2_tc = w.spawn_entity(
        PlayerId::PLAYER2,
        UnitKind::TownCenter,
        tc_center,
        0,
        1.0,
        tc_tile,
    );

    let mut clubmen = Vec::with_capacity(12);
    for r in 0..4 {
        for c in 0..3 {
            let pos = Vec2::new(34.5 + c as f32, 39.0 + r as f32);
            clubmen.push(w.spawn_entity(
                PlayerId::PLAYER1,
                UnitKind::Clubman,
                pos,
                0,
                1.0,
                (pos.x as i32, pos.y as i32),
            ));
        }
    }

    w.step(&[(
        PlayerId::PLAYER1,
        Command::AttackUnit {
            units: clubmen.clone(),
            target: p2_tc,
        },
    )]);

    for _ in 0..450 {
        w.step(&[]);
    }

    let mut west = 0;
    let mut north = 0;
    let mut south = 0;
    let mut east = 0;
    let mut engaged_or_near = 0;

    for cid in &clubmen {
        let e = w.entity(*cid).unwrap();
        let dx = ((e.pos.x - tc_center.x).abs() - 0.3 - 1.5).max(0.0);
        let dy = ((e.pos.y - tc_center.y).abs() - 0.3 - 1.5).max(0.0);
        let gap = (dx * dx + dy * dy).sqrt();
        if gap <= 1.2 || e.attack_engaged {
            engaged_or_near += 1;
        }
        if e.pos.x < 39.0 {
            west += 1;
        } else if e.pos.x > 42.0 {
            east += 1;
        }
        if e.pos.y < 39.0 {
            north += 1;
        } else if e.pos.y > 42.0 {
            south += 1;
        }
    }

    let active_sides = [west > 0, north > 0, south > 0, east > 0]
        .into_iter()
        .filter(|&b| b)
        .count();
    assert!(
        engaged_or_near >= 8,
        "Expected >= 8 of 12 clubmen in reach around TC, got {engaged_or_near}"
    );
    assert!(
        active_sides >= 2,
        "Expected clubmen to auto-spread across >= 2 sides of TC, got W={west} N={north} S={south} E={east}"
    );
}

#[test]
fn lumberjacks_searching_from_own_tiles_or_crowded_edge_split_across_forest_wall() {
    let mut w = World::new_skirmish(96, 96, 23, None);
    clear_box(&mut w, 10, 14, 28, 28);

    // Own Town Center west of the forest
    let tc_tile = (12, 19);
    w.map
        .set_building_footprint(tc_tile, (3, 3), UnitKind::TownCenter, true);
    w.spawn_entity(
        PlayerId::PLAYER1,
        UnitKind::TownCenter,
        Vec2::new(13.5, 20.5),
        0,
        1.0,
        tc_tile,
    );

    // 2-deep forest wall at x = 20..=21, y = 16..=24
    for x in 20..=21 {
        for y in 16..=24 {
            w.map.set_blocked(x, y, true);
            w.spawn_entity(
                PlayerId::GAIA,
                UnitKind::Tree,
                Vec2::new(x as f32 + 0.5, y as f32 + 0.5),
                0,
                1.0,
                (x, y),
            );
        }
    }

    // Part A: Villagers with empty carry searching from their own tiles (state 3)
    // pick the closest tree to THEIR own tile, splitting naturally along the forest wall.
    // Simulate a standing front tree at (19, 20) almost completely depleted on hit:
    w.map.set_blocked(19, 20, true);
    let front_tree = w.spawn_entity(
        PlayerId::GAIA,
        UnitKind::Tree,
        Vec2::new(19.5, 20.5),
        0,
        1.0,
        (19, 20),
    );
    if let Some(fi) = w.entity_index(front_tree) {
        w.entities[fi].is_felled = true;
        w.entities[fi].hp = 0.0;
        w.entities[fi].resource_left = 0.02;
    }

    let v0 = w.spawn_entity(
        PlayerId::PLAYER1,
        UnitKind::Villager,
        Vec2::new(18.5, 20.5),
        0,
        1.0,
        (18, 20),
    );
    let v1 = w.spawn_entity(
        PlayerId::PLAYER1,
        UnitKind::Villager,
        Vec2::new(19.5, 19.5),
        0,
        1.0,
        (19, 19),
    );
    let v2 = w.spawn_entity(
        PlayerId::PLAYER1,
        UnitKind::Villager,
        Vec2::new(19.5, 21.5),
        0,
        1.0,
        (19, 21),
    );
    let vils_a = vec![v0, v1, v2];
    w.step(&[(
        PlayerId::PLAYER1,
        Command::Gather {
            units: vils_a.clone(),
            target: front_tree,
        },
    )]);
    // Someone else takes the last wood before they arrive, so all three reach it empty-handed
    // (anyone holding even 0.01 walks to the drop site first, like `set_state(8)`).
    if let Some(fi) = w.entity_index(front_tree) {
        w.entities[fi].resource_left = 0.0;
    }
    for _ in 0..80 {
        w.step(&[]);
    }
    let targets_a: HashSet<EntityId> = vils_a
        .iter()
        .filter_map(|vid| match w.entity(*vid).unwrap().state {
            EntityState::Gather { target, .. } if target != EntityId(0) && target != front_tree => {
                Some(target)
            }
            _ => None,
        })
        .collect();
    assert!(
        targets_a.len() >= 2,
        "Empty-handed gatherers at different edges should split onto distinct trees, got {targets_a:?}"
    );

    // Part B: 5 crowded lumberjacks returning to the forest wall overflow via `can_path` +
    // `exclude_list` once the single exposed West edge of the closest tree fills up.
    let mut crowd = Vec::new();
    for y_off in 0..5 {
        let p = Vec2::new(17.5 + (y_off % 2) as f32, 19.5 + (y_off / 2) as f32);
        let vid = w.spawn_entity(
            PlayerId::PLAYER1,
            UnitKind::Villager,
            p,
            0,
            1.0,
            (p.x as i32, p.y as i32),
        );
        crowd.push(vid);
    }
    let mid_tree = w
        .entities
        .iter()
        .find(|e| e.kind == UnitKind::Tree && e.pos.distance(Vec2::new(20.5, 20.5)) < 0.1)
        .unwrap()
        .id;
    w.step(&[(
        PlayerId::PLAYER1,
        Command::Gather {
            units: crowd.clone(),
            target: mid_tree,
        },
    )]);
    for _ in 0..500 {
        w.step(&[]);
    }
    let distinct_crowd_targets: HashSet<EntityId> = crowd
        .iter()
        .filter_map(|vid| match w.entity(*vid).unwrap().state {
            EntityState::Gather { target, .. } if target != EntityId(0) => Some(target),
            _ => None,
        })
        .collect();
    assert!(
        distinct_crowd_targets.len() >= 2,
        "Blocked crowd at full forest-wall tree should overflow via canPath onto neighboring trees, got {distinct_crowd_targets:?}"
    );
}

#[test]
fn blocked_dropoff_waits_3s_then_succeeds() {
    let mut w = World::new_skirmish(96, 96, 37, None);
    clear_box(&mut w, 32, 32, 48, 48);

    let tc_tile = (39, 39);
    let tc_center = Vec2::new(40.5, 40.5);
    w.map
        .set_building_footprint(tc_tile, (3, 3), UnitKind::TownCenter, true);
    let tc = w.spawn_entity(
        PlayerId::PLAYER1,
        UnitKind::TownCenter,
        tc_center,
        0,
        1.0,
        tc_tile,
    );

    // Box in the Town Center perimeter tightly on all sides with idle villagers
    let mut blockers = Vec::new();
    for y in 38..=42 {
        for x in 38..=42 {
            if (39..=41).contains(&x) && (39..=41).contains(&y) {
                continue;
            }
            blockers.push(w.spawn_entity(
                PlayerId::PLAYER1,
                UnitKind::Villager,
                Vec2::new(x as f32 + 0.5, y as f32 + 0.5),
                0,
                1.0,
                (x, y),
            ));
        }
    }

    let carrier = w.spawn_entity(
        PlayerId::PLAYER1,
        UnitKind::Villager,
        Vec2::new(36.5, 40.5),
        0,
        1.0,
        (36, 40),
    );
    if let Some(ci) = w.entity_index(carrier) {
        w.entities[ci].carry_type = Some(ResourceType::Wood);
        w.entities[ci].carry_amount = 10.0;
    }

    let init_wood = w.player(PlayerId::PLAYER1).resources.wood;
    w.step(&[(
        PlayerId::PLAYER1,
        Command::DropOff {
            units: vec![carrier],
            dropoff: tc,
        },
    )]);

    // Let carrier reach the human wall and trigger -3.0s pause (`action_timer < 0.0`)
    let mut saw_wait_timer = false;
    for _ in 0..350 {
        w.step(&[]);
        if w.entity(carrier).unwrap().action_timer < -0.5 {
            saw_wait_timer = true;
            break;
        }
    }
    assert!(
        saw_wait_timer,
        "Blocked carrier should enter 3s wait timer (action_timer < 0)"
    );
    assert!(
        (w.player(PlayerId::PLAYER1).resources.wood - init_wood).abs() < 0.01,
        "Wood must not be deposited while TC perimeter is blocked"
    );

    // Move two adjacent blockers on the West side away to open a gap
    let west_mid = blockers
        .iter()
        .copied()
        .find(|id| {
            let p = w.entity(*id).unwrap().pos;
            (p.x - 38.5).abs() < 0.1 && (p.y - 40.5).abs() < 0.1
        })
        .unwrap();
    let west_north = blockers
        .iter()
        .copied()
        .find(|id| {
            let p = w.entity(*id).unwrap().pos;
            (p.x - 38.5).abs() < 0.1 && (p.y - 39.5).abs() < 0.1
        })
        .unwrap();
    w.step(&[(
        PlayerId::PLAYER1,
        Command::Move {
            units: vec![west_mid, west_north],
            target: Vec2::new(35.5, 36.5),
        },
    )]);

    for _ in 0..350 {
        w.step(&[]);
        if w.player(PlayerId::PLAYER1).resources.wood >= init_wood + 10.0 - 0.01 {
            break;
        }
    }
    assert!(
        w.player(PlayerId::PLAYER1).resources.wood >= init_wood + 10.0 - 0.01,
        "Carrier should retry after 3s pause and deposit wood once gap opens"
    );
}
