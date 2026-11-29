//! Line of sight and fog ghosts (`visible.cpp`, `dpl_obj.cpp`).

use aoe_assets::DatFile;
use aoe_core::{EntityId, FogState, GameConfig, MapSize, PlayerId, RevealMode, UnitKind, World};
use glam::Vec2;

const P1: PlayerId = PlayerId::PLAYER1;
const P2: PlayerId = PlayerId::PLAYER2;

fn dat() -> Option<DatFile> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    path.exists().then(|| DatFile::load_file(&path).unwrap())
}

/// Nothing of either player within 26 tiles of the centre.
fn arena(dat: &DatFile, reveal: RevealMode) -> (World, Vec2) {
    let mut cfg = GameConfig::default();
    cfg.seed = 5;
    cfg.map_size = MapSize::Small;
    cfg.reveal_mode = reveal;
    let mut w = World::new(cfg, Some(dat));
    let c = Vec2::new(w.map.width as f32 * 0.5, w.map.height as f32 * 0.5).floor() + Vec2::splat(0.5);
    w.retain_entities(|e| e.pos.distance(c) >= 26.0);
    w.step(&[]);
    (w, c)
}

fn spawn(w: &mut World, owner: PlayerId, kind: UnitKind, p: Vec2) -> EntityId {
    w.spawn_entity(owner, kind, p, 0, 1.0, (p.x as i32, p.y as i32))
}

fn building(w: &mut World, owner: PlayerId, kind: UnitKind, tile: (i32, i32)) -> EntityId {
    let fp = kind.footprint();
    w.map.set_building_footprint(tile, fp, kind, true);
    let pos = Vec2::new(tile.0 as f32 + fp.0 as f32 * 0.5, tile.1 as f32 + fp.1 as f32 * 0.5);
    w.spawn_entity(owner, kind, pos, 0, 1.0, tile)
}

fn teleport(w: &mut World, id: EntityId, p: Vec2) {
    let e = w.entities.iter_mut().find(|e| e.id == id).unwrap();
    e.pos = p;
    e.prev_pos = p;
}

fn at(w: &World, p: PlayerId, c: Vec2, dx: i32, dy: i32) -> FogState {
    w.fog.state_at(p, c.x as i32 + dx, c.y as i32 + dy)
}

/// `NormalLOS[4]` around the villager's tile: (3, 3) is seen, (2, 4) and (4, 2) are not.
#[test]
fn a_villager_sees_the_normal_los_shape_of_its_tile() {
    let Some(dat) = dat() else { return };
    let (mut w, c) = arena(&dat, RevealMode::Normal);
    spawn(&mut w, P1, UnitKind::Villager, c);
    assert_eq!(at(&w, P1, c, 3, 3), FogState::Visible, "seen at once on creation");
    assert_eq!(at(&w, P1, c, 4, 1), FogState::Visible);
    assert_eq!(at(&w, P1, c, 2, 4), FogState::Unexplored);
    assert_eq!(at(&w, P1, c, 4, 2), FogState::Unexplored);
    assert_eq!(at(&w, P1, c, -4, -1), FogState::Visible);
    assert_eq!(at(&w, P1, c, 5, 0), FogState::Unexplored);
}

/// The sight goes with the object: tiles it leaves stay explored, two viewers keep a tile
/// seen until both leave.
#[test]
fn sight_follows_the_unit_and_counts_viewers() {
    let Some(dat) = dat() else { return };
    let (mut w, c) = arena(&dat, RevealMode::Normal);
    let a = spawn(&mut w, P1, UnitKind::Villager, c);
    let b = spawn(&mut w, P1, UnitKind::Villager, c + Vec2::new(1.0, 0.0));
    teleport(&mut w, a, c + Vec2::new(-12.0, 0.0));
    w.step(&[]);
    assert_eq!(at(&w, P1, c, -4, 0), FogState::Explored, "only a saw it");
    assert_eq!(at(&w, P1, c, 0, 0), FogState::Visible, "b still sees it");
    teleport(&mut w, b, c + Vec2::new(12.0, 0.0));
    w.step(&[]);
    assert_eq!(at(&w, P1, c, 0, 0), FogState::Explored);
    assert_eq!(at(&w, P1, c, -12, 0), FogState::Visible);
}

/// An enemy building seen and then out of sight is remembered as a ghost; destroyed out of
/// sight, the ghost stays until the tile is seen again. One built in the fog is unknown.
#[test]
fn enemy_buildings_are_remembered_as_last_seen() {
    let Some(dat) = dat() else { return };
    let (mut w, c) = arena(&dat, RevealMode::Normal);
    let scout = spawn(&mut w, P1, UnitKind::Villager, c);
    let tile = (c.x as i32 + 2, c.y as i32 - 1);
    let house = building(&mut w, P2, UnitKind::House, tile);
    w.step(&[]);
    let o = w.observe(P1);
    assert!(o.visible_enemies.iter().any(|e| e.id == house));
    assert!(o.remembered.is_empty());

    teleport(&mut w, scout, c + Vec2::new(-14.0, 0.0));
    w.step(&[]);
    let o = w.observe(P1);
    assert!(!o.visible_enemies.iter().any(|e| e.id == house), "not seen in the fog");
    assert!(o.remembered.iter().any(|e| e.id == house), "remembered");

    // A second house where player 1 has explored but does not see: never known.
    let other = building(&mut w, P2, UnitKind::House, (c.x as i32 - 2, c.y as i32 + 2));
    w.step(&[]);
    let o = w.observe(P1);
    assert!(!o.visible_enemies.iter().chain(&o.remembered).any(|e| e.id == other));

    w.entities.iter_mut().find(|e| e.id == house).unwrap().state = aoe_core::EntityState::Dying;
    for _ in 0..30 {
        w.step(&[]);
    }
    assert!(w.entity(house).is_none(), "destroyed");
    assert!(w.observe(P1).remembered.iter().any(|e| e.id == house), "ghost stays");

    teleport(&mut w, scout, c);
    w.step(&[]);
    assert!(w.observe(P1).remembered.is_empty(), "seen again: gone");
}

/// `update_mutual_allies`: allies share sight only with allied line of sight (Writing).
#[test]
fn allies_share_sight_with_writing() {
    let Some(dat) = dat() else { return };
    let mut cfg = GameConfig::default();
    cfg.seed = 5;
    cfg.map_size = MapSize::Small;
    let mut third = cfg.players[1].clone();
    third.team = 3;
    cfg.players.push(third);
    cfg.players[1].team = cfg.players[0].team;
    let mut w = World::new(cfg, Some(&dat));
    let c = Vec2::new(w.map.width as f32 * 0.5, w.map.height as f32 * 0.5).floor() + Vec2::splat(0.5);
    w.retain_entities(|e| e.pos.distance(c) >= 26.0);
    w.step(&[]);
    spawn(&mut w, P2, UnitKind::Villager, c);
    w.step(&[]);
    assert_eq!(at(&w, P1, c, 0, 0), FogState::Unexplored);
    w.tech[1].attributes[50] = 1.0;
    w.step(&[]);
    assert_eq!(at(&w, P1, c, 0, 0), FogState::Visible);
    assert_eq!(at(&w, P2, c + Vec2::new(-30.0, 0.0), 0, 0), FogState::Unexplored, "one way");
}

/// `remove_visible_resource`: a gold mine used up where player 1 has explored but does not
/// see leaves a ghost; seen in the fog before that, it was shown as it is (`fog_flag` 1).
#[test]
fn a_mine_used_up_out_of_sight_is_remembered() {
    let Some(dat) = dat() else { return };
    let (mut w, c) = arena(&dat, RevealMode::Normal);
    let scout = spawn(&mut w, P1, UnitKind::Villager, c);
    let mine = w.spawn_entity(PlayerId::GAIA, UnitKind::GoldMine, c + Vec2::new(2.0, 0.0), 0, 1.0, (c.x as i32 + 2, c.y as i32));
    teleport(&mut w, scout, c + Vec2::new(-14.0, 0.0));
    w.step(&[]);
    let o = w.observe(P1);
    assert!(o.known_resources.iter().any(|e| e.id == mine), "fog_flag 1: shown in the fog");
    w.entities.iter_mut().find(|e| e.id == mine).unwrap().state = aoe_core::EntityState::Dying;
    w.step(&[]);
    assert!(w.entity(mine).is_none());
    let o = w.observe(P1);
    assert!(o.remembered.iter().any(|e| e.id == mine && e.kind == UnitKind::GoldMine));
}

fn three_players(dat: &DatFile, reveal: RevealMode) -> World {
    let mut cfg = GameConfig::default();
    cfg.seed = 5;
    cfg.map_size = MapSize::Small;
    cfg.reveal_mode = reveal;
    let mut third = cfg.players[1].clone();
    third.team = 3;
    cfg.players.push(third);
    cfg.players[1].team = cfg.players[0].team;
    World::new(cfg, Some(dat))
}

/// `TRIBE_Player::random_start`: allies start with each other's town center area explored,
/// and the flare there makes them remember the town center (a fog ghost). The enemy gets
/// nothing.
#[test]
fn allies_start_knowing_where_each_other_lives() {
    let Some(dat) = dat() else { return };
    let mut w = three_players(&dat, RevealMode::Normal);
    let tc = |w: &World, p: u8| {
        w.entities.iter().find(|e| e.owner == PlayerId(p) && e.kind == UnitKind::TownCenter).map(|e| (e.id, e.pos)).unwrap()
    };
    let (tc2, p2) = tc(&w, 2);
    let (tc3, p3) = tc(&w, 3);
    assert_eq!(w.fog.state_at(P1, p2.x as i32 + 5, p2.y as i32), FogState::Explored, "ally TC area explored");
    assert_eq!(w.fog.state_at(P1, p3.x as i32, p3.y as i32), FogState::Unexplored, "enemy");
    for _ in 0..3 {
        w.step(&[]);
    }
    let o = w.observe(P1);
    assert!(o.remembered.iter().any(|e| e.id == tc2), "ally TC remembered");
    assert!(!o.remembered.iter().chain(&o.visible_enemies).any(|e| e.id == tc3));
}

/// With Writing the ally's explored area is shared too (`mutualExploredMask`).
#[test]
fn writing_shares_explored_tiles() {
    let Some(dat) = dat() else { return };
    let mut w = three_players(&dat, RevealMode::Normal);
    let c = Vec2::new(w.map.width as f32 * 0.5, w.map.height as f32 * 0.5).floor() + Vec2::splat(0.5);
    w.retain_entities(|e| e.pos.distance(c) >= 26.0);
    let v = spawn(&mut w, P2, UnitKind::Villager, c);
    w.step(&[]);
    teleport(&mut w, v, c + Vec2::new(-14.0, 0.0));
    w.step(&[]);
    assert_eq!(at(&w, P1, c, 0, 0), FogState::Unexplored);
    w.tech[1].attributes[50] = 1.0;
    w.step(&[]);
    assert_eq!(at(&w, P1, c, 0, 0), FogState::Explored, "the ally explored it");
}

/// `TRIBE_Combat_Object::attack`: an archer starting an attack gives the target's owner a
/// flare, a glimpse of where the archer stands.
#[test]
fn an_archer_starting_an_attack_is_glimpsed_by_the_target() {
    let Some(dat) = dat() else { return };
    let (mut w, c) = arena(&dat, RevealMode::Normal);
    let v = spawn(&mut w, P2, UnitKind::Villager, c);
    let b = spawn(&mut w, P1, UnitKind::Bowman, c + Vec2::new(9.0, 0.0));
    w.step(&[]);
    assert_eq!(at(&w, P2, c, 9, 0), FogState::Unexplored);
    w.step(&[(P1, aoe_core::Command::AttackUnit { units: vec![b], target: v })]);
    assert_ne!(at(&w, P2, c, 9, 0), FogState::Unexplored, "the flare showed it");
}
