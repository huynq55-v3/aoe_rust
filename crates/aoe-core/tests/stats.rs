//! `PlayerStats` (RL bookkeeping): kills, losses, damage, gathered resources.

use aoe_core::{Command, PlayerId, UnitKind, World};
use glam::Vec2;

fn open_tile_near(w: &World, p: Vec2) -> Vec2 {
    for r in 0..15i32 {
        for dy in -r..=r {
            for dx in -r..=r {
                let (x, y) = (p.x as i32 + dx, p.y as i32 + dy);
                let all_free = (-1..=1).all(|oy| (-1..=1).all(|ox| w.map.is_walkable(x + ox, y + oy)));
                if all_free {
                    return Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                }
            }
        }
    }
    p
}

#[test]
fn kill_is_counted_for_both_sides() {
    let mut w = World::new_skirmish(96, 96, 21, None);
    let c = open_tile_near(&w, Vec2::new(48.0, 48.0));
    let club = w.spawn_entity(PlayerId::PLAYER1, UnitKind::Clubman, c, 0, 1.0, (c.x as i32, c.y as i32));
    let v = c + Vec2::new(1.0, 0.0);
    let vil = w.spawn_entity(PlayerId::PLAYER2, UnitKind::Villager, v, 0, 1.0, (v.x as i32, v.y as i32));
    let vil_hp = w.entity(vil).unwrap().max_hp;
    let before1 = w.player(PlayerId::PLAYER1).stats.clone();
    let before2 = w.player(PlayerId::PLAYER2).stats.clone();
    w.step(&[(PlayerId::PLAYER1, Command::AttackUnit { units: vec![club], target: vil })]);
    for _ in 0..30 * 60 {
        w.step(&[]);
        if w.entity(vil).is_none_or(|e| e.is_dying()) {
            break;
        }
    }
    assert!(w.entity(vil).is_none_or(|e| e.is_dying()), "villager should be dead");
    let s1 = &w.player(PlayerId::PLAYER1).stats;
    let s2 = &w.player(PlayerId::PLAYER2).stats;
    assert_eq!(s1.villagers_killed - before1.villagers_killed, 1);
    assert_eq!(s1.units_killed - before1.units_killed, 1);
    assert_eq!(s2.villagers_lost - before2.villagers_lost, 1);
    assert_eq!(s2.units_lost - before2.units_lost, 1);
    let dealt = s1.damage_dealt - before1.damage_dealt;
    assert!((dealt - vil_hp).abs() < 1e-3, "dealt {dealt} vs villager hp {vil_hp} (overkill must not count)");
    let taken = s2.damage_taken - before2.damage_taken;
    assert!(taken >= vil_hp - 1e-3);
    assert!((s1.kill_value - before1.kill_value - 50.0).abs() < 1e-3, "villager costs 50 food");
}

#[test]
fn gathered_matches_bank_increase() {
    let mut w = World::new_skirmish(96, 96, 7, None);
    let v_id = w
        .entities
        .iter()
        .find(|e| e.owner == PlayerId::PLAYER1 && e.kind == UnitKind::Villager)
        .unwrap()
        .id;
    let spawn = w.p1_spawn;
    let berry = w
        .entities
        .iter()
        .filter(|e| e.owner == PlayerId::GAIA && e.kind == UnitKind::BerryBush)
        .min_by(|a, b| a.pos.distance(spawn).total_cmp(&b.pos.distance(spawn)))
        .unwrap()
        .id;
    let food0 = w.player(PlayerId::PLAYER1).resources.food;
    w.step(&[(PlayerId::PLAYER1, Command::Gather { units: vec![v_id], target: berry })]);
    for _ in 0..30 * 90 {
        w.step(&[]);
    }
    let p = w.player(PlayerId::PLAYER1);
    let gained = p.resources.food - food0;
    assert!(gained > 0.0, "no food delivered");
    assert!((p.stats.gathered.food - gained).abs() < 1e-3, "gathered {} vs bank +{gained}", p.stats.gathered.food);
}

#[test]
fn counters_do_not_change_the_simulation() {
    // Stats are write-only: two identical runs stay identical, and stats are equal too.
    let run = || {
        let mut w = World::new_skirmish(96, 96, 99, None);
        let mut a1 = aoe_core::ScriptedAi::new(PlayerId::PLAYER1);
        let mut a2 = aoe_core::ScriptedAi::new(PlayerId::PLAYER2);
        for _ in 0..30 * 120 {
            let mut c = a1.decide(&w);
            c.extend(a2.decide(&w));
            w.step(&c);
        }
        let p = w.player(PlayerId::PLAYER1);
        (w.entities.len(), p.resources.food.to_bits(), p.stats.gathered.food.to_bits())
    };
    assert_eq!(run(), run());
}
