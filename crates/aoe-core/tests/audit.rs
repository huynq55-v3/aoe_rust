//! Audit tests: RL-readiness properties (determinism, snapshot fidelity, thread safety)
//! and probes for exploitable mechanics.
//!
//! Tests marked `#[ignore = "KNOWN BUG ..."]` assert the *correct* behaviour and currently
//! FAIL; run them with `cargo test -p aoe-core --test audit -- --ignored` to reproduce.
//! See AUDIT.md section 5.

use aoe_core::{Command, EntityId, EntityState, PlayerId, ScriptedAi, UnitKind, World};
use glam::Vec2;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

/// Order-sensitive hash over all gameplay-relevant state (floats hashed by bit pattern).
fn state_hash(w: &World) -> u64 {
    let mut h = DefaultHasher::new();
    w.tick.hash(&mut h);
    for p in &w.players {
        p.resources.food.to_bits().hash(&mut h);
        p.resources.wood.to_bits().hash(&mut h);
        p.resources.gold.to_bits().hash(&mut h);
        p.resources.stone.to_bits().hash(&mut h);
        p.pop.hash(&mut h);
        p.pop_cap.hash(&mut h);
        (p.age as u8).hash(&mut h);
    }
    for e in &w.entities {
        e.id.hash(&mut h);
        e.pos.x.to_bits().hash(&mut h);
        e.pos.y.to_bits().hash(&mut h);
        e.hp.to_bits().hash(&mut h);
        e.resource_left.to_bits().hash(&mut h);
        e.carry_amount.to_bits().hash(&mut h);
        e.path.len().hash(&mut h);
        e.train_queue.len().hash(&mut h);
    }
    for pr in &w.projectiles {
        pr.pos.x.to_bits().hash(&mut h);
        pr.pos.y.to_bits().hash(&mut h);
    }
    w.map.blocked.hash(&mut h);
    h.finish()
}

fn run_ai_game(w: &mut World, ticks: u64) {
    let mut a1 = ScriptedAi::new(PlayerId::PLAYER1);
    let mut a2 = ScriptedAi::new(PlayerId::PLAYER2);
    for _ in 0..ticks {
        let mut c = a1.decide(w);
        c.extend(a2.decide(w));
        w.step(&c);
    }
}

fn walkable_near(w: &World, p: Vec2) -> Vec2 {
    for r in 0..10i32 {
        for dy in -r..=r {
            for dx in -r..=r {
                let (x, y) = (p.x as i32 + dx, p.y as i32 + dy);
                if w.map.is_walkable(x, y) && !w.map.building_occupied[(y as usize) * w.map.width + x as usize] {
                    return Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                }
            }
        }
    }
    p
}

fn spawn(w: &mut World, owner: PlayerId, kind: UnitKind, pos: Vec2) -> EntityId {
    w.spawn_entity(owner, kind, pos, 0, 1.0, (pos.x as i32, pos.y as i32))
}

// ---------------------------------------------------------------- RL readiness

#[test]
fn determinism_full_ai_game_same_seed() {
    let mut a = World::new_skirmish(96, 96, 2024, None);
    let mut b = World::new_skirmish(96, 96, 2024, None);
    run_ai_game(&mut a, 6000);
    run_ai_game(&mut b, 6000);
    assert_eq!(state_hash(&a), state_hash(&b));
}

#[test]
fn snapshot_clone_continues_identically() {
    let mut a = World::new_skirmish(96, 96, 77, None);
    run_ai_game(&mut a, 2500);
    let mut b = a.clone();
    // Note: ScriptedAi is stateless apart from config, so fresh instances are equivalent.
    run_ai_game(&mut a, 2500);
    run_ai_game(&mut b, 2500);
    assert_eq!(state_hash(&a), state_hash(&b));
}

#[test]
fn determinism_across_threads() {
    let reference = {
        let mut w = World::new_skirmish(96, 96, 5, None);
        run_ai_game(&mut w, 3000);
        state_hash(&w)
    };
    let handles: Vec<_> = (0..4)
        .map(|_| {
            std::thread::spawn(|| {
                let mut w = World::new_skirmish(96, 96, 5, None);
                run_ai_game(&mut w, 3000);
                state_hash(&w)
            })
        })
        .collect();
    for h in handles {
        assert_eq!(h.join().unwrap(), reference);
    }
}

#[test]
fn world_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync + Clone>() {}
    assert_send_sync::<World>();
}

#[test]
fn invariants_hold_during_ai_game() {
    for seed in [1u64, 2, 3] {
        let mut w = World::new_skirmish(96, 96, seed, None);
        let mut a1 = ScriptedAi::new(PlayerId::PLAYER1);
        let mut a2 = ScriptedAi::new(PlayerId::PLAYER2);
        for _ in 0..8000 {
            let mut c = a1.decide(&w);
            c.extend(a2.decide(&w));
            w.step(&c);
            for p in &w.players {
                let r = p.resources;
                assert!(r.food >= 0.0 && r.wood >= 0.0 && r.gold >= 0.0 && r.stone >= 0.0, "negative resources {r:?}");
                assert!(r.food.is_finite() && r.wood.is_finite());
            }
            for e in &w.entities {
                assert!(e.hp <= e.max_hp + 1e-3, "hp above max: {:?} {}", e.kind, e.hp);
                assert!(e.pos.is_finite(), "non-finite position");
            }
        }
    }
}

// ---------------------------------------------------------------- fixed bugs (regression)

#[test]
fn units_cannot_attack_trees_or_mines() {
    // FIXED (see AUDIT.md "Sửa đổi"): AttackUnit used to accept Gaia trees/mines/bushes,
    // letting units delete trees (cut through forests) or wipe gold mines.
    let mut w = World::new_skirmish(96, 96, 3, None);
    let tree = w
        .entities
        .iter()
        .filter(|e| e.kind == UnitKind::Tree)
        .min_by(|a, b| a.pos.distance(w.p1_spawn).total_cmp(&b.pos.distance(w.p1_spawn)))
        .unwrap();
    let (tree_id, tree_pos) = (tree.id, tree.pos);
    let p = walkable_near(&w, tree_pos + Vec2::new(1.0, 0.0));
    let club = spawn(&mut w, PlayerId::PLAYER1, UnitKind::Clubman, p);
    w.step(&[(PlayerId::PLAYER1, Command::AttackUnit { units: vec![club], target: tree_id })]);
    for _ in 0..600 {
        w.step(&[]);
    }
    assert!(w.entity(tree_id).is_some_and(|t| !t.is_dying()), "tree was destroyed by attacks");
}

#[test]
fn scripted_ai_as_player1_attacks_the_enemy() {
    // FIXED: ScriptedAi hard-coded PLAYER1 as the attack target, so an AI playing P1 attack-moved
    // onto its own base.
    let mut w = World::new_skirmish(96, 96, 4, None);
    let base = w.p1_spawn + Vec2::new(4.0, -4.0);
    for i in 0..6 {
        let p = walkable_near(&w, base + Vec2::new(i as f32 * 0.6, 0.0));
        spawn(&mut w, PlayerId::PLAYER1, UnitKind::Clubman, p);
    }
    let mut ai = ScriptedAi::new(PlayerId::PLAYER1);
    let cmds = ai.decide(&w);
    let target = cmds
        .iter()
        .find_map(|(_, c)| match c {
            Command::AttackMove { target, .. } => Some(*target),
            _ => None,
        })
        .expect("AI should launch an attack wave");
    assert!(target.distance(w.p2_spawn) < target.distance(w.p1_spawn), "attack target {target} is in own base");
}

// ---------------------------------------------------------------- known bugs (probes)

#[test]
#[ignore = "KNOWN BUG: buildings can be placed on top of units, trapping them forever"]
fn building_placed_on_units_does_not_trap_them() {
    let mut w = World::new_skirmish(96, 96, 6, None);
    let tile = w.map.find_build_spot_near(w.p1_spawn, (3, 3), 4, 10).unwrap();
    let center = Vec2::new(tile.0 as f32 + 1.5, tile.1 as f32 + 1.5);
    let enemy = spawn(&mut w, PlayerId::PLAYER2, UnitKind::Clubman, center);
    let vil = w
        .entities
        .iter()
        .find(|e| e.owner == PlayerId::PLAYER1 && e.kind == UnitKind::Villager)
        .unwrap()
        .id;
    w.step(&[(PlayerId::PLAYER1, Command::Build { builders: vec![vil], kind: UnitKind::Barracks, tile })]);
    let away = w.p2_spawn;
    w.step(&[(PlayerId::PLAYER2, Command::Move { units: vec![enemy], target: away })]);
    for _ in 0..400 {
        w.step(&[]);
    }
    let pos = w.entity(enemy).unwrap().pos;
    assert!(pos.distance(center) > 3.0, "enemy unit stuck inside the barracks footprint at {pos}");
}

#[test]
#[ignore = "KNOWN BUG: ranged hits carry no attacker id, so victims never retaliate"]
fn idle_unit_retaliates_against_ranged_attacker() {
    let mut w = World::new_skirmish(96, 96, 8, None);
    let c = walkable_near(&w, w.p1_spawn + Vec2::new(10.0, -10.0));
    let victim = spawn(&mut w, PlayerId::PLAYER2, UnitKind::Clubman, c);
    let archer_pos = walkable_near(&w, c + Vec2::new(4.9, 0.0)); // beyond clubman LOS (4.5)
    let archer = spawn(&mut w, PlayerId::PLAYER1, UnitKind::Bowman, archer_pos);
    w.step(&[(PlayerId::PLAYER1, Command::AttackUnit { units: vec![archer], target: victim })]);
    let start = w.entity(victim).unwrap().pos;
    for _ in 0..60 {
        w.step(&[]);
    }
    let moved = w.entity(victim).map(|v| v.pos.distance(start)).unwrap_or(0.0);
    let state = w.entity(victim).map(|v| v.state.clone());
    assert!(
        moved > 0.5 || matches!(state, Some(EntityState::AttackUnit(_))),
        "victim stood still while being shot (state {state:?})"
    );
}

/// `TRIBE_Building_Object::update_production_queue`: a unit only *starts* training while
/// the player has house room; it then always finishes. So three barracks that start together
/// with one free slot all deliver (the original overshoots the cap), but a unit queued with
/// no room waits at 0%.
#[test]
fn training_starts_only_with_house_room_like_the_original() {
    let mut w = World::new_skirmish(96, 96, 10, None);
    w.players[1].resources.food = 1000.0;
    let mut bks = Vec::new();
    for i in 0..3 {
        let p = walkable_near(&w, w.p1_spawn + Vec2::new(6.0 + 4.0 * i as f32, -6.0));
        bks.push(spawn(&mut w, PlayerId::PLAYER1, UnitKind::Barracks, p));
    }
    // P1 starts with 3 villagers and cap 4 (one TC): one free slot.
    let cmds: Vec<_> = bks
        .iter()
        .map(|&b| (PlayerId::PLAYER1, Command::Train { building: b, kind: UnitKind::Clubman }))
        .collect();
    w.step(&cmds);
    for _ in 0..1000 {
        w.step(&[]);
    }
    assert_eq!(w.player(PlayerId::PLAYER1).pop, 6, "all three started with room, all finish");

    // Now pop 6 > cap 4: a new job must wait at 0%.
    w.step(&[(PlayerId::PLAYER1, Command::Train { building: bks[0], kind: UnitKind::Clubman })]);
    for _ in 0..1000 {
        w.step(&[]);
    }
    let b = w.entity(bks[0]).unwrap();
    let job = b.train_queue.front().expect("job still queued");
    assert!(!job.started && job.remaining_sec == job.total_sec, "must wait at 0%: {job:?}");
    assert_eq!(w.player(PlayerId::PLAYER1).pop, 6);
}

#[test]
#[ignore = "KNOWN BUG: straight-line fallback movement slips through diagonal gaps that A* forbids"]
fn unit_cannot_leave_sealed_diagonal_enclosure() {
    let mut w = World::new_skirmish(96, 96, 12, None);
    let c = walkable_near(&w, w.p1_spawn + Vec2::new(12.0, -12.0));
    let (cx, cy) = (c.x as i32, c.y as i32);
    // Diamond ring |dx|+|dy| == 3: sealed for 8-neighbour A* with no corner cutting.
    for dy in -4i32..=4 {
        for dx in -4i32..=4 {
            let d = dx.abs() + dy.abs();
            if d == 3 {
                w.map.set_blocked(cx + dx, cy + dy, true);
            } else {
                w.map.set_blocked(cx + dx, cy + dy, false);
            }
        }
    }
    // Stand just inside the corner shared by (cx+1,cy+1) [inside] and (cx+2,cy+2) [outside];
    // both orthogonal neighbours (cx+2,cy+1),(cx+1,cy+2) are wall. A* finds no route and returns an
    // empty path, so the unit walks straight and only the destination tile is checked.
    let start = Vec2::new(cx as f32 + 1.97, cy as f32 + 1.97);
    let u = spawn(&mut w, PlayerId::PLAYER1, UnitKind::Clubman, start);
    w.step(&[(PlayerId::PLAYER1, Command::Move { units: vec![u], target: c + Vec2::new(10.0, 10.0) })]);
    for _ in 0..600 {
        w.step(&[]);
    }
    let p = w.entity(u).unwrap().pos;
    let d = (p.x as i32 - cx).abs() + (p.y as i32 - cy).abs();
    assert!(d < 3, "unit escaped the sealed enclosure to {p} (manhattan {d})");
}

#[test]
#[ignore = "KNOWN BUG: mobile units end up standing on blocked tiles (buildings placed on them)"]
fn mobile_units_never_stand_on_blocked_tiles() {
    let mut w = World::new_skirmish(96, 96, 1, None);
    let mut a1 = ScriptedAi::new(PlayerId::PLAYER1);
    let mut a2 = ScriptedAi::new(PlayerId::PLAYER2);
    let mut worst = 0usize;
    for _ in 0..8000 {
        let mut c = a1.decide(&w);
        c.extend(a2.decide(&w));
        w.step(&c);
        let bad = w
            .entities
            .iter()
            .filter(|e| e.kind.is_mobile() && !e.is_dying() && !e.is_carcass)
            .filter(|e| !w.map.is_walkable(e.pos.x as i32, e.pos.y as i32))
            .count();
        worst = worst.max(bad);
    }
    assert_eq!(worst, 0, "up to {worst} mobile units stood on blocked tiles");
}

#[test]
#[ignore = "KNOWN BUG: an unfinished 30-wood house foundation keeps a player alive forever"]
fn foundation_alone_does_not_keep_player_alive() {
    let mut w = World::new_skirmish(64, 64, 13, None);
    let tile = w.map.find_build_spot_near(Vec2::new(5.0, 5.0), (2, 2), 0, 6).unwrap();
    // Foundation with no builders, placed far from the base.
    w.step(&[(PlayerId::PLAYER1, Command::Build { builders: vec![], kind: UnitKind::House, tile })]);
    // Kill everything else of P1.
    let p1: Vec<EntityId> = w
        .entities
        .iter()
        .filter(|e| e.owner == PlayerId::PLAYER1 && e.is_completed())
        .map(|e| e.id)
        .collect();
    for id in p1 {
        let i = w.entity_index(id).unwrap();
        w.entities[i].hp = 0.0;
        w.entities[i].state = EntityState::Dying;
    }
    for _ in 0..100 {
        w.step(&[]);
    }
    assert_eq!(w.winner, Some(PlayerId::PLAYER2));
}
