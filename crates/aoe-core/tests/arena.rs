//! Arenas for RL skills are cut out of a generated map with `retain_entities`. Removed trees
//! and mines must not leave invisible walls (map.blocked) behind.

use aoe_core::{Command, PlayerId, UnitKind, World};
use glam::Vec2;

#[test]
fn removed_trees_leave_no_invisible_walls() {
    let mut w = World::new_skirmish(96, 96, 5, None);
    let tree_tiles: Vec<(i32, i32)> = w
        .entities
        .iter()
        .filter(|e| e.owner == PlayerId::GAIA && e.kind.is_gaia_resource() && !e.kind.is_wildlife())
        .map(|e| (e.pos.x.floor() as i32, e.pos.y.floor() as i32))
        .collect();
    assert!(!tree_tiles.is_empty());
    let land = |w: &World, (x, y): (i32, i32)| w.map.idx(x, y).is_some_and(|i| !w.map.terrain[i].is_water());
    let blocked_before = tree_tiles.iter().filter(|&&t| land(&w, t) && !w.map.is_walkable(t.0, t.1)).count();
    assert!(blocked_before > 0, "trees should block their tiles");
    w.retain_entities(|e| !(e.owner == PlayerId::GAIA && e.kind.is_gaia_resource() && !e.kind.is_wildlife()));
    let still: Vec<_> = tree_tiles.iter().filter(|&&t| land(&w, t) && !w.map.is_walkable(t.0, t.1)).collect();
    assert!(still.is_empty(), "{} of {blocked_before} tree tiles still blocked after removal, e.g. {:?}", still.len(), &still[..still.len().min(5)]);

    // And a unit can walk through where a tree stood.
    let &(tx, ty) = tree_tiles.iter().find(|&&t| land(&w, t)).unwrap();
    let start = Vec2::new(tx as f32 - 3.5, ty as f32 + 0.5);
    let u = w.spawn_entity(PlayerId::PLAYER1, UnitKind::Clubman, start, 0, 1.0, (start.x as i32, start.y as i32));
    let goal = Vec2::new(tx as f32 + 0.5, ty as f32 + 0.5);
    w.step(&[(PlayerId::PLAYER1, Command::Move { units: vec![u], target: goal })]);
    for _ in 0..30 * 20 {
        w.step(&[]);
    }
    let d = w.entity(u).unwrap().pos.distance(goal);
    assert!(d < 1.0, "unit stopped {d:.2} tiles from a former tree tile");
}
