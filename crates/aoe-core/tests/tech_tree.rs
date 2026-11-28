//! DAT tech tree (`TRIBE_Player_Tech`): prerequisites, building techs, research, upgrades.

use aoe_assets::DatFile;
use aoe_core::{Age, Command, GameConfig, MapSize, PlayerId, UnitKind, World};

const P1: PlayerId = PlayerId::PLAYER1;

fn dat() -> Option<DatFile> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default())
        .join("AOE1/data2/empires.dat");
    path.exists().then(|| DatFile::load_file(&path).unwrap())
}

fn world(dat: &DatFile) -> World {
    let mut cfg = GameConfig::default();
    cfg.seed = 7;
    cfg.map_size = MapSize::Small;
    let mut w = World::new(cfg, Some(dat));
    let r = &mut w.player_mut(P1).resources;
    r.food = 20_000.0;
    r.wood = 20_000.0;
    r.gold = 20_000.0;
    r.stone = 20_000.0;
    w
}

/// Places a finished building of `kind` near the player's start.
fn add_building(w: &mut World, kind: UnitKind) -> aoe_core::EntityId {
    let tile = w.find_build_spot_near(P1, kind, w.p1_spawn, 4, 30).expect("spot");
    let fp = kind.footprint();
    let c = glam::Vec2::new(tile.0 as f32 + fp.0 as f32 * 0.5, tile.1 as f32 + fp.1 as f32 * 0.5);
    w.map.set_building_footprint(tile, fp, kind, true);
    w.spawn_entity(P1, kind, c, 0, 1.0, tile)
}

fn research(w: &mut World, building: aoe_core::EntityId, tech: u16) {
    assert_eq!(w.research_blocker(P1, building, tech as usize), None, "tech {tech}");
    w.step(&[(P1, Command::Research { building, tech })]);
    for _ in 0..20_000 {
        if w.tech_state(P1, tech as usize) == 3 {
            return;
        }
        w.step(&[]);
    }
    panic!("tech {tech} never finished");
}

#[test]
fn start_of_game_state() {
    let Some(dat) = dat() else { return };
    let w = world(&dat);
    // Stone Age (100) and the TC techs (105, 88-91) are done at start.
    for t in [100, 105, 88, 89, 91] {
        assert_eq!(w.tech_state(P1, t), 3, "tech {t}");
    }
    assert_eq!(w.player(P1).age, Age::Stone);
    assert!(w.is_unlocked(P1, UnitKind::House));
    assert!(w.is_unlocked(P1, UnitKind::Barracks));
    assert!(!w.is_unlocked(P1, UnitKind::Clubman), "needs a Barracks");
    assert!(!w.is_unlocked(P1, UnitKind::Market), "needs Granary + Tool Age");
    assert!(!w.is_unlocked(P1, UnitKind::WatchTower), "researched at the Granary");
    assert!(!w.is_unlocked(P1, UnitKind::TownCenter), "needs a Government Center");
}

#[test]
fn buildings_and_ages_open_the_tree() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat);
    let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().id;
    let bar = add_building(&mut w, UnitKind::Barracks);
    assert!(w.is_unlocked(P1, UnitKind::Clubman), "62 Barracks enables the clubman");
    assert_eq!(w.trainable_at(P1, UnitKind::Barracks), vec![UnitKind::Clubman]);
    assert!(w.can_advance_age(P1).is_err(), "Tool Age needs 2 of dock/granary/pit/barracks");
    let gran = add_building(&mut w, UnitKind::Granary);
    assert!(w.can_advance_age(P1).is_ok());
    w.step(&[(P1, Command::AdvanceAge { town_center: tc })]);
    while w.player(P1).age < Age::Tool {
        w.step(&[]);
    }
    assert!(w.is_unlocked(P1, UnitKind::Market), "94 Granary + Tool Age");
    assert!(w.is_unlocked(P1, UnitKind::ArcheryRange), "95 Barracks + Tool Age");
    assert!(w.is_unlocked(P1, UnitKind::Stable), "97 Barracks + Tool Age");
    assert!(w.is_unlocked(P1, UnitKind::Slinger), "123 Tool Age");
    assert!(!w.is_unlocked(P1, UnitKind::Farm), "26 needs a Market");
    let _m = add_building(&mut w, UnitKind::Market);
    assert!(w.is_unlocked(P1, UnitKind::Farm));
    // Watch Tower is researched at the Granary (16).
    assert!(!w.is_unlocked(P1, UnitKind::WatchTower));
    research(&mut w, gran, 16);
    assert!(w.is_unlocked(P1, UnitKind::WatchTower));
    // Axe (63) turns the clubman master into the axeman.
    let club_hp = w.stats_for(P1).get(UnitKind::Clubman).max_hp;
    research(&mut w, bar, 63);
    let axe_hp = w.stats_for(P1).get(UnitKind::Clubman).max_hp;
    assert!(axe_hp > club_hp, "clubman {club_hp} -> axeman {axe_hp}");
}

#[test]
fn iron_age_unit_upgrades() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat);
    let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().id;
    for k in [UnitKind::Barracks, UnitKind::Granary] {
        add_building(&mut w, k);
    }
    let age_up = |w: &mut World, to: Age| {
        w.step(&[(P1, Command::AdvanceAge { town_center: tc })]);
        for _ in 0..20_000 {
            if w.player(P1).age >= to {
                return;
            }
            w.step(&[]);
        }
        panic!("never reached {to:?}: {:?}", w.can_advance_age(P1));
    };
    age_up(&mut w, Age::Tool);
    for k in [UnitKind::Market, UnitKind::ArcheryRange, UnitKind::Stable] {
        add_building(&mut w, k);
    }
    age_up(&mut w, Age::Bronze);
    for k in [UnitKind::GovernmentCenter, UnitKind::Academy, UnitKind::SiegeWorkshop] {
        assert!(w.is_unlocked(P1, k), "{k:?}");
    }
    let gov = add_building(&mut w, UnitKind::GovernmentCenter);
    let _acad = add_building(&mut w, UnitKind::Academy);
    let siege = add_building(&mut w, UnitKind::SiegeWorkshop);
    assert!(w.is_unlocked(P1, UnitKind::TownCenter), "115 Government Center");
    assert!(w.is_unlocked(P1, UnitKind::StoneThrower), "53 Siege Workshop");
    // Iron Age needs 2 of temple / government / siege workshop / academy.
    age_up(&mut w, Age::Iron);
    assert!(w.is_unlocked(P1, UnitKind::Ballista), "58 Siege Workshop + Iron");
    assert!(w.is_unlocked(P1, UnitKind::Hoplite));
    // Helepolis (27) needs Ballista (58), Craftmanship (110) and Iron Age.
    assert_ne!(w.tech_state(P1, 27), 1);
    let market = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::Market).unwrap().id;
    research(&mut w, market, 107); // Wood Working
    research(&mut w, market, 32); // Artisanship
    research(&mut w, market, 110); // Craftmanship
    let _ = gov;
    let range = w.stats_for(P1).get(UnitKind::Ballista).range;
    research(&mut w, siege, 27);
    assert!(w.stats_for(P1).get(UnitKind::Ballista).range > range, "Helepolis outranges the ballista");
}

#[test]
fn stone_thrower_blast_hits_every_unit_around_the_impact() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat);
    let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().pos;
    let at = tc + glam::Vec2::new(12.0, 0.0);
    let thrower = w.spawn_entity(P1, UnitKind::StoneThrower, at, 0, 1.0, (at.x as i32, at.y as i32));
    let target_pos = at + glam::Vec2::new(6.0, 0.0);
    let mut victims = Vec::new();
    for dy in [-0.6f32, 0.0, 0.6] {
        let p = target_pos + glam::Vec2::new(0.0, dy);
        victims.push(w.spawn_entity(PlayerId::PLAYER2, UnitKind::Clubman, p, 0, 1.0, (p.x as i32, p.y as i32)));
    }
    let far = target_pos + glam::Vec2::new(0.0, 3.0);
    let far_id = w.spawn_entity(PlayerId::PLAYER2, UnitKind::Clubman, far, 0, 1.0, (far.x as i32, far.y as i32));
    w.step(&[(P1, Command::AttackUnit { units: vec![thrower], target: victims[1] })]);
    for _ in 0..200 {
        w.step(&[]);
        if victims.iter().all(|&v| w.entity(v).is_none_or(|e| e.hp < e.max_hp)) {
            break;
        }
    }
    for v in &victims {
        let e = w.entity(*v).unwrap();
        assert!(e.hp < e.max_hp, "splash hits {v:?}");
    }
    let f = w.entity(far_id).unwrap();
    assert_eq!(f.hp, f.max_hp, "3 tiles away is outside the 0.5 blast");
}

#[test]
fn siege_does_not_fire_inside_minimum_range() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat);
    let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().pos;
    let at = tc + glam::Vec2::new(12.0, 0.0);
    let thrower = w.spawn_entity(P1, UnitKind::StoneThrower, at, 0, 1.0, (at.x as i32, at.y as i32));
    let p = at + glam::Vec2::new(1.2, 0.0);
    let enemy = w.spawn_entity(PlayerId::PLAYER2, UnitKind::Clubman, p, 0, 1.0, (p.x as i32, p.y as i32));
    let i = w.entity_index(enemy).unwrap();
    w.entities[i].state = aoe_core::EntityState::Idle;
    w.step(&[(P1, Command::AttackUnit { units: vec![thrower], target: enemy })]);
    for _ in 0..150 {
        w.step(&[]);
        let i = w.entity_index(enemy).unwrap();
        w.entities[i].pos = p;
    }
    let e = w.entity(enemy).unwrap();
    assert_eq!(e.hp, e.max_hp, "min range 2");
}
