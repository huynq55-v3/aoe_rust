//! Temple / priest (convert, heal), walls, research cancel, cheat, hit chance.

use aoe_assets::DatFile;
use aoe_core::{Command, EntityId, EntityState, GameConfig, MapSize, PlayerId, UnitKind, World};
use glam::Vec2;

const P1: PlayerId = PlayerId::PLAYER1;
const P2: PlayerId = PlayerId::PLAYER2;

fn dat() -> Option<DatFile> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default())
        .join("AOE1/data2/empires.dat");
    path.exists().then(|| DatFile::load_file(&path).unwrap())
}

fn world(dat: &DatFile, cheats: bool) -> World {
    let mut cfg = GameConfig::default();
    cfg.seed = 11;
    cfg.map_size = MapSize::Small;
    cfg.full_tech_tree = true;
    cfg.cheats = cheats;
    let mut w = World::new(cfg, Some(dat));
    // Tool Age (walls, watch tower research).
    w.do_tech(P1, 101);
    let r = &mut w.player_mut(P1).resources;
    r.food = 20_000.0;
    r.wood = 20_000.0;
    r.gold = 20_000.0;
    r.stone = 20_000.0;
    w
}

fn tc_pos(w: &World) -> Vec2 {
    w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().pos
}

fn unit(w: &mut World, owner: PlayerId, kind: UnitKind, p: Vec2) -> EntityId {
    w.spawn_entity(owner, kind, p, 0, 1.0, (p.x as i32, p.y as i32))
}

fn add_building(w: &mut World, kind: UnitKind) -> EntityId {
    let tile = w.find_build_spot_near(P1, kind, w.p1_spawn, 4, 30).expect("spot");
    let fp = kind.footprint();
    let c = Vec2::new(tile.0 as f32 + fp.0 as f32 * 0.5, tile.1 as f32 + fp.1 as f32 * 0.5);
    w.map.set_building_footprint(tile, fp, kind, true);
    w.spawn_entity(P1, kind, c, 0, 1.0, tile)
}

#[test]
fn temple_enables_priest() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat, false);
    assert!(!w.is_unlocked(P1, UnitKind::Priest));
    add_building(&mut w, UnitKind::Temple);
    assert!(w.is_unlocked(P1, UnitKind::Priest), "17 Temple enables the priest");
    assert_eq!(w.trainable_at(P1, UnitKind::Temple), vec![UnitKind::Priest]);
}

#[test]
fn priest_converts_an_enemy_and_loses_faith() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat, false);
    let at = tc_pos(&w) + Vec2::new(10.0, 6.0);
    let priest = unit(&mut w, P1, UnitKind::Priest, at);
    let enemy = unit(&mut w, P2, UnitKind::Clubman, at + Vec2::new(4.0, 0.0));
    let i = w.entity_index(enemy).unwrap();
    w.entities[i].state = EntityState::Idle;
    w.step(&[(P1, Command::AttackUnit { units: vec![priest], target: enemy })]);
    let mut converted = false;
    for _ in 0..20 * 120 {
        // Keep the clubman from fighting back.
        let i = w.entity_index(enemy).unwrap();
        w.entities[i].state = EntityState::Idle;
        w.entities[i].hp = w.entities[i].max_hp;
        w.step(&[]);
        if w.entity(enemy).unwrap().owner == P1 {
            converted = true;
            break;
        }
    }
    assert!(converted, "30% per 3 s converts within two minutes");
    let p = w.entity(priest).unwrap();
    assert!(p.faith < 5.0, "faith emptied, got {}", p.faith);
    // No faith: a new conversion is refused.
    let enemy2 = unit(&mut w, P2, UnitKind::Clubman, at + Vec2::new(4.0, 2.0));
    w.step(&[(P1, Command::AttackUnit { units: vec![priest], target: enemy2 })]);
    assert!(!matches!(w.entity(priest).unwrap().state, EntityState::Convert(_)));
}

#[test]
fn priest_heals_a_wounded_unit() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat, false);
    let at = tc_pos(&w) + Vec2::new(0.0, 8.0);
    let priest = unit(&mut w, P1, UnitKind::Priest, at);
    let hurt = unit(&mut w, P1, UnitKind::Clubman, at + Vec2::new(3.0, 0.0));
    let i = w.entity_index(hurt).unwrap();
    w.entities[i].hp = 10.0;
    w.step(&[(P1, Command::Heal { units: vec![priest], target: hurt })]);
    for _ in 0..20 * 60 {
        w.step(&[]);
    }
    let h = w.entity(hurt).unwrap();
    assert_eq!(h.hp, h.max_hp);
}

#[test]
fn wall_line_places_foundations_and_connects() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat, false);
    let vill = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::Villager).unwrap().id;
    let tc = tc_pos(&w);
    add_building(&mut w, UnitKind::Granary);
    w.do_tech(P1, 11);
    // Five free, visible tiles in a row near the town center.
    let (cx, cy) = (tc.x as i32, tc.y as i32);
    let (x, y) = (-8..=8)
        .flat_map(|dy| (-8..=4).map(move |dx| (cx + dx, cy + dy)))
        .find(|&(x, y)| (0..5).all(|i| w.check_build_placement(P1, UnitKind::Wall, (x + i, y)) == 0))
        .expect("free row");
    assert!(w.is_unlocked(P1, UnitKind::Wall));
    let stone = w.player(P1).resources.stone;
    w.step(&[(P1, Command::BuildWall { builders: vec![vill], from: (x, y), to: (x + 4, y) })]);
    let walls: Vec<EntityId> = w.entities.iter().filter(|e| e.kind == UnitKind::Wall).map(|e| e.id).collect();
    assert_eq!(walls.len(), 5, "x..=x+4");
    assert!(w.player(P1).resources.stone < stone, "each segment paid");
    for _ in 0..20 * 200 {
        w.step(&[]);
        if walls.iter().all(|&id| w.entity(id).unwrap().is_completed()) {
            break;
        }
    }
    let facets: Vec<u8> = walls.iter().map(|&id| w.entity(id).unwrap().wall_facet).collect();
    assert!(walls.iter().all(|&id| w.entity(id).unwrap().is_completed()), "the villager walks on to the next one");
    assert_eq!(facets[1..4], [0, 0, 0], "east-west middle pieces; ends are posts");
    assert_eq!((facets[0], facets[4]), (2, 2));
}

#[test]
fn stop_cancels_research_with_refund() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat, false);
    let gran = add_building(&mut w, UnitKind::Granary);
    let before = w.player(P1).resources;
    w.step(&[(P1, Command::Research { building: gran, tech: 16 })]);
    assert_eq!(w.tech_state(P1, 16), 2);
    assert!(w.player(P1).resources.food < before.food);
    w.step(&[(P1, Command::Stop { units: vec![gran] })]);
    assert_eq!(w.tech_state(P1, 16), 1);
    assert_eq!(w.player(P1).resources.food, before.food);
    assert!(w.entity(gran).unwrap().train_queue.is_empty());
}

#[test]
fn resource_cheat_only_with_cheats() {
    let Some(dat) = dat() else { return };
    for cheats in [false, true] {
        let mut w = world(&dat, cheats);
        let f = w.player(P1).resources.food;
        w.step(&[(P1, Command::Cheat { code: "resource".into() })]);
        let add = if cheats { 1000.0 } else { 0.0 };
        let r = w.player(P1).resources;
        assert_eq!(r.food, f + add);
        assert_eq!(r.stone, 20_000.0 + add);
    }
}


/// Kills a fresh gazelle with `killer` and returns the carcass food right after death.
fn carcass_food(dat: &DatFile, killer: UnitKind) -> f32 {
    let mut w = world(dat, false);
    let at = tc_pos(&w) + Vec2::new(0.0, 8.0);
    let k = unit(&mut w, P1, killer, at);
    let g = w.spawn_entity(PlayerId::GAIA, UnitKind::Gazelle, at + Vec2::new(1.0, 0.0), 0, 1.0, ((at.x + 1.0) as i32, at.y as i32));
    let full = w.entity(g).unwrap().resource_left;
    assert!(full > 0.0);
    let cmd = if killer == UnitKind::Villager {
        Command::Gather { units: vec![k], target: g }
    } else {
        Command::AttackUnit { units: vec![k], target: g }
    };
    w.step(&[(P1, cmd)]);
    for _ in 0..20 * 60 {
        // Hold the gazelle still.
        let i = w.entity_index(g).unwrap();
        if w.entities[i].is_carcass {
            return w.entities[i].resource_left;
        }
        w.entities[i].pos = at + Vec2::new(1.0, 0.0);
        w.entities[i].state = EntityState::Idle;
        w.step(&[]);
    }
    panic!("{killer:?} never killed the gazelle");
}

#[test]
fn only_villagers_get_meat_from_a_kill() {
    let Some(dat) = dat() else { return };
    assert!(carcass_food(&dat, UnitKind::Villager) > 0.0, "a hunter's kill keeps its food");
    assert_eq!(carcass_food(&dat, UnitKind::Clubman), 0.0, "a soldier's kill has no food");
}

#[test]
fn lion_attacks_and_elephant_strikes_back() {
    let Some(dat) = dat() else { return };
    // Lion next to a villager attacks on its own.
    let mut w = world(&dat, false);
    let at = tc_pos(&w) + Vec2::new(0.0, 8.0);
    let v = unit(&mut w, P1, UnitKind::Villager, at);
    let lion = w.spawn_entity(PlayerId::GAIA, UnitKind::Lion, at + Vec2::new(2.0, 0.0), 0, 1.0, ((at.x + 2.0) as i32, at.y as i32));
    let hp = w.entity(v).unwrap().hp;
    for _ in 0..20 * 20 {
        w.step(&[]);
    }
    assert!(w.entity(v).is_none_or(|e| e.hp < hp), "the lion bit the villager");
    let _ = lion;

    // An elephant hit by a clubman fights back; the clubman answers a lion too.
    let mut w = world(&dat, false);
    let c = unit(&mut w, P1, UnitKind::Clubman, at);
    let el = w.spawn_entity(PlayerId::GAIA, UnitKind::Elephant, at + Vec2::new(2.0, 0.0), 0, 1.0, ((at.x + 2.0) as i32, at.y as i32));
    let hp = w.entity(c).unwrap().hp;
    w.step(&[(P1, Command::AttackUnit { units: vec![c], target: el })]);
    for _ in 0..20 * 20 {
        w.step(&[]);
    }
    assert!(w.entity(c).is_none_or(|e| e.hp < hp), "the elephant struck back");

    let mut w = world(&dat, false);
    let c = unit(&mut w, P1, UnitKind::Clubman, at);
    let lion = w.spawn_entity(PlayerId::GAIA, UnitKind::Lion, at + Vec2::new(2.0, 0.0), 0, 1.0, ((at.x + 2.0) as i32, at.y as i32));
    let lhp = w.entity(lion).unwrap().hp;
    for _ in 0..20 * 20 {
        w.step(&[]);
    }
    assert!(w.entity(lion).is_none_or(|e| e.hp < lhp || e.is_carcass), "the clubman fought the lion");
}

#[test]
fn four_priests_roll_separately_and_all_lose_faith() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat, false);
    let at = tc_pos(&w) + Vec2::new(10.0, 6.0);
    let priests: Vec<EntityId> = (0..4)
        .map(|i| unit(&mut w, P1, UnitKind::Priest, at + Vec2::new(0.0, i as f32 * 0.7)))
        .collect();
    let enemy = unit(&mut w, P2, UnitKind::Clubman, at + Vec2::new(4.0, 1.0));
    w.step(&[(P1, Command::AttackUnit { units: priests.clone(), target: enemy })]);
    for _ in 0..20 * 120 {
        let i = w.entity_index(enemy).unwrap();
        w.entities[i].state = EntityState::Idle;
        w.step(&[]);
        if w.entity(enemy).unwrap().owner == P1 {
            break;
        }
    }
    assert_eq!(w.entity(enemy).unwrap().owner, P1);
    w.step(&[]);
    for p in &priests {
        let f = w.entity(*p).unwrap().faith;
        assert!(f < 5.0, "every priest on the target loses its faith (tact_cnv.cpp:226), got {f}");
    }
}

#[test]
fn stopping_a_farm_refills_it() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat, false);
    w.config.infinite_farms = false;
    let farm = add_building(&mut w, UnitKind::Farm);
    let full = w.entity(farm).unwrap().resource_left;
    let vill = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::Villager).unwrap().id;
    w.step(&[(P1, Command::Gather { units: vec![vill], target: farm })]);
    for _ in 0..20 * 200 {
        w.step(&[]);
    }
    let left = w.entity(farm).unwrap().resource_left;
    assert!(left < full - 20.0, "farmed some: {left} of {full}");
    w.step(&[(P1, Command::Stop { units: vec![vill, farm] })]);
    let after = w.entity(farm).unwrap().resource_left;
    assert!(after >= full, "stop gives a full load again (plus made stock): {after}");
}

#[test]
fn stop_on_a_building_refunds_its_queue() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat, false);
    let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().id;
    let food = w.player(P1).resources.food;
    w.step(&[
        (P1, Command::Train { building: tc, kind: UnitKind::Villager }),
        (P1, Command::Train { building: tc, kind: UnitKind::Villager }),
    ]);
    assert!(w.player(P1).resources.food < food);
    w.step(&[(P1, Command::Stop { units: vec![tc] })]);
    assert_eq!(w.player(P1).resources.food, food);
    assert!(w.entity(tc).unwrap().train_queue.is_empty());
}

#[test]
fn builder_moves_on_to_the_next_foundation() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat, false);
    let vill = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::Villager).unwrap().id;
    let a = w.find_build_spot_near(P1, UnitKind::House, w.p1_spawn, 4, 12).unwrap();
    w.step(&[(P1, Command::Build { builders: vec![vill], kind: UnitKind::House, tile: a })]);
    let b = w.find_build_spot_near(P1, UnitKind::House, w.p1_spawn, 4, 12).unwrap();
    w.step(&[(P1, Command::Build { builders: vec![], kind: UnitKind::House, tile: b })]);
    let houses: Vec<EntityId> = w.entities.iter().filter(|e| e.kind == UnitKind::House && !e.is_completed()).map(|e| e.id).collect();
    assert_eq!(houses.len(), 2);
    // Stop, then click only the first one again.
    w.step(&[(P1, Command::Stop { units: vec![vill] })]);
    w.step(&[(P1, Command::RepairOrBuild { builders: vec![vill], target: houses[0] })]);
    for _ in 0..20 * 200 {
        w.step(&[]);
    }
    for h in &houses {
        assert!(w.entity(*h).unwrap().is_completed(), "both houses built");
    }
}

#[test]
fn infinite_farm_stays_full() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat, false);
    let farm = add_building(&mut w, UnitKind::Farm);
    let full = w.entity(farm).unwrap().resource_left;
    let vill = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::Villager).unwrap().id;
    w.step(&[(P1, Command::Gather { units: vec![vill], target: farm })]);
    let food = w.player(P1).resources.food;
    for _ in 0..20 * 400 {
        w.step(&[]);
    }
    assert!(w.player(P1).resources.food > food, "farmer brought food back");
    assert!(w.entity(farm).is_some_and(|e| e.resource_left >= full - 1.0));
}

/// `TRIBE_Main_View::draw_wall_outline`: the placement outline's facet per tile.
#[test]
fn wall_outline_facets_follow_the_legs() {
    let f = |a, b| World::wall_line_outline(a, b).into_iter().map(|(_, f)| f).collect::<Vec<_>>();
    assert_eq!(f((0, 0), (4, 0)), [2, 0, 0, 0, 2]);
    assert_eq!(f((4, 0), (0, 0)), [2, 0, 0, 0, 2]);
    assert_eq!(f((0, 0), (0, 3)), [2, 1, 1, 2]);
    assert_eq!(f((0, 3), (0, 0)), [2, 1, 1, 2]);
    assert_eq!(f((0, 0), (3, 3)), [2, 2, 2, 2]);
    assert_eq!(f((0, 0), (3, -3)), [2, 2, 2, 2]);
    // Along y first, then along x at the end row.
    let t = World::wall_line_outline((0, 0), (2, 4));
    assert_eq!(t, [((0, 0), 2), ((0, 1), 1), ((0, 2), 1), ((0, 3), 1), ((0, 4), 2), ((1, 4), 0), ((2, 4), 2)]);
    // Along x first, then along y at the end column.
    let t = World::wall_line_outline((0, 0), (4, -2));
    assert_eq!(t, [((0, 0), 2), ((1, 0), 0), ((2, 0), 0), ((3, 0), 0), ((4, 0), 2), ((4, -1), 1), ((4, -2), 2)]);
}
