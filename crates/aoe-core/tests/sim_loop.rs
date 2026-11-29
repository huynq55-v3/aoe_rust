//! Simulation-loop tests: clock, per-player update order, unit-AI schedules.

use aoe_core::{AiSchedule, Command, EntityId, EntityState, PlayerId, UnitKind, World};
use glam::Vec2;

fn walkable_near(w: &World, p: Vec2) -> Vec2 {
    for r in 0..12i32 {
        for dy in -r..=r {
            for dx in -r..=r {
                let (x, y) = (p.x as i32 + dx, p.y as i32 + dy);
                if w.map.is_walkable(x, y)
                    && w.map.is_walkable(x + 2, y)
                    && !w.map.building_occupied[(y as usize) * w.map.width + x as usize]
                {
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

/// Two idle clubmen of opposing players, 2 tiles apart, far from both bases.
fn duel(schedule: AiSchedule) -> (World, EntityId, EntityId) {
    let mut w = World::new_skirmish(96, 96, 11, None);
    w.config.sim.ai_schedule = schedule;
    add_duel(w)
}

fn add_duel(mut w: World) -> (World, EntityId, EntityId) {
    let mid = walkable_near(&w, (w.p1_spawn + w.p2_spawn) * 0.5);
    let a = spawn(&mut w, PlayerId::PLAYER1, UnitKind::Clubman, mid);
    let b = spawn(&mut w, PlayerId::PLAYER2, UnitKind::Clubman, mid + Vec2::new(2.0, 0.0));
    (w, a, b)
}

/// Holds both units' idle search, steps until each player's visible-unit list has the
/// other (the fog runs every third step), then lets the next idle check search.
fn prime(w: &mut World, ids: &[EntityId]) {
    for &id in ids {
        w.entities.iter_mut().find(|e| e.id == id).unwrap().ai.idle_timeout = u32::MAX;
    }
    for _ in 0..7 {
        w.step(&[]);
    }
}

fn release(w: &mut World, ids: &[EntityId]) {
    for &id in ids {
        w.entities.iter_mut().find(|e| e.id == id).unwrap().ai.idle_timeout = 1;
    }
}

fn attacking(w: &World, id: EntityId) -> bool {
    matches!(w.entity(id).map(|e| &e.state), Some(EntityState::AttackUnit(_)))
}

#[test]
fn clock_advances_in_integer_ms() {
    let mut w = World::new_skirmish(96, 96, 1, None);
    for _ in 0..10 {
        w.step(&[]);
    }
    assert_eq!(w.clock.world_time_ms, 330);
    assert_eq!(w.clock.delta_ms, 33);
    assert!((w.clock.dt - 0.033).abs() < 1e-6);
}

#[test]
fn player_turn_runs_ai_only_for_the_player_whose_turn_it_is() {
    let mut w = World::new_skirmish(96, 96, 11, None);
    w.config.sim.ai_schedule = AiSchedule::PlayerTurn;
    // players = [Gaia, P1, P2]; add the units, then make the next step P2's turn.
    let (mut w, a, b) = add_duel(w);
    prime(&mut w, &[a, b]);
    while w.player_turn != 2 {
        w.step(&[]);
    }
    release(&mut w, &[a, b]);
    w.step(&[]); // turn 2: only P2 reacts
    assert!(attacking(&w, b), "P2 unit should acquire a target on P2's turn");
    assert!(!attacking(&w, a), "P1 unit must wait for P1's turn");
    w.step(&[]); // turn 0 (Gaia)
    assert!(!attacking(&w, a));
    w.step(&[]); // turn 1: P1 reacts
    assert!(attacking(&w, a), "P1 unit should acquire a target on P1's turn");
}

#[test]
fn interval_default_matches_original_latency_and_every_step_is_immediate() {
    // Default period = 3 players (incl. Gaia) x 33 ms: every unit decides within 3 steps.
    let (mut w, a, b) = duel(AiSchedule::Interval { period_ms: 0 });
    prime(&mut w, &[a, b]);
    release(&mut w, &[a, b]);
    let mut steps = 0;
    while !(attacking(&w, a) && attacking(&w, b)) {
        w.step(&[]);
        steps += 1;
        assert!(steps <= 3, "both units should acquire targets within one AI period");
    }

    let (mut w, a, b) = duel(AiSchedule::Interval { period_ms: 1 });
    prime(&mut w, &[a, b]);
    release(&mut w, &[a, b]);
    w.step(&[]);
    assert!(attacking(&w, a) && attacking(&w, b), "period <= step runs AI every step");
}

#[test]
fn attacked_notify_is_handled_by_unit_ai_not_inside_damage() {
    // Under PlayerTurn, a victim only reacts to being hit on its owner's turn.
    let mut w = World::new_skirmish(96, 96, 8, None);
    w.config.sim.ai_schedule = AiSchedule::PlayerTurn;
    let c = walkable_near(&w, (w.p1_spawn + w.p2_spawn) * 0.5);
    let victim = spawn(&mut w, PlayerId::PLAYER2, UnitKind::Clubman, c);
    let archer = spawn(&mut w, PlayerId::PLAYER1, UnitKind::Bowman, c + Vec2::new(4.9, 0.0));
    w.step(&[(PlayerId::PLAYER1, Command::AttackUnit { units: vec![archer], target: victim })]);
    let mut reacted_on_turn = None;
    for _ in 0..200 {
        let turn = w.player_turn;
        let hp_before = w.entity(victim).map(|e| e.hp);
        w.step(&[]);
        let was_hit = w.entity(victim).map(|e| e.hp) < hp_before;
        if attacking(&w, victim) {
            reacted_on_turn = Some(turn);
            break;
        }
        if was_hit {
            assert!(
                !w.entity(victim).unwrap().notify.is_empty() || turn == 2,
                "hit outside P2's turn must stay queued"
            );
        }
    }
    assert_eq!(reacted_on_turn, Some(2), "victim reacts on its owner's turn");
}

#[test]
fn new_missiles_are_not_updated_in_the_step_that_created_them() {
    let mut w = World::new_skirmish(96, 96, 8, None);
    let c = walkable_near(&w, (w.p1_spawn + w.p2_spawn) * 0.5);
    let victim = spawn(&mut w, PlayerId::PLAYER2, UnitKind::Clubman, c);
    let archer = spawn(&mut w, PlayerId::PLAYER1, UnitKind::Bowman, c + Vec2::new(4.0, 0.0));
    w.step(&[(PlayerId::PLAYER1, Command::AttackUnit { units: vec![archer], target: victim })]);
    for _ in 0..120 {
        let before: Vec<u32> = w.projectiles.iter().map(|p| p.id).collect();
        w.step(&[]);
        if let Some(new) = w.projectiles.iter().find(|p| !before.contains(&p.id)) {
            assert_eq!(new.timer, 0.0);
            assert_eq!(new.pos, new.start);
            return;
        }
    }
    panic!("archer never fired");
}

#[test]
fn every_schedule_is_deterministic() {
    for sched in [
        AiSchedule::PlayerTurn,
        AiSchedule::Interval { period_ms: 0 },
        AiSchedule::Interval { period_ms: 1 },
    ] {
        let run = || {
            let (mut w, _, _) = duel(sched);
            for _ in 0..300 {
                w.step(&[]);
            }
            w.entities.iter().map(|e| (e.id, e.pos.to_array(), e.hp)).collect::<Vec<_>>()
        };
        assert_eq!(run(), run(), "{sched:?}");
    }
}
