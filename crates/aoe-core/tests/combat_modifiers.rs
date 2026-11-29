//! `TRIBE_Combat_Object::calc_attack_modifier` (height) and `calculateDamage` terrain.

use aoe_assets::DatFile;
use aoe_core::{Command, GameConfig, MapSize, PlayerId, RevealMode, UnitKind, World};
use glam::Vec2;

const P1: PlayerId = PlayerId::PLAYER1;
const P2: PlayerId = PlayerId::PLAYER2;

fn dat() -> Option<DatFile> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default())
        .join("AOE1/data2/empires.dat");
    path.exists().then(|| DatFile::load_file(&path).unwrap())
}

/// A flat open patch at the map centre; `raise` sets the tile height of a square
/// (centre, half size) to 2.
fn arena(dat: &DatFile, raise: Option<(Vec2, i32)>) -> (World, Vec2) {
    let mut cfg = GameConfig::default();
    cfg.seed = 3;
    cfg.map_size = MapSize::Small;
    cfg.reveal_mode = RevealMode::AllVisible;
    let mut w = World::new(cfg, Some(dat));
    let c = Vec2::new(w.map.width as f32 * 0.5, w.map.height as f32 * 0.5);
    for e in w.entities.iter_mut() {
        if e.pos.distance(c) < 16.0 {
            e.pos = Vec2::new(1.0, 1.0);
        }
    }
    let wd = w.map.width as i32;
    for y in (c.y as i32 - 12)..(c.y as i32 + 12) {
        for x in (c.x as i32 - 12)..(c.x as i32 + 12) {
            let i = (y * wd + x) as usize;
            w.map.tile_height[i] = 0;
            w.map.dat_terrain[i] = 0;
            w.map.blocked[i] = false;
        }
    }
    if let Some((p, r)) = raise {
        for y in (p.y as i32 - r)..=(p.y as i32 + r) {
            for x in (p.x as i32 - r)..=(p.x as i32 + r) {
                w.map.tile_height[(y * wd + x) as usize] = 2;
            }
        }
    }
    w.map.refresh_tile_types();
    (w, c)
}

/// HP the target loses on the first hit.
fn first_hit(w: &mut World, attacker: UnitKind, a: Vec2, t: Vec2, target: UnitKind) -> f32 {
    let u = w.spawn_entity(P1, attacker, a, 0, 1.0, (a.x as i32, a.y as i32));
    let v = w.spawn_entity(P2, target, t, 0, 1.0, (t.x as i32, t.y as i32));
    let hp0 = w.entity(v).unwrap().hp;
    w.step(&[(P1, Command::AttackUnit { units: vec![u], target: v })]);
    for _ in 0..30 * 20 {
        w.step(&[]);
        let hp = w.entity(v).map_or(0.0, |e| e.hp);
        if hp < hp0 {
            return hp0 - hp;
        }
    }
    panic!("no hit");
}

#[test]
fn a_bowman_on_high_ground_does_half_again() {
    let Some(dat) = dat() else { return };
    let (mut w, c) = arena(&dat, None);
    let flat = first_hit(&mut w, UnitKind::Bowman, c - Vec2::new(3.0, 0.0), c + Vec2::new(0.5, 0.5), UnitKind::Hoplite);
    let a = c - Vec2::new(3.0, 0.0);
    let (mut w, c) = arena(&dat, Some((a, 1)));
    assert!(w.map.object_z(a) > w.map.object_z(c + Vec2::new(0.5, 0.5)));
    let high = first_hit(&mut w, UnitKind::Bowman, a, c + Vec2::new(0.5, 0.5), UnitKind::Hoplite);
    // Bowman 3 pierce vs Hoplite: each weapon part × 1.5 (at least 1 HP a hit).
    assert!(high > flat, "flat {flat} high {high}");
    assert!((high - (flat * 1.5).max(1.0)).abs() < 0.01 || flat <= 1.0, "flat {flat} high {high}");
    // Lower than the target: a missile unit gets no penalty.
    let t = c + Vec2::new(0.5, 0.5);
    let (mut w, c) = arena(&dat, Some((t, 1)));
    let low = first_hit(&mut w, UnitKind::Bowman, c - Vec2::new(3.0, 0.0), t, UnitKind::Hoplite);
    assert_eq!(low, flat);
}

#[test]
fn a_melee_unit_striking_uphill_does_two_thirds() {
    let Some(dat) = dat() else { return };
    let (mut w, c) = arena(&dat, None);
    let t = c + Vec2::new(0.5, 0.5);
    let flat = first_hit(&mut w, UnitKind::Axeman, t - Vec2::new(1.2, 0.0), t, UnitKind::Villager);
    let (mut w, _) = arena(&dat, Some((t, 0)));
    let a = t - Vec2::new(4.0, 0.0);
    let up = first_hit(&mut w, UnitKind::Axeman, a, t, UnitKind::Villager);
    assert!((up - flat * 0.6666).abs() < 0.01, "flat {flat} uphill {up}");
}

/// `RGE_Action_Attack::ready_to_attack`: a player's unit on a tile the attacker's player
/// does not see (and whose master's `fog_flag` is 0) fails the attack (state 13).
#[test]
fn a_target_out_of_sight_is_not_shot() {
    let Some(dat) = dat() else { return };
    for (los, shot_expected) in [(1.0f32, false), (7.0, true)] {
        let mut cfg = GameConfig::default();
        cfg.seed = 3;
        cfg.map_size = MapSize::Small;
        let mut w = World::new(cfg, Some(&dat));
        let c = Vec2::new(w.map.width as f32 * 0.5, w.map.height as f32 * 0.5);
        for e in w.entities.iter_mut() {
            if e.pos.distance(c) < 16.0 {
                e.pos = Vec2::new(1.0, 1.0);
            }
        }
        // A short-sighted bowman: range 5, line of sight `los`.
        let id = UnitKind::Bowman.dat_id();
        w.tech[P1.0 as usize].masters.get_mut(&id).unwrap().los = los;
        w.do_effect(P1, i16::MAX); // rebuild the player's stats from its masters
        let a = c - Vec2::new(4.0, 0.0);
        let b = w.spawn_entity(P1, UnitKind::Bowman, a, 0, 1.0, (a.x as i32, a.y as i32));
        let v = w.spawn_entity(P2, UnitKind::Hoplite, c, 0, 1.0, (c.x as i32, c.y as i32));
        let hp0 = w.entity(v).unwrap().hp;
        w.step(&[(P1, Command::AttackUnit { units: vec![b], target: v })]);
        // 1.5 s: the arrow flies, the slow hoplite has not come into sight yet.
        for _ in 0..45 {
            w.step(&[]);
        }
        let shot = w.entity(v).map_or(true, |e| e.hp < hp0);
        assert_eq!(shot, shot_expected, "los {los}");
        if !shot_expected {
            assert!(matches!(w.entity(b).unwrap().state, aoe_core::EntityState::Idle));
        }
    }
}

/// `TRIBE_Player::update`: once a second, a player with no ACTIVE object other than walls,
/// artifacts, dead objects (and boats, flags) loses. A foundation does not keep it in the
/// game; a finished farm does.
#[test]
fn only_active_objects_other_than_walls_keep_a_player_in_the_game() {
    let Some(dat) = dat() else { return };
    for (kind, progress, survives) in [
        (UnitKind::House, 0.0f32, false),
        (UnitKind::Farm, 1.0, true),
        (UnitKind::Wall, 1.0, false),
        (UnitKind::House, 1.0, true),
    ] {
        let mut cfg = GameConfig::default();
        cfg.seed = 3;
        cfg.map_size = MapSize::Small;
        let mut w = World::new(cfg, Some(&dat));
        // Hand all of player 2's objects to player 1, then give it one object.
        for e in w.entities.iter_mut() {
            if e.owner == P2 {
                e.owner = P1;
            }
        }
        let c = Vec2::new(w.map.width as f32 * 0.5, w.map.height as f32 * 0.5);
        let fp = kind.footprint();
        let tile = (c.x as i32, c.y as i32);
        let pos = Vec2::new(tile.0 as f32 + fp.0 as f32 * 0.5, tile.1 as f32 + fp.1 as f32 * 0.5);
        w.map.set_building_footprint(tile, fp, kind, true);
        w.spawn_entity(P2, kind, pos, 0, progress, tile);
        for _ in 0..30 * 3 {
            w.step(&[]);
        }
        assert_eq!(!w.players[2].defeated, survives, "{kind:?} at {progress}");
        assert_eq!(w.winner.is_none(), survives, "{kind:?} at {progress}");
    }
}
