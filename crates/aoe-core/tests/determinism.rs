//! Same seed and commands → same game; a cloned world goes on exactly like the original
//! (what RL rollouts and snapshot / restore rely on).

use aoe_assets::DatFile;
use aoe_core::{GameConfig, MapSize, PlayerId, ScriptedAi, World};

fn dat() -> Option<DatFile> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    path.exists().then(|| DatFile::load_file(&path).unwrap())
}

fn digest(w: &World) -> String {
    let mut s = format!("t{} ", w.tick);
    for e in &w.entities {
        s += &format!("{}:{:?}:{:.4},{:.4}:{:.3}:{:?};", e.id.0, e.kind, e.pos.x, e.pos.y, e.hp, e.state);
    }
    for p in &w.players {
        s += &format!("{:?}{:?}{}", p.resources.food, p.resources.wood, p.pop);
    }
    s
}

fn run(w: &mut World, ais: &mut [ScriptedAi], ticks: usize) {
    for _ in 0..ticks {
        let mut cmds = Vec::new();
        for ai in ais.iter_mut() {
            cmds.extend(ai.decide(w));
        }
        w.step(&cmds);
    }
}

fn game(dat: &DatFile) -> (World, Vec<ScriptedAi>) {
    let mut cfg = GameConfig::default();
    cfg.seed = 11;
    cfg.map_size = MapSize::Small;
    let w = World::new(cfg, Some(dat));
    (w, vec![ScriptedAi::new(PlayerId::PLAYER1), ScriptedAi::new(PlayerId::PLAYER2)])
}

#[test]
fn two_scripted_games_with_one_seed_are_identical() {
    let Some(dat) = dat() else { return };
    let (mut a, mut ai_a) = game(&dat);
    let (mut b, mut ai_b) = game(&dat);
    for _ in 0..6 {
        run(&mut a, &mut ai_a, 30 * 30);
        run(&mut b, &mut ai_b, 30 * 30);
        assert_eq!(digest(&a), digest(&b), "diverged by tick {}", a.tick);
    }
}

#[test]
fn a_cloned_world_continues_like_the_original() {
    let Some(dat) = dat() else { return };
    let (mut a, mut ai_a) = game(&dat);
    run(&mut a, &mut ai_a, 30 * 60);
    let mut b = a.clone();
    let mut ai_b = ai_a.clone();
    run(&mut a, &mut ai_a, 30 * 90);
    run(&mut b, &mut ai_b, 30 * 90);
    assert_eq!(digest(&a), digest(&b));
    assert_eq!(format!("{:?}", a.observe(PlayerId::PLAYER1).fog), format!("{:?}", b.observe(PlayerId::PLAYER1).fog));
}
