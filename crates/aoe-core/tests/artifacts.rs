//! Ruins and artifacts: placement (`TRIBE_World::new_game`), capture
//! (`TRIBE_Action_Artifact`, first sight) and the hold-them-all victory.

use aoe_assets::DatFile;
use aoe_core::{Command, GameConfig, MapSize, PlayerId, UnitKind, World};
use glam::Vec2;

fn dat() -> Option<DatFile> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default())
        .join("AOE1/data2/empires.dat");
    path.exists().then(|| DatFile::load_file(&path).unwrap())
}

fn world(dat: &DatFile, seed: u64) -> World {
    let mut cfg = GameConfig::default();
    cfg.seed = seed;
    cfg.map_size = MapSize::Small;
    World::new(cfg, Some(dat))
}

fn count(w: &World, k: UnitKind) -> usize {
    w.entities.iter().filter(|e| e.kind == k).count()
}

fn open_spot(w: &World, near: Vec2) -> Vec2 {
    for r in 0..40i32 {
        for dy in -r..=r {
            for dx in -r..=r {
                let (x, y) = (near.x as i32 + dx, near.y as i32 + dy);
                if (-3..=3).all(|a| (-3..=3).all(|b| w.map.is_walkable(x + a, y + b))) {
                    return Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                }
            }
        }
    }
    panic!("no open spot");
}

#[test]
fn random_games_place_five_ruins_and_or_five_artifacts() {
    let Some(dat) = dat() else { return };
    let mut kinds = std::collections::HashSet::new();
    for seed in 0..40 {
        let w = world(&dat, seed);
        assert_eq!(count(&w, UnitKind::Ruins) as u32, w.ruin_count, "seed {seed}");
        assert_eq!(count(&w, UnitKind::Artifact) as u32, w.artifact_count, "seed {seed}");
        assert!(w.ruin_count == 0 || w.ruin_count == 5);
        assert!(w.entities.iter().filter(|e| e.kind.is_artifact()).all(|e| e.owner.is_gaia()));
        // Exclusion zone width / 5 between them.
        let ruins: Vec<Vec2> = w.entities.iter().filter(|e| e.kind == UnitKind::Ruins).map(|e| e.pos).collect();
        for (i, a) in ruins.iter().enumerate() {
            for b in &ruins[i + 1..] {
                assert!((*a - *b).abs().max_element() > (w.map.width / 5) as f32, "seed {seed}");
            }
        }
        kinds.insert((w.ruin_count, w.artifact_count));
    }
    assert_eq!(kinds.len(), 4, "all four 50/50 outcomes should occur: {kinds:?}");
}

#[test]
fn a_lone_player_next_to_ruins_takes_them_and_a_contest_blocks_it() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat, 3);
    w.ruin_count = 0;
    w.artifact_count = 0;
    // A human would also take it on first sight: `capture_flag` is only cleared by that
    // capture, not by `TRIBE_Action_Artifact` (original behaviour).
    w.players[1].is_human = false;
    let mid = (w.p1_spawn + w.p2_spawn) * 0.5;
    let at = open_spot(&w, mid);
    let ruins = w.spawn_entity(PlayerId::GAIA, UnitKind::Ruins, at, 0, 1.0, (at.x as i32, at.y as i32));
    let club = w.spawn_entity(PlayerId::PLAYER2, UnitKind::Clubman, at + Vec2::new(2.2, 0.0), 0, 1.0, (0, 0));
    let steps = (3.5 / w.step_seconds()).ceil() as usize;
    for _ in 0..steps {
        w.step(&[]);
    }
    assert_eq!(w.entity(ruins).unwrap().owner, PlayerId::PLAYER2);
    // Ruins can't be attacked.
    let p1 = w.spawn_entity(PlayerId::PLAYER1, UnitKind::Clubman, at + Vec2::new(-2.2, 0.0), 0, 1.0, (0, 0));
    w.step(&[(PlayerId::PLAYER1, Command::AttackUnit { units: vec![p1], target: ruins })]);
    for _ in 0..steps {
        w.step(&[]);
    }
    let e = w.entity(ruins).unwrap();
    assert_eq!((e.owner, e.hp), (PlayerId::PLAYER2, e.max_hp), "both players next to it: no change");
    let _ = club;
}

#[test]
fn a_human_still_takes_ruins_an_ai_captured_from_gaia_on_first_sight() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat, 3);
    let at = open_spot(&w, (w.p1_spawn + w.p2_spawn) * 0.5);
    let ruins = w.spawn_entity(PlayerId::GAIA, UnitKind::Ruins, at, 0, 1.0, (at.x as i32, at.y as i32));
    w.spawn_entity(PlayerId::PLAYER2, UnitKind::Clubman, at + Vec2::new(2.2, 0.0), 0, 1.0, (0, 0));
    let steps = (3.5 / w.step_seconds()).ceil() as usize;
    for _ in 0..steps {
        w.step(&[]);
    }
    assert_eq!(w.entity(ruins).unwrap().owner, PlayerId::PLAYER2);
    w.spawn_entity(PlayerId::PLAYER1, UnitKind::Scout, at + Vec2::new(-5.0, 0.0), 0, 1.0, (0, 0));
    for _ in 0..6 {
        w.step(&[]);
    }
    assert_eq!(w.entity(ruins).unwrap().owner, PlayerId::PLAYER1);
}

#[test]
fn a_human_takes_a_gaia_artifact_on_first_sight() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat, 5);
    let at = open_spot(&w, w.p1_spawn + Vec2::new(4.0, 4.0));
    let art = w.spawn_entity(PlayerId::GAIA, UnitKind::Artifact, at, 0, 1.0, (0, 0));
    for _ in 0..6 {
        w.step(&[]);
    }
    assert_eq!(w.entity(art).unwrap().owner, PlayerId::PLAYER1);
    // Pop does not count it.
    assert!(w.player(PlayerId::PLAYER1).pop <= 3);
}

#[test]
fn holding_every_ruin_wins_when_the_timer_runs_out() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat, 3);
    w.artifact_count = 0;
    w.ruin_count = 1;
    for e in w.entities.iter_mut().filter(|e| e.kind.is_artifact()) {
        e.kind = UnitKind::Tree; // keep only our own ruin in play
    }
    let at = open_spot(&w, (w.p1_spawn + w.p2_spawn) * 0.5);
    w.spawn_entity(PlayerId::PLAYER1, UnitKind::Ruins, at, 0, 1.0, (at.x as i32, at.y as i32));
    w.step(&[]);
    w.step(&[]);
    let t = w.player(PlayerId::PLAYER1).ruin_held_time;
    assert!(t < 2000.0 && t > 1990.0, "{t}");
    assert_eq!(w.player(PlayerId::PLAYER2).ruin_held_time, -1.0);
    w.players[1].ruin_held_time = 1.05;
    for _ in 0..5 {
        w.step(&[]);
    }
    assert_eq!(w.winner, Some(PlayerId::PLAYER1));
}

#[test]
fn captured_ruins_switch_to_the_owners_player_coloured_sprite() {
    let Some(dat) = dat() else { return };
    let w = world(&dat, 3);
    let st = &w.stats;
    // Gaia master (civ 0): "Artifact R1Gaia", grey; a player's master: "Artifact R1".
    assert_eq!(st.artifact_graphic(UnitKind::Ruins, 0, true), 8);
    assert_eq!(st.artifact_graphic(UnitKind::Ruins, 0, false), 7);
    assert_eq!(st.artifact_graphic(UnitKind::Artifact, 0, true), 12);
    assert_eq!(st.artifact_graphic(UnitKind::Artifact, 0, false), 11);
}

#[test]
fn an_owned_artifact_walks_where_it_is_sent() {
    let Some(dat) = dat() else { return };
    let mut w = world(&dat, 5);
    let at = open_spot(&w, w.p1_spawn + Vec2::new(4.0, 4.0));
    let art = w.spawn_entity(PlayerId::GAIA, UnitKind::Artifact, at, 0, 1.0, (0, 0));
    for _ in 0..6 {
        w.step(&[]);
    }
    assert_eq!(w.entity(art).unwrap().owner, PlayerId::PLAYER1);
    let to = open_spot(&w, at + Vec2::new(-8.0, 6.0));
    w.step(&[(PlayerId::PLAYER1, Command::Move { units: vec![art], target: to })]);
    for _ in 0..30 * 30 {
        w.step(&[]);
    }
    let e = w.entity(art).unwrap();
    assert!(e.pos.distance(to) < 1.5, "artifact at {} instead of {to}", e.pos);
}

#[test]
fn a_map_artifact_walks_once_taken() {
    let Some(dat) = dat() else { return };
    let mut w = (0..40).map(|s| world(&dat, s)).find(|w| w.artifact_count > 0).unwrap();
    let i = w.entities.iter().position(|e| e.kind == UnitKind::Artifact).unwrap();
    let (art, at) = (w.entities[i].id, w.entities[i].pos);
    // A villager next to it takes it on first sight.
    let vil = w.entities.iter().find(|e| e.owner == PlayerId::PLAYER1 && e.kind == UnitKind::Villager).unwrap().id;
    let near = at + Vec2::new(1.0, 0.0);
    w.step(&[(PlayerId::PLAYER1, Command::Move { units: vec![vil], target: near })]);
    for _ in 0..30 * 120 {
        w.step(&[]);
        if w.entity(art).unwrap().owner == PlayerId::PLAYER1 {
            break;
        }
    }
    assert_eq!(w.entity(art).unwrap().owner, PlayerId::PLAYER1);
    let to = open_spot(&w, at + Vec2::new(-6.0, 6.0));
    w.step(&[(PlayerId::PLAYER1, Command::Move { units: vec![art], target: to })]);
    for _ in 0..30 * 30 {
        w.step(&[]);
    }
    let e = w.entity(art).unwrap();
    assert!(e.pos.distance(to) < 1.5, "artifact at {} instead of {to}", e.pos);
}
