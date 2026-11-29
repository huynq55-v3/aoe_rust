//! `UnitAIModule` behaviour of the player's units (`aiuaimod.cpp`, `taiuaimd.cpp`).

use aoe_assets::DatFile;
use aoe_core::{Command, EntityId, EntityState, GameConfig, MapSize, PlayerId, RevealMode, UnitKind, World};
use glam::Vec2;

const P1: PlayerId = PlayerId::PLAYER1;
const P2: PlayerId = PlayerId::PLAYER2;

fn dat() -> Option<DatFile> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    path.exists().then(|| DatFile::load_file(&path).unwrap())
}

/// A cleared 40x40 patch at the centre; both players human.
fn arena(dat: &DatFile, reveal: RevealMode) -> (World, Vec2) {
    let mut cfg = GameConfig::default();
    cfg.seed = 5;
    cfg.map_size = MapSize::Small;
    cfg.reveal_mode = reveal;
    let mut w = World::new(cfg, Some(dat));
    let c = Vec2::new(w.map.width as f32 * 0.5, w.map.height as f32 * 0.5);
    for e in w.entities.iter_mut() {
        if e.pos.distance(c) < 26.0 {
            e.pos = Vec2::new(1.0, 1.0);
        }
    }
    let wd = w.map.width as i32;
    for y in (c.y as i32 - 20)..(c.y as i32 + 20) {
        for x in (c.x as i32 - 20)..(c.x as i32 + 20) {
            let i = (y * wd + x) as usize;
            w.map.tile_height[i] = 0;
            w.map.dat_terrain[i] = 0;
            w.map.blocked[i] = false;
        }
    }
    w.map.refresh_tile_types();
    for p in w.players.iter_mut().skip(1) {
        p.is_human = true;
    }
    (w, c)
}

fn spawn(w: &mut World, owner: PlayerId, kind: UnitKind, p: Vec2) -> EntityId {
    w.spawn_entity(owner, kind, p, 0, 1.0, (p.x as i32, p.y as i32))
}

fn state(w: &World, id: EntityId) -> EntityState {
    w.entity(id).map_or(EntityState::Dying, |e| e.state.clone())
}

fn attacks(w: &World, id: EntityId, t: EntityId) -> bool {
    matches!(state(w, id), EntityState::AttackUnit(x) if x == t)
}

fn steps(w: &mut World, n: usize) {
    for _ in 0..n {
        w.step(&[]);
    }
}

fn teleport(w: &mut World, id: EntityId, p: Vec2) {
    let e = w.entities.iter_mut().find(|e| e.id == id).unwrap();
    e.pos = p;
    e.prev_pos = p;
}

/// An idle soldier finds a visible enemy within its line of sight on its idle check.
#[test]
fn an_idle_soldier_attacks_an_enemy_it_sees() {
    let Some(dat) = dat() else { return };
    let (mut w, c) = arena(&dat, RevealMode::Normal);
    let a = spawn(&mut w, P1, UnitKind::Bowman, c);
    let v = spawn(&mut w, P2, UnitKind::Villager, c + Vec2::new(4.0, 0.0));
    steps(&mut w, 30 * 3);
    assert!(attacks(&w, a, v), "{:?}", state(&w, a));
}

/// `Update_Unit_Info` only runs when the sight bits of the object's tile change, so a unit
/// that moves while the player keeps seeing it stays listed at the tile it was first seen
/// at, and a unit searching around itself does not find it there.
#[test]
fn a_unit_seen_without_a_break_keeps_its_first_seen_tile() {
    let Some(dat) = dat() else { return };
    let (mut w, c) = arena(&dat, RevealMode::Normal);
    let a = spawn(&mut w, P1, UnitKind::Bowman, c);
    // A villager of P1 watches the spot 12 tiles east, outside the bowman's sight.
    spawn(&mut w, P1, UnitKind::Villager, c + Vec2::new(10.0, 0.0));
    let v = spawn(&mut w, P2, UnitKind::Villager, c + Vec2::new(12.0, 0.0));
    steps(&mut w, 10);
    // Move the enemy next to the bowman, through tiles P1 sees all the way.
    teleport(&mut w, v, c + Vec2::new(2.0, 0.0));
    steps(&mut w, 30 * 3);
    assert!(!attacks(&w, a, v), "the record still says 12 tiles away");
    // Out of P1's sight and back: the record is made again at the new tile.
    teleport(&mut w, v, c + Vec2::new(19.0, 19.0));
    steps(&mut w, 6);
    teleport(&mut w, v, c + Vec2::new(2.0, 0.0));
    steps(&mut w, 30 * 3);
    assert!(attacks(&w, a, v), "{:?}", state(&w, a));
}

/// `TribeSoldierUnitAIModule::processIdle`: a human player's scout does not look for
/// fights; a computer player's does.
#[test]
fn a_human_players_scout_does_not_pick_fights() {
    let Some(dat) = dat() else { return };
    for human in [true, false] {
        let (mut w, c) = arena(&dat, RevealMode::Normal);
        w.players[1].is_human = human;
        let s = spawn(&mut w, P1, UnitKind::Scout, c);
        let v = spawn(&mut w, P2, UnitKind::Villager, c + Vec2::new(3.0, 0.0));
        steps(&mut w, 30 * 3);
        assert_eq!(attacks(&w, s, v), !human, "human {human}");
    }
}

/// After a kill with nothing else in sight, a unit under an attack order walks to where
/// the target was when the order was given (`currentTargetX/Y` are not refreshed).
#[test]
fn after_the_kill_the_unit_walks_to_where_the_target_was_ordered() {
    let Some(dat) = dat() else { return };
    let (mut w, c) = arena(&dat, RevealMode::Normal);
    let a = spawn(&mut w, P1, UnitKind::Bowman, c);
    let t0 = c + Vec2::new(5.0, 0.0);
    let v = spawn(&mut w, P2, UnitKind::Villager, t0);
    w.step(&[(P1, Command::AttackUnit { units: vec![a], target: v })]);
    // The villager runs off north once hit; it is killed somewhere else.
    for _ in 0..30 * 60 {
        w.step(&[]);
        if w.entity(v).is_none_or(|e| e.hp <= 0.0) {
            break;
        }
    }
    assert!(w.entity(v).is_none_or(|e| e.hp <= 0.0), "the villager dies");
    steps(&mut w, 30 * 2);
    match state(&w, a) {
        EntityState::Move(g) => assert!(g.distance(t0) < 0.6, "goal {g:?} vs {t0:?}"),
        s => {
            // It may already be there.
            let p = w.entity(a).unwrap().pos;
            assert!(p.distance(t0) < 6.0, "{s:?} at {p:?}");
        }
    }
}

/// `TribeCivilianUnitAIModule::processNotify(ATTACKED)`: a gathering villager runs from
/// an enemy soldier and goes back to its gathering afterwards.
#[test]
fn a_gathering_villager_runs_from_a_soldier_and_returns() {
    let Some(dat) = dat() else { return };
    let (mut w, c) = arena(&dat, RevealMode::Normal);
    let bush = spawn(&mut w, PlayerId::GAIA, UnitKind::BerryBush, c);
    let vil = spawn(&mut w, P1, UnitKind::Villager, c + Vec2::new(1.0, 0.0));
    w.step(&[(P1, Command::Gather { units: vec![vil], target: bush })]);
    steps(&mut w, 30 * 3);
    assert!(matches!(state(&w, vil), EntityState::Gather { .. }));
    let p0 = w.entity(vil).unwrap().pos;
    let club = spawn(&mut w, P2, UnitKind::Clubman, c + Vec2::new(2.5, 0.0));
    w.step(&[(P2, Command::AttackUnit { units: vec![club], target: vil })]);
    let mut fled = false;
    for _ in 0..30 * 4 {
        w.step(&[]);
        if matches!(state(&w, vil), EntityState::Move(_)) {
            fled = true;
            break;
        }
    }
    assert!(fled, "the villager runs: {:?}", state(&w, vil));
    // Take the clubman away; the villager goes back to the bush.
    w.step(&[(P2, Command::Stop { units: vec![club] })]);
    teleport(&mut w, club, Vec2::new(3.0, 3.0));
    let mut back = false;
    for _ in 0..30 * 12 {
        w.step(&[]);
        if matches!(state(&w, vil), EntityState::Gather { target, .. } if target == bush) {
            back = true;
            break;
        }
    }
    assert!(back, "back to gathering: {:?} (left {p0:?})", state(&w, vil));
}

/// `askForHelp`: idle soldiers of the player within 3 tiles join in when a soldier is hit;
/// a villager's call reaches nobody (its search list has no soldiers in it).
#[test]
fn soldiers_nearby_help_a_soldier_but_not_a_villager() {
    let Some(dat) = dat() else { return };
    for victim_kind in [UnitKind::Clubman, UnitKind::Villager] {
        let (mut w, c) = arena(&dat, RevealMode::Normal);
        let victim = spawn(&mut w, P1, victim_kind, c);
        let helper = spawn(&mut w, P1, UnitKind::Axeman, c + Vec2::new(0.0, 2.0));
        // An enemy archer outside both units' sight shoots the victim.
        let archer = spawn(&mut w, P2, UnitKind::Bowman, c + Vec2::new(-5.5, 0.0));
        {
            let h = w.entities.iter_mut().find(|e| e.id == helper).unwrap();
            h.ai.idle_timeout = u32::MAX;
        }
        w.step(&[(P2, Command::AttackUnit { units: vec![archer], target: victim })]);
        let mut helped = false;
        for _ in 0..30 * 6 {
            w.step(&[]);
            if attacks(&w, helper, archer) {
                helped = true;
                break;
            }
        }
        assert_eq!(helped, victim_kind == UnitKind::Clubman, "{victim_kind:?}");
    }
}

/// A unit the AI set on a building turns on a unit that attacks it.
#[test]
fn a_unit_hitting_a_building_turns_on_its_attacker() {
    let Some(dat) = dat() else { return };
    let (mut w, c) = arena(&dat, RevealMode::Normal);
    let tile = (c.x as i32 + 2, c.y as i32 - 1);
    let fp = UnitKind::House.footprint();
    w.map.set_building_footprint(tile, fp, UnitKind::House, true);
    let hpos = Vec2::new(tile.0 as f32 + fp.0 as f32 * 0.5, tile.1 as f32 + fp.1 as f32 * 0.5);
    let house = w.spawn_entity(P2, UnitKind::House, hpos, 0, 1.0, tile);
    let a = spawn(&mut w, P1, UnitKind::Clubman, c);
    steps(&mut w, 30 * 3);
    assert!(attacks(&w, a, house), "{:?}", state(&w, a));
    let b = spawn(&mut w, P2, UnitKind::Bowman, c + Vec2::new(-4.0, 0.0));
    {
        let e = w.entities.iter_mut().find(|e| e.id == b).unwrap();
        e.ai.idle_timeout = u32::MAX;
    }
    w.step(&[(P2, Command::AttackUnit { units: vec![b], target: a })]);
    let mut turned = false;
    for _ in 0..30 * 5 {
        w.step(&[]);
        if attacks(&w, a, b) {
            turned = true;
            break;
        }
    }
    assert!(turned, "{:?}", state(&w, a));
}

/// `TribePriestUnitAIModule::processIdle`: a human player's priest does not heal or
/// convert on its own.
#[test]
fn a_human_players_idle_priest_waits() {
    let Some(dat) = dat() else { return };
    let (mut w, c) = arena(&dat, RevealMode::Normal);
    let p = spawn(&mut w, P1, UnitKind::Priest, c);
    let hurt = spawn(&mut w, P1, UnitKind::Clubman, c + Vec2::new(2.0, 0.0));
    w.entities.iter_mut().find(|e| e.id == hurt).unwrap().hp = 10.0;
    let foe = spawn(&mut w, P2, UnitKind::Villager, c + Vec2::new(-3.0, 2.0));
    w.entities.iter_mut().find(|e| e.id == foe).unwrap().ai.idle_timeout = u32::MAX;
    steps(&mut w, 30 * 5);
    assert!(matches!(state(&w, p), EntityState::Idle), "{:?}", state(&w, p));
}

/// The base `processNotify(ATTACKED)` with the priest's `canAttackUnit` (`canConvert`):
/// with full faith it converts its attacker, without faith it runs.
#[test]
fn an_attacked_priest_converts_with_faith_and_runs_without() {
    let Some(dat) = dat() else { return };
    for faith in [100.0f32, 0.0] {
        let (mut w, c) = arena(&dat, RevealMode::Normal);
        let p = spawn(&mut w, P1, UnitKind::Priest, c);
        w.entities.iter_mut().find(|e| e.id == p).unwrap().faith = faith;
        let b = spawn(&mut w, P2, UnitKind::Bowman, c + Vec2::new(4.5, 0.0));
        w.step(&[(P2, Command::AttackUnit { units: vec![b], target: p })]);
        let mut seen = None;
        for _ in 0..30 * 6 {
            w.step(&[]);
            match state(&w, p) {
                EntityState::Convert(t) if t == b => {
                    seen = Some("convert");
                    break;
                }
                EntityState::Move(_) => {
                    seen = Some("run");
                    break;
                }
                _ => {}
            }
        }
        let want = if faith >= 100.0 { "convert" } else { "run" };
        assert_eq!(seen, Some(want), "faith {faith}");
    }
}

/// Heal state 3 → `bestUnitToHeal(0)`: the next wounded unit of the priest's list within
/// four tiles is healed in turn.
#[test]
fn a_healing_priest_moves_on_to_the_next_wounded_unit() {
    let Some(dat) = dat() else { return };
    let (mut w, c) = arena(&dat, RevealMode::Normal);
    let p = spawn(&mut w, P1, UnitKind::Priest, c);
    let a = spawn(&mut w, P1, UnitKind::Clubman, c + Vec2::new(1.0, 0.0));
    let b = spawn(&mut w, P1, UnitKind::Clubman, c + Vec2::new(0.0, 2.0));
    for (id, hp) in [(a, 38.0), (b, 30.0)] {
        let e = w.entities.iter_mut().find(|e| e.id == id).unwrap();
        e.hp = hp;
        e.ai.idle_timeout = u32::MAX;
    }
    steps(&mut w, 10);
    w.step(&[(P1, Command::Heal { units: vec![p], target: a })]);
    let mut healed_b = false;
    for _ in 0..30 * 40 {
        w.step(&[]);
        if matches!(state(&w, p), EntityState::Heal(t) if t == b) {
            healed_b = true;
            break;
        }
    }
    assert!(healed_b, "{:?}", state(&w, p));
}

fn tower(w: &mut World, owner: PlayerId, c: Vec2) -> EntityId {
    let tile = (c.x as i32, c.y as i32);
    let fp = UnitKind::WatchTower.footprint();
    w.map.set_building_footprint(tile, fp, UnitKind::WatchTower, true);
    let pos = Vec2::new(tile.0 as f32 + fp.0 as f32 * 0.5, tile.1 as f32 + fp.1 as f32 * 0.5);
    w.spawn_entity(owner, UnitKind::WatchTower, pos, 0, 1.0, tile)
}

fn passive(w: &mut World, id: EntityId) {
    w.entities.iter_mut().find(|e| e.id == id).unwrap().ai.idle_timeout = u32::MAX;
}

fn target_of(w: &World, id: EntityId) -> Option<EntityId> {
    w.entity(id).and_then(|e| e.ai.target)
}

/// `TribeTowerUnitAIModule`: the tower keeps its target while it stays in range, even
/// with another enemy closer; when the target walks out of range the attack fails and the
/// next target comes on the next idle check (2.25–3.75 s later).
#[test]
fn a_tower_keeps_its_target_and_waits_after_losing_it() {
    let Some(dat) = dat() else { return };
    let (mut w, c) = arena(&dat, RevealMode::Normal);
    let t = tower(&mut w, P1, c);
    let tp = w.entity(t).unwrap().pos;
    let a = spawn(&mut w, P2, UnitKind::Hoplite, tp + Vec2::new(4.0, 0.0));
    passive(&mut w, a);
    let mut got = false;
    for _ in 0..30 * 5 {
        w.step(&[]);
        if target_of(&w, t) == Some(a) {
            got = true;
            break;
        }
    }
    assert!(got, "the tower picks the hoplite");
    let b = spawn(&mut w, P2, UnitKind::Hoplite, tp + Vec2::new(-1.6, 0.0));
    passive(&mut w, b);
    steps(&mut w, 30 * 3);
    assert_eq!(target_of(&w, t), Some(a), "it keeps the first target");
    // The first hoplite leaves (out of range and out of sight).
    teleport(&mut w, a, tp + Vec2::new(17.0, 17.0));
    let mut lost_at = None;
    let mut next_at = None;
    for i in 0..30 * 6 {
        w.step(&[]);
        let tg = target_of(&w, t);
        if lost_at.is_none() && tg.is_none() {
            lost_at = Some(i);
        }
        if lost_at.is_some() && tg == Some(b) {
            next_at = Some(i);
            break;
        }
    }
    let (l, n) = (lost_at.expect("the attack fails"), next_at.expect("the tower takes the other hoplite"));
    let waited = (n - l) as f32 / 30.0;
    assert!(waited > 1.0 && waited < 4.0, "waited {waited} s");
}

/// `TribeBuildingUnitAIModule`: a human player's building under attack calls idle
/// soldiers within 3 tiles to fight.
#[test]
fn soldiers_next_to_a_building_defend_it() {
    let Some(dat) = dat() else { return };
    let (mut w, c) = arena(&dat, RevealMode::Normal);
    let tile = (c.x as i32, c.y as i32);
    let fp = UnitKind::House.footprint();
    w.map.set_building_footprint(tile, fp, UnitKind::House, true);
    let hpos = Vec2::new(tile.0 as f32 + fp.0 as f32 * 0.5, tile.1 as f32 + fp.1 as f32 * 0.5);
    let house = w.spawn_entity(P1, UnitKind::House, hpos, 0, 1.0, tile);
    let guard = spawn(&mut w, P1, UnitKind::Axeman, hpos + Vec2::new(0.0, 2.5));
    passive(&mut w, guard);
    let archer = spawn(&mut w, P2, UnitKind::Bowman, hpos + Vec2::new(-6.5, 0.0));
    w.step(&[(P2, Command::AttackUnit { units: vec![archer], target: house })]);
    let mut defended = false;
    for _ in 0..30 * 8 {
        w.step(&[]);
        if attacks(&w, guard, archer) {
            defended = true;
            break;
        }
    }
    assert!(defended, "{:?}", state(&w, guard));
}
