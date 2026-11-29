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
    // Towards the map centre, so the shot stays on the map.
    let sx = if tc.x > w.map.width as f32 * 0.5 { -1.0 } else { 1.0 };
    let at = tc + glam::Vec2::new(12.0 * sx, 0.0);
    let thrower = w.spawn_entity(P1, UnitKind::StoneThrower, at, 0, 1.0, (at.x as i32, at.y as i32));
    let target_pos = at + glam::Vec2::new(6.0 * sx, 0.0);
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
    // Towards the map centre, so the shot stays on the map.
    let sx = if tc.x > w.map.width as f32 * 0.5 { -1.0 } else { 1.0 };
    let at = tc + glam::Vec2::new(12.0 * sx, 0.0);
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

#[test]
fn locked_items_explain_what_is_missing() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat);
    let r = w.advance_age_reasons(P1);
    eprintln!("tool age: {r:?}");
    assert!(r.iter().any(|s| s.contains("2 more of") && s.contains("Granary")), "{r:?}");
    eprintln!("market: {:?}", w.unlock_reasons(P1, UnitKind::Market));
    eprintln!("tower: {:?}", w.unlock_reasons(P1, UnitKind::WatchTower));
    eprintln!("town center: {:?}", w.unlock_reasons(P1, UnitKind::TownCenter));
    assert_eq!(w.unlock_reasons(P1, UnitKind::Clubman), vec!["build a Barracks".to_string()]);
    assert_eq!(w.unlock_reasons(P1, UnitKind::TownCenter), vec!["build a Government Center".to_string()]);
    add_building(&mut w, UnitKind::Granary);
    let r = w.advance_age_reasons(P1);
    eprintln!("tool age after granary: {r:?}");
    assert!(r.iter().any(|s| s.contains("1 more of")), "{r:?}");
    w.player_mut(P1).resources.food = 100.0;
    add_building(&mut w, UnitKind::Barracks);
    let r = w.advance_age_reasons(P1);
    eprintln!("tool age, 100 food: {r:?}");
    assert_eq!(r, vec!["need 400 more food".to_string()]);
}

#[test]
fn trained_units_appear_beside_the_building_and_stay() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat);
    let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().clone();
    let before: Vec<_> = w.entities.iter().map(|e| e.id).collect();
    for _ in 0..3 {
        w.step(&[(P1, Command::Train { building: tc.id, kind: UnitKind::Villager })]);
    }
    for _ in 0..20 * 100 {
        w.step(&[]);
    }
    let new: Vec<_> = w.entities.iter().filter(|e| e.kind == UnitKind::Villager && !before.contains(&e.id)).cloned().collect();
    assert!(!new.is_empty(), "pop cap 4 lets one more villager in");
    for v in &new {
        let (dx, dy) = ((v.pos.x - tc.pos.x).abs(), (v.pos.y - tc.pos.y).abs());
        eprintln!("villager at {:?} (tc {:?}) state {:?}", v.pos, tc.pos, v.state);
        assert!(dx <= 2.0 && dy <= 2.0, "on the first ring around the 3x3 TC");
        assert!(v.is_idle(), "no gather point in AoE1");
    }
}

/// A spot towards the map centre from P1's Town Center.
fn open_spot(w: &World, dist: f32) -> (glam::Vec2, f32) {
    let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().pos;
    let sx = if tc.x > w.map.width as f32 * 0.5 { -1.0 } else { 1.0 };
    (tc + glam::Vec2::new(dist * sx, 0.0), sx)
}

#[test]
fn attack_ground_keeps_firing_stones_at_the_spot() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat);
    let (at, sx) = open_spot(&w, 12.0);
    let thrower = w.spawn_entity(P1, UnitKind::StoneThrower, at, 0, 1.0, (at.x as i32, at.y as i32));
    let spot = at + glam::Vec2::new(7.0 * sx, 0.0);
    w.step(&[(P1, Command::AttackGround { units: vec![thrower], target: spot })]);
    let mut ids = std::collections::HashSet::new();
    let mut landed_near = false;
    for _ in 0..30 * 20 {
        for pr in &w.projectiles {
            assert_eq!(pr.target_entity, None);
            assert_eq!(pr.speed, 2.7, "stone flies at the missile master's speed");
            ids.insert(pr.id);
        }
        let before: Vec<_> = w.projectiles.iter().map(|p| (p.id, p.pos, p.z)).collect();
        w.step(&[]);
        for (id, pos, z) in before {
            if !w.projectiles.iter().any(|p| p.id == id) && z < 1.0 && pos.distance(spot) < 0.6 {
                landed_near = true;
            }
        }
    }
    assert!(ids.len() >= 3, "keeps firing at the ground: {} stones", ids.len());
    assert!(landed_near, "stones land on the spot");
    assert!(matches!(w.entity(thrower).unwrap().state, aoe_core::EntityState::AttackGround { .. }));
}

#[test]
fn an_arrow_misses_a_target_that_moved_away() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat);
    let (at, sx) = open_spot(&w, 12.0);
    let archer = w.spawn_entity(P1, UnitKind::Bowman, at, 0, 1.0, (at.x as i32, at.y as i32));
    let tp = at + glam::Vec2::new(4.0 * sx, 0.0);
    let victim = w.spawn_entity(PlayerId::PLAYER2, UnitKind::Clubman, tp, 0, 1.0, (tp.x as i32, tp.y as i32));
    w.step(&[(P1, Command::AttackUnit { units: vec![archer], target: victim })]);
    for _ in 0..300 {
        w.step(&[]);
        if !w.projectiles.is_empty() {
            break;
        }
    }
    assert_eq!(w.projectiles.len(), 1, "archer fired");
    // The flight direction is fixed at launch: a target 3 tiles aside is not hit.
    let vi = w.entities.iter().position(|e| e.id == victim).unwrap();
    w.entities[vi].pos.y += 3.0;
    w.entities[vi].prev_pos = w.entities[vi].pos;
    let hp = w.entities[vi].hp;
    let pid = w.projectiles[0].id;
    while w.projectiles.iter().any(|p| p.id == pid) {
        w.step(&[]);
    }
    assert_eq!(w.entity(victim).unwrap().hp, hp, "the arrow flew past");
}

#[test]
fn ballista_and_archer_hit_a_standing_target() {
    let Some(dat) = dat() else { return };
    for kind in [UnitKind::Ballista, UnitKind::Bowman, UnitKind::StoneThrower] {
        let mut w = world(&dat);
        let (at, sx) = open_spot(&w, 12.0);
        let shooter = w.spawn_entity(P1, kind, at, 0, 1.0, (at.x as i32, at.y as i32));
        let tp = at + glam::Vec2::new(5.0 * sx, 0.0);
        let house = w.spawn_entity(PlayerId::PLAYER2, UnitKind::House, tp, 0, 1.0, (tp.x as i32 - 1, tp.y as i32 - 1));
        w.step(&[(P1, Command::AttackUnit { units: vec![shooter], target: house })]);
        let hp0 = w.entity(house).unwrap().hp;
        let mut fired = 0;
        let mut seen = std::collections::HashSet::new();
        for _ in 0..30 * 12 {
            w.step(&[]);
            for p in &w.projectiles {
                if seen.insert(p.id) {
                    fired += 1;
                }
            }
        }
        let hp = w.entity(house).map_or(0.0, |e| e.hp);
        assert!(fired >= 2 || hp <= 0.0, "{kind:?} fired {fired}, hp {hp}");
        assert!(hp < hp0, "{kind:?} hits a house: {hp0} -> {hp}");
    }
}

#[test]
fn the_arrow_leaves_at_the_fire_frame() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat);
    let (at, sx) = open_spot(&w, 12.0);
    let archer = w.spawn_entity(P1, UnitKind::Bowman, at, 0, 1.0, (at.x as i32, at.y as i32));
    let tp = at + glam::Vec2::new(5.0 * sx, 0.0);
    let house = w.spawn_entity(PlayerId::PLAYER2, UnitKind::House, tp, 0, 1.0, (tp.x as i32 - 1, tp.y as i32 - 1));
    w.step(&[(P1, Command::AttackUnit { units: vec![archer], target: house })]);
    // Bowman: fight sprite 15 frames at 0.07 s, `fire_missile_at_frame` 5.
    let (fire_t, _) = w.fight_timing(P1, UnitKind::Bowman.dat_id());
    assert!((fire_t - 0.35).abs() < 1e-3, "{fire_t}");
    let reload = w.stats_for(P1).get(UnitKind::Bowman).reload_time;
    for _ in 0..300 {
        w.step(&[]);
        if !w.projectiles.is_empty() {
            let cd = w.entity(archer).unwrap().attack_cooldown;
            let waited = reload - cd;
            assert!((waited - fire_t).abs() <= w.step_seconds() + 1e-3, "missile {waited} s after the timer reset");
            return;
        }
    }
    panic!("never fired");
}

/// `TRIBE_Combat_Object::area_attack`: only objects whose `area_effect_object_level` is at
/// least the attacker's `area_effect_level` are hit. Trees are level 1: the Stone Thrower
/// and Catapult (level 2) leave them standing, the Heavy Catapult (level 1) fells them.
#[test]
fn only_the_heavy_catapult_knocks_down_trees() {
    let Some(dat) = dat() else { return };
    for heavy in [false, true] {
        let mut w = world(&dat);
        if heavy {
            // Tech 54's effect makes the Catapult (35 → 36), tech 36's (effect 122) the
            // Heavy Catapult (35 → 280).
            w.do_effect(P1, 54);
            w.do_effect(P1, 122);
        }
        let lvl = w.master_of(P1, UnitKind::StoneThrower).unwrap().combat_ext.area_effect_level;
        assert_eq!(lvl, if heavy { 1 } else { 2 });
        // A tree with open ground around it, in range of a thrower.
        let tree = w
            .entities
            .iter()
            .filter(|e| e.kind == UnitKind::Tree && e.owner.is_gaia())
            .find(|t| {
                let p = t.pos + glam::Vec2::new(-8.0, 0.0);
                w.map.is_walkable(p.x as i32, p.y as i32) && p.x > 1.0
            })
            .map(|t| (t.id, t.pos))
            .unwrap();
        let at = tree.1 + glam::Vec2::new(-8.0, 0.0);
        let thrower = w.spawn_entity(P1, UnitKind::StoneThrower, at, 0, 1.0, (at.x as i32, at.y as i32));
        w.step(&[(P1, Command::AttackGround { units: vec![thrower], target: tree.1 })]);
        for _ in 0..30 * 40 {
            w.step(&[]);
        }
        let standing = w.entity(tree.0).is_some_and(|t| !t.is_dying() && t.hp > 0.0);
        assert_eq!(standing, !heavy, "heavy={heavy}");
    }
}
