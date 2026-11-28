//! Civ bonuses and age techs come from DAT effects (skipped without the RoR DAT).

use aoe_assets::DatFile;
use aoe_core::{
    Age, CivChoice, CivId, Command, EntityId, GameConfig, PlayerId, PlayerSlot, UnitKind, World,
};
use glam::Vec2;

fn dat() -> Option<DatFile> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default())
        .join("AOE1/data2/empires.dat");
    path.exists().then(|| DatFile::load_file(&path).unwrap())
}

fn world(dat: &DatFile, p1: CivId, p2: CivId) -> World {
    let mut cfg = GameConfig::default();
    cfg.seed = 7;
    cfg.players = vec![
        PlayerSlot { is_human: true, civ: CivChoice::Fixed(p1), color_idx: 0, team: 1 },
        PlayerSlot { is_human: false, civ: CivChoice::Fixed(p2), color_idx: 1, team: 2 },
    ];
    World::new(cfg, Some(dat))
}

fn open_tile(w: &World, near: Vec2) -> Vec2 {
    for r in 0..30i32 {
        for dy in -r..=r {
            for dx in -r..=r {
                let (x, y) = (near.x as i32 + dx, near.y as i32 + dy);
                if (-2..=2).all(|a| (-2..=2).all(|b| w.map.is_walkable(x + a, y + b)))
                    && !w.map.building_occupied[(y as usize) * w.map.width + x as usize]
                {
                    return Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                }
            }
        }
    }
    panic!("no open tile");
}

fn spawn(w: &mut World, owner: PlayerId, kind: UnitKind, pos: Vec2) -> EntityId {
    w.spawn_entity(owner, kind, pos, 0, 1.0, (pos.x as i32, pos.y as i32))
}

#[test]
fn civ_stats_follow_the_civ_effect() {
    let Some(dat) = dat() else { return };
    let w = world(&dat, CivId::Assyrian, CivId::Sumerian);
    let (a, s) = (w.stats_for(PlayerId::PLAYER1), w.stats_for(PlayerId::PLAYER2));
    // Assyrian: class Civilian speed += 0.2; archers reload = 1.1.
    assert!((a.get(UnitKind::Villager).speed - 1.3).abs() < 1e-5);
    assert!((a.get(UnitKind::Bowman).reload_time - 1.1).abs() < 1e-5);
    assert!((s.get(UnitKind::Villager).speed - 1.1).abs() < 1e-5);
    // Sumerian: villagers +15 HP, farms 250 + 250 food.
    assert_eq!(s.get(UnitKind::Villager).max_hp, 40.0);
    assert_eq!(s.work.farm_food, 500.0);
    assert_eq!(a.work.farm_food, 250.0);
    // Base DAT gather rates (Assyrian has no gather bonus).
    assert!((a.work.wood.rate - 0.55).abs() < 1e-5);
    assert!((a.work.forage.rate - 0.45).abs() < 1e-5);
    // Live villagers spawned at game start have the civ HP.
    let vil = w
        .entities
        .iter()
        .find(|e| e.owner == PlayerId::PLAYER2 && e.kind == UnitKind::Villager)
        .unwrap();
    assert_eq!(vil.max_hp, 40.0);

    let w = world(&dat, CivId::Shang, CivId::Phoenician);
    assert_eq!(w.unit_cost(PlayerId::PLAYER1, UnitKind::Villager).food, 35.0);
    assert_eq!(w.unit_cost(PlayerId::PLAYER2, UnitKind::Villager).food, 50.0);
    // Phoenician lumberjacks: work_rate 0.55 + 0.2, carry 10 + 3.
    let wood = w.stats_for(PlayerId::PLAYER2).work.wood;
    assert!((wood.rate - 0.75).abs() < 1e-5 && wood.capacity == 13.0, "{wood:?}");
}

/// Bowman 3 pierce vs Clubman pierce armor 0: 3 per hit; Hittite archers +1.
#[test]
fn damage_uses_weapon_and_armor_classes() {
    let Some(dat) = dat() else { return };
    for (civ, expect) in [(CivId::Egyptian, 3.0), (CivId::Hittite, 4.0)] {
        let mut w = world(&dat, civ, CivId::Egyptian);
        let c = open_tile(&w, (w.p1_spawn + w.p2_spawn) * 0.5);
        let victim = spawn(&mut w, PlayerId::PLAYER2, UnitKind::Clubman, c);
        let archer = spawn(&mut w, PlayerId::PLAYER1, UnitKind::Bowman, c + Vec2::new(3.0, 0.0));
        w.step(&[(PlayerId::PLAYER1, Command::AttackUnit { units: vec![archer], target: victim })]);
        let hp0 = w.entity(victim).unwrap().hp;
        let mut hit = None;
        for _ in 0..300 {
            w.step(&[]);
            let hp = w.entity(victim).unwrap().hp;
            if hp < hp0 {
                hit = Some(hp0 - hp);
                break;
            }
        }
        assert_eq!(hit, Some(expect), "{civ:?}");
    }
}

#[test]
fn tool_age_uses_dat_tech_cost_time_and_effect() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat, CivId::Egyptian, CivId::Greek);
    let p = PlayerId::PLAYER1;
    let (cost, secs) = w.age_advance_cost(p).unwrap();
    assert_eq!((cost.food, secs), (500.0, 120.0));
    assert_eq!(w.stats_for(p).get(UnitKind::Scout).los, 8.0);

    // Meet the building requirement and research it.
    for kind in [UnitKind::Barracks, UnitKind::Granary] {
        let pos = open_tile(&w, w.p1_spawn + Vec2::new(8.0, 8.0));
        let fp = kind.footprint();
        let tile = ((pos.x - fp.0 as f32 * 0.5).round() as i32, (pos.y - fp.1 as f32 * 0.5).round() as i32);
        w.map.set_building_footprint(tile, fp, kind, true);
        w.spawn_entity(p, kind, pos, 0, 1.0, tile);
    }
    w.player_mut(p).resources.food = 600.0;
    let tc = w
        .entities
        .iter()
        .find(|e| e.owner == p && e.kind == UnitKind::TownCenter)
        .unwrap()
        .id;
    w.step(&[(p, Command::AdvanceAge { town_center: tc })]);
    assert_eq!(w.player(p).resources.food, 100.0);
    let steps_needed = (120.0 / w.step_seconds()).ceil() as usize;
    for _ in 0..steps_needed - 30 {
        w.step(&[]);
    }
    assert_eq!(w.player(p).age, Age::Stone, "must not finish before 120 s");
    for _ in 0..60 {
        w.step(&[]);
    }
    assert_eq!(w.player(p).age, Age::Tool);
    // Tool Age effect: Scout LOS += 2.
    assert_eq!(w.stats_for(p).get(UnitKind::Scout).los, 10.0);
    assert_eq!(w.stats_for(PlayerId::PLAYER2).get(UnitKind::Scout).los, 8.0);
}
