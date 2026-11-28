//! Woodcutting and partial loads (`TRIBE_Action_Hunt` on trees, `RGE_Action_Gather`).

use aoe_assets::DatFile;
use aoe_core::{Command, EntityState, GameConfig, MapSize, PlayerId, UnitKind, World};
use glam::Vec2;

fn dat() -> Option<DatFile> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default())
        .join("AOE1/data2/empires.dat");
    path.exists().then(|| DatFile::load_file(&path).unwrap())
}

/// A lone villager next to a fresh tree, near the town centre.
fn setup(dat: &DatFile) -> (World, aoe_core::EntityId, aoe_core::EntityId) {
    let mut cfg = GameConfig::default();
    cfg.seed = 4;
    cfg.map_size = MapSize::Small;
    let mut w = World::new(cfg, Some(dat));
    let tile = w.find_build_spot_near(PlayerId::PLAYER1, UnitKind::House, w.p1_spawn, 4, 10).unwrap();
    let tp = Vec2::new(tile.0 as f32 + 0.5, tile.1 as f32 + 0.5);
    let tree = w.spawn_entity(PlayerId::GAIA, UnitKind::Tree, tp, 0, 1.0, tile);
    let vil = w.spawn_entity(PlayerId::PLAYER1, UnitKind::Villager, tp + Vec2::new(0.6, 0.0), 0, 1.0, (tile.0 + 1, tile.1));
    (w, vil, tree)
}

#[test]
fn a_tree_falls_after_nine_lumberjack_hits() {
    let Some(dat) = dat() else { return };
    let (mut w, vil, tree) = setup(&dat);
    assert_eq!(w.entity(tree).unwrap().hp, 25.0);
    w.step(&[(PlayerId::PLAYER1, Command::Gather { units: vec![vil], target: tree })]);
    let mut steps = 0;
    while !w.entity(tree).unwrap().is_felled {
        w.step(&[]);
        steps += 1;
        assert!(steps < 5000);
    }
    // 3 damage per 1.0 s reload: hits at 0, 1, …, 8 s.
    let secs = steps as f32 * w.step_seconds();
    assert!((7.5..10.0).contains(&secs), "felled after {secs}s");
}

#[test]
fn any_amount_is_carried_home_when_the_tree_runs_out() {
    let Some(dat) = dat() else { return };
    let (mut w, vil, tree) = setup(&dat);
    w.step(&[(PlayerId::PLAYER1, Command::Gather { units: vec![vil], target: tree })]);
    while !w.entity(tree).unwrap().is_felled {
        w.step(&[]);
    }
    let i = w.entity_index(tree).unwrap();
    w.entities[i].resource_left = 0.05;
    for _ in 0..40 {
        w.step(&[]);
    }
    let v = w.entity(vil).unwrap();
    assert!(matches!(v.state, EntityState::ReturnResource { .. }), "{:?}", v.state);
    assert!((v.carry_amount - 0.05).abs() < 1e-4);
}
