//! Building placement and payment (`TRIBE_Command::do_command_build`, `check_placement`).

use aoe_assets::DatFile;
use aoe_core::{Command, GameConfig, MapSize, PlayerId, UnitKind, World};
use glam::Vec2;

fn dat() -> Option<DatFile> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default())
        .join("AOE1/data2/empires.dat");
    path.exists().then(|| DatFile::load_file(&path).unwrap())
}

fn setup(dat: &DatFile) -> (World, aoe_core::EntityId, (i32, i32)) {
    let mut cfg = GameConfig::default();
    cfg.seed = 4;
    cfg.map_size = MapSize::Small;
    let w = World::new(cfg, Some(dat));
    let vil = w.entities.iter().find(|e| e.owner == PlayerId::PLAYER1 && e.kind == UnitKind::Villager).unwrap().id;
    let tile = w.find_build_spot_near(PlayerId::PLAYER1, UnitKind::House, w.p1_spawn, 4, 10).unwrap();
    (w, vil, tile)
}

fn houses(w: &World) -> usize {
    w.entities.iter().filter(|e| e.owner == PlayerId::PLAYER1 && e.kind == UnitKind::House).count()
}

#[test]
fn the_full_cost_is_paid_when_the_foundation_is_placed() {
    let Some(dat) = dat() else { return };
    let (mut w, vil, tile) = setup(&dat);
    let wood0 = w.player(PlayerId::PLAYER1).resources.wood;
    let cost = w.unit_cost(PlayerId::PLAYER1, UnitKind::House).wood;
    w.step(&[(PlayerId::PLAYER1, Command::Build { builders: vec![vil], kind: UnitKind::House, tile })]);
    assert_eq!(houses(&w), 1);
    assert_eq!(w.player(PlayerId::PLAYER1).resources.wood, wood0 - cost);
    for _ in 0..600 {
        w.step(&[]);
    }
    assert_eq!(w.player(PlayerId::PLAYER1).resources.wood, wood0 - cost, "nothing more while building");
}

#[test]
fn no_foundation_without_the_resources() {
    let Some(dat) = dat() else { return };
    let (mut w, vil, tile) = setup(&dat);
    w.player_mut(PlayerId::PLAYER1).resources.wood = 10.0;
    w.step(&[(PlayerId::PLAYER1, Command::Build { builders: vec![vil], kind: UnitKind::House, tile })]);
    assert_eq!(houses(&w), 0);
    assert_eq!(w.player(PlayerId::PLAYER1).resources.wood, 10.0);
}

#[test]
fn units_and_resources_in_the_way_block_the_foundation() {
    let Some(dat) = dat() else { return };
    let (mut w, vil, tile) = setup(&dat);
    let centre = Vec2::new(tile.0 as f32 + 1.0, tile.1 as f32 + 1.0);
    assert_eq!(w.check_build_placement(PlayerId::PLAYER1, UnitKind::House, tile), 0);
    // An enemy unit, then one of our own, standing on the spot.
    for owner in [PlayerId::PLAYER2, PlayerId::PLAYER1] {
        let u = w.spawn_entity(owner, UnitKind::Clubman, centre + Vec2::new(0.4, -0.3), 0, 1.0, (0, 0));
        assert_eq!(w.check_build_placement(PlayerId::PLAYER1, UnitKind::House, tile), 6, "{owner:?}");
        w.step(&[(PlayerId::PLAYER1, Command::Build { builders: vec![vil], kind: UnitKind::House, tile })]);
        assert_eq!(houses(&w), 0);
        let i = w.entity_index(u).unwrap();
        w.entities[i].pos = Vec2::new(1.5, 1.5);
        w.entities[i].prev_pos = Vec2::new(1.5, 1.5);
    }
    // A berry bush overlapping the box.
    w.spawn_entity(PlayerId::GAIA, UnitKind::BerryBush, centre + Vec2::new(1.1, 0.0), 0, 1.0, (tile.0 + 2, tile.1));
    assert_eq!(w.check_build_placement(PlayerId::PLAYER1, UnitKind::House, tile), 6);
}

#[test]
fn a_unit_just_outside_the_box_does_not_block() {
    let Some(dat) = dat() else { return };
    let (mut w, _, tile) = setup(&dat);
    // House construction radius 1.0 + clubman radius 0.3.
    let centre = Vec2::new(tile.0 as f32 + 1.0, tile.1 as f32 + 1.0);
    w.spawn_entity(PlayerId::PLAYER1, UnitKind::Clubman, centre + Vec2::new(1.35, 0.0), 0, 1.0, (0, 0));
    assert_eq!(w.check_build_placement(PlayerId::PLAYER1, UnitKind::House, tile), 0);
}

fn place_house(w: &mut World, vil: aoe_core::EntityId, tile: (i32, i32)) -> aoe_core::EntityId {
    w.step(&[(PlayerId::PLAYER1, Command::Build { builders: vec![vil], kind: UnitKind::House, tile })]);
    w.entities.iter().find(|e| e.owner == PlayerId::PLAYER1 && e.kind == UnitKind::House).unwrap().id
}

#[test]
fn deleting_a_fresh_foundation_refunds_half_the_cost() {
    let Some(dat) = dat() else { return };
    let (mut w, vil, tile) = setup(&dat);
    let wood0 = w.player(PlayerId::PLAYER1).resources.wood;
    let cost = w.unit_cost(PlayerId::PLAYER1, UnitKind::House).wood;
    let h = place_house(&mut w, vil, tile);
    w.step(&[(PlayerId::PLAYER1, Command::Stop { units: vec![vil] })]);
    w.step(&[(PlayerId::PLAYER1, Command::Delete { target: h })]);
    let wood = w.player(PlayerId::PLAYER1).resources.wood;
    assert!((wood - (wood0 - cost * 0.5)).abs() < 0.01, "{wood} vs {}", wood0 - cost * 0.5);
    assert!(w.entity(h).is_none_or(|e| e.is_dying()));
    // The spot is free again.
    for _ in 0..200 {
        w.step(&[]);
    }
    assert_eq!(w.check_build_placement(PlayerId::PLAYER1, UnitKind::House, tile), 0);
}

#[test]
fn a_half_built_foundation_refunds_less_and_a_finished_building_nothing() {
    let Some(dat) = dat() else { return };
    let (mut w, vil, tile) = setup(&dat);
    let h = place_house(&mut w, vil, tile);
    while w.entity(h).unwrap().build_progress < 0.5 {
        w.step(&[]);
    }
    let p = w.entity(h).unwrap().build_progress;
    let cost = w.unit_cost(PlayerId::PLAYER1, UnitKind::House).wood;
    let wood0 = w.player(PlayerId::PLAYER1).resources.wood;
    w.step(&[(PlayerId::PLAYER1, Command::Delete { target: h })]);
    let got = w.player(PlayerId::PLAYER1).resources.wood - wood0;
    assert!((got - cost * (1.0 - p) * 0.5).abs() < 0.2, "refund {got}");

    let tile2 = w.find_build_spot_near(PlayerId::PLAYER1, UnitKind::House, w.p1_spawn, 4, 12).unwrap();
    w.step(&[(PlayerId::PLAYER1, Command::Build { builders: vec![vil], kind: UnitKind::House, tile: tile2 })]);
    let h2 = w.entities.iter().filter(|e| e.kind == UnitKind::House && !e.is_dying()).last().unwrap().id;
    while !w.entity(h2).unwrap().is_completed() {
        w.step(&[]);
    }
    let wood1 = w.player(PlayerId::PLAYER1).resources.wood;
    w.step(&[(PlayerId::PLAYER1, Command::Delete { target: h2 })]);
    assert_eq!(w.player(PlayerId::PLAYER1).resources.wood, wood1);
    assert!(w.entity(h2).is_none_or(|e| e.is_dying()));
}

#[test]
fn deleting_units_and_enemy_objects() {
    let Some(dat) = dat() else { return };
    let (mut w, vil, _) = setup(&dat);
    let enemy = w.entities.iter().find(|e| e.owner == PlayerId::PLAYER2 && e.kind == UnitKind::Villager).unwrap().id;
    w.step(&[(PlayerId::PLAYER1, Command::Delete { target: enemy })]);
    assert!(!w.entity(enemy).unwrap().is_dying(), "cannot delete others' objects");
    w.step(&[(PlayerId::PLAYER1, Command::Delete { target: vil })]);
    assert!(w.entity(vil).is_none_or(|e| e.is_dying()));
}

#[test]
fn repairing_restores_hp_and_costs_half_the_price_for_full_hp() {
    let Some(dat) = dat() else { return };
    let (mut w, vil, tile) = setup(&dat);
    let h = place_house(&mut w, vil, tile);
    while !w.entity(h).unwrap().is_completed() {
        w.step(&[]);
    }
    let i = w.entity_index(h).unwrap();
    let max = w.entities[i].max_hp;
    w.entities[i].hp = max * 0.2;
    let wood0 = w.player(PlayerId::PLAYER1).resources.wood;
    w.step(&[(PlayerId::PLAYER1, Command::RepairOrBuild { builders: vec![vil], target: h })]);
    let mut ticks = 0;
    while w.entity(h).unwrap().hp < max && ticks < 20_000 {
        w.step(&[]);
        ticks += 1;
    }
    assert_eq!(w.entity(h).unwrap().hp, max);
    let spent = wood0 - w.player(PlayerId::PLAYER1).resources.wood;
    let cost = w.unit_cost(PlayerId::PLAYER1, UnitKind::House).wood;
    assert!((spent - cost * 0.8 * 0.5).abs() < 0.1, "spent {spent}");
    // House: 75 hp / 20 build points at 0.3 points/s ≈ 1.125 hp/s, so 60 hp ≈ 53 s.
    let secs = ticks as f32 * w.step_seconds();
    assert!((40.0..70.0).contains(&secs), "{secs}s");
}

#[test]
fn repair_stops_without_resources() {
    let Some(dat) = dat() else { return };
    let (mut w, vil, tile) = setup(&dat);
    let h = place_house(&mut w, vil, tile);
    while !w.entity(h).unwrap().is_completed() {
        w.step(&[]);
    }
    let i = w.entity_index(h).unwrap();
    w.entities[i].hp = 10.0;
    w.player_mut(PlayerId::PLAYER1).resources.wood = 0.0;
    w.step(&[(PlayerId::PLAYER1, Command::RepairOrBuild { builders: vec![vil], target: h })]);
    for _ in 0..2000 {
        w.step(&[]);
    }
    assert_eq!(w.entity(h).unwrap().hp, 10.0);
    assert!(w.entity(vil).unwrap().is_idle());
}

#[test]
fn farms_and_undamaged_buildings_get_no_repair_task() {
    let Some(dat) = dat() else { return };
    let (mut w, vil, tile) = setup(&dat);
    let h = place_house(&mut w, vil, tile);
    while !w.entity(h).unwrap().is_completed() {
        w.step(&[]);
    }
    w.step(&[(PlayerId::PLAYER1, Command::Stop { units: vec![vil] })]);
    w.step(&[(PlayerId::PLAYER1, Command::RepairOrBuild { builders: vec![vil], target: h })]);
    assert!(w.entity(vil).unwrap().is_idle(), "full hp: no task");

    let ft = w.find_build_spot_near(PlayerId::PLAYER1, UnitKind::Farm, w.p1_spawn, 4, 14).unwrap();
    let fp = Vec2::new(ft.0 as f32 + 1.5, ft.1 as f32 + 1.5);
    let farm = w.spawn_entity(PlayerId::PLAYER1, UnitKind::Farm, fp, 0, 1.0, ft);
    let i = w.entity_index(farm).unwrap();
    w.entities[i].hp = w.entities[i].max_hp * 0.5;
    w.step(&[(PlayerId::PLAYER1, Command::RepairOrBuild { builders: vec![vil], target: farm })]);
    assert!(w.entity(vil).unwrap().is_idle(), "farms are never repaired (ttsk_lst.cpp:85)");
}
