//! Group move (`RGE_Command::do_command_move`, `Command.cpp:322`).

use aoe_core::{Command, GameConfig, MapSize, PlayerId, UnitKind, World};
use glam::Vec2;

fn open_area(w: &World, near: Vec2, r: i32) -> Vec2 {
    for rr in 0..200i32 {
        for dy in -rr..=rr {
            for dx in -rr..=rr {
                let (x, y) = (near.x as i32 + dx, near.y as i32 + dy);
                if (-r..=r).all(|a| (-r..=r).all(|b| w.map.is_walkable(x + a, y + b))) {
                    return Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                }
            }
        }
    }
    panic!("no open area");
}

fn triangle(side: f32) -> (World, Vec<aoe_core::EntityId>, Vec2) {
    let mut cfg = GameConfig::default();
    cfg.seed = 11;
    cfg.map_size = MapSize::Small;
    let mut w = World::new(cfg, None);
    let c = open_area(&w, (w.p1_spawn + w.p2_spawn) * 0.5, (side * 0.6) as i32 + 1);
    let r = side / 3f32.sqrt();
    let ids = (0..3)
        .map(|k| {
            let a = std::f32::consts::TAU * k as f32 / 3.0 + 0.3;
            let p = c + Vec2::new(a.cos(), a.sin()) * r;
            w.spawn_entity(PlayerId::PLAYER1, UnitKind::Villager, p, 0, 1.0, (p.x as i32, p.y as i32))
        })
        .collect();
    (w, ids, c)
}

fn dists(w: &World, ids: &[aoe_core::EntityId], c: Vec2) -> Vec<f32> {
    ids.iter().map(|&id| w.entity(id).unwrap().pos.distance(c)).collect()
}

#[test]
fn a_spread_group_clicked_at_its_centre_converges() {
    let (mut w, ids, c) = triangle(12.0);
    let before = dists(&w, &ids, c);
    w.step(&[(PlayerId::PLAYER1, Command::Move { units: ids.clone(), target: c })]);
    for _ in 0..200 {
        w.step(&[]);
    }
    let after = dists(&w, &ids, c);
    println!("{before:?} -> {after:?}");
    assert!(after.iter().zip(&before).all(|(a, b)| a + 3.0 < *b), "{before:?} -> {after:?}");
}

#[test]
fn a_compact_group_clicked_at_its_centroid_stays_put_like_the_original() {
    let (mut w, ids, c) = triangle(5.0);
    let centroid = ids.iter().map(|&id| w.entity(id).unwrap().pos).sum::<Vec2>() / 3.0;
    let before: Vec<Vec2> = ids.iter().map(|&id| w.entity(id).unwrap().pos).collect();
    w.step(&[(PlayerId::PLAYER1, Command::Move { units: ids.clone(), target: centroid })]);
    for _ in 0..100 {
        w.step(&[]);
    }
    for (id, b) in ids.iter().zip(&before) {
        assert!(w.entity(*id).unwrap().pos.distance(*b) < 0.3);
    }
    let _ = c;
}

#[test]
fn selection_order_can_make_a_spread_group_keep_its_shape() {
    // x descending: every unit only lowers minX, maxX stays 0, so the extent test passes.
    let mut cfg = GameConfig::default();
    cfg.seed = 11;
    cfg.map_size = MapSize::Small;
    let mut w = World::new(cfg, None);
    let c = open_area(&w, (w.p1_spawn + w.p2_spawn) * 0.5, 9);
    let ps = [c + Vec2::new(6.0, 6.0), c, c - Vec2::new(6.0, 6.0)];
    let ids: Vec<_> = ps
        .iter()
        .map(|&p| w.spawn_entity(PlayerId::PLAYER1, UnitKind::Villager, p, 0, 1.0, (p.x as i32, p.y as i32)))
        .collect();
    w.step(&[(PlayerId::PLAYER1, Command::Move { units: ids.clone(), target: c })]);
    for _ in 0..200 {
        w.step(&[]);
    }
    let far = ids.iter().filter(|&&id| w.entity(id).unwrap().pos.distance(c) > 5.0).count();
    assert_eq!(far, 2, "outer units keep their offsets");
}
