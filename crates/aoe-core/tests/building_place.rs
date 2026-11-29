//! Placing buildings: trees under a foundation (`check_destructables`) and the age look
//! (`building_facet`).

use aoe_assets::DatFile;
use aoe_core::{Command, GameConfig, MapSize, PlayerId, RevealMode, UnitKind, World};

const P1: PlayerId = PlayerId::PLAYER1;

fn dat() -> Option<DatFile> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default())
        .join("AOE1/data2/empires.dat");
    path.exists().then(|| DatFile::load_file(&path).unwrap())
}

fn world(dat: &DatFile) -> World {
    let mut cfg = GameConfig::default();
    cfg.seed = 11;
    cfg.map_size = MapSize::Small;
    cfg.reveal_mode = RevealMode::AllVisible;
    let mut w = World::new(cfg, Some(dat));
    let r = &mut w.player_mut(P1).resources;
    r.food = 20_000.0;
    r.wood = 20_000.0;
    r.gold = 20_000.0;
    r.stone = 20_000.0;
    w
}

/// A tree's master `can_be_built_on`: a house may be placed over a tree, and placing the
/// foundation removes the tree (no stump, no wood).
#[test]
fn a_foundation_placed_over_a_tree_removes_it() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat);
    let vil = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::Villager).unwrap().id;
    let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().pos;
    // The tree nearest the town center whose tile can take a house's top-left corner.
    let mut trees: Vec<_> = w
        .entities
        .iter()
        .filter(|e| e.kind == UnitKind::Tree)
        .map(|e| (e.id, e.pos, (e.pos.x as i32, e.pos.y as i32)))
        .collect();
    trees.sort_by(|a, b| a.1.distance(tc).total_cmp(&b.1.distance(tc)));
    let (tree, _, tile) = *trees
        .iter()
        .find(|t| w.check_build_placement(P1, UnitKind::House, t.2) == 0)
        .expect("a tree a house can be placed over");
    let wood_before: f32 = w.entities.iter().filter(|e| e.kind == UnitKind::Tree).map(|e| e.resource_left).sum();
    w.step(&[(P1, Command::Build { builders: vec![vil], kind: UnitKind::House, tile })]);
    w.step(&[]);
    assert!(w.entity(tree).is_none(), "the tree is gone once the foundation is placed");
    let wood_after: f32 = w.entities.iter().filter(|e| e.kind == UnitKind::Tree).map(|e| e.resource_left).sum();
    assert!(wood_after < wood_before);
    // The house still blocks its tiles, and gets built.
    assert!(!w.map.is_walkable(tile.0, tile.1));
    let house = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::House).unwrap().id;
    for _ in 0..30 * 60 {
        w.step(&[]);
    }
    assert!(w.entity(house).unwrap().is_completed());
    assert!(!w.map.is_walkable(tile.0, tile.1));
}

/// Age effects set attribute 17 (`building_facet`) on masters and on the player's live
/// buildings; new buildings take the master's.
#[test]
fn age_effects_turn_buildings_to_their_age_look() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat);
    let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().id;
    assert_eq!(w.entity(tc).unwrap().bldg_facet, w.master_building_facet(P1, UnitKind::TownCenter));
    // Tool Age (effect 95): Town_Center1 facet 2.
    let eff = w.techs()[101].effect;
    w.do_effect(P1, eff);
    assert_eq!(w.entity(tc).unwrap().bldg_facet, 2);
    assert_eq!(w.master_building_facet(P1, UnitKind::TownCenter), 2);
    // Bronze Age (96): houses facet 1, for a house already standing and a new one.
    let p = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::Villager).unwrap().pos;
    let old = w.spawn_entity(P1, UnitKind::House, p + glam::Vec2::new(30.0, 30.0), 0, 1.0, (0, 0));
    let eff = w.techs()[102].effect;
    w.do_effect(P1, eff);
    assert_eq!(w.entity(old).unwrap().bldg_facet, 1);
    let new = w.spawn_entity(P1, UnitKind::House, p + glam::Vec2::new(34.0, 30.0), 0, 1.0, (0, 0));
    assert_eq!(w.entity(new).unwrap().bldg_facet, 1);
}
