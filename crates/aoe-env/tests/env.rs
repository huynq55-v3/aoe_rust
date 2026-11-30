use aoe_assets::DatFile;
use aoe_core::{Command, MapSize, PlayerId, UnitKind};
use aoe_env::{Controller, Env, EnvConfig, EnvPool, Scenario, Side, policy::greedy_raid};
use std::sync::Arc;

fn dat() -> Option<Arc<DatFile>> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    path.exists().then(|| Arc::new(DatFile::load_file(&path).unwrap()))
}

fn raid_cfg() -> EnvConfig {
    EnvConfig { scenario: Scenario::ScoutRaid { scouts: 2, villagers: 6 }, frame_skip: 10, max_secs: 240, value_scale: 50.0 }
}

fn match_cfg(a: Vec<Controller>, b: Vec<Controller>, size: MapSize) -> EnvConfig {
    EnvConfig {
        scenario: Scenario::Match { map_size: size, side_a: a, side_b: b, pop_limit: 50 },
        frame_skip: 10,
        max_secs: 600,
        value_scale: 50.0,
    }
}

#[test]
fn four_v_four_uses_teams_2_and_3_all_human() {
    use Controller::*;
    let d = dat();
    let env = Env::new(match_cfg(vec![Rl, Script, Script, Idle], vec![Script; 4], MapSize::Large), 3, d.as_deref());
    assert_eq!(env.num_players(), 8);
    for pi in 1..=8u8 {
        let p = env.world.player(PlayerId(pi));
        let want = if pi <= 4 { 2 } else { 3 };
        assert_eq!(p.team, want, "player {pi}");
        assert!(env.world.config.players[pi as usize - 1].is_human);
        assert_eq!(env.side_of(PlayerId(pi)), Some(if pi <= 4 { Side::A } else { Side::B }));
    }
    assert!(env.world.is_hostile(PlayerId(1), PlayerId(5)));
    assert!(!env.world.is_hostile(PlayerId(1), PlayerId(4)));
    assert_eq!(env.rl_players().collect::<Vec<_>>(), vec![PlayerId(1)]);
}

#[test]
#[should_panic(expected = "two sides")]
fn nine_players_rejected() {
    let _ = Env::new(match_cfg(vec![Controller::Idle; 5], vec![Controller::Idle; 4], MapSize::Huge), 1, None);
}

#[test]
#[should_panic(expected = "two sides")]
fn one_side_rejected() {
    let _ = Env::new(match_cfg(vec![Controller::Idle; 2], vec![], MapSize::Small), 1, None);
}

#[test]
fn scout_raid_setup() {
    let d = dat();
    let env = Env::new(raid_cfg(), 11, d.as_deref());
    let w = &env.world;
    let count = |p: u8, k: UnitKind| w.entities.iter().filter(|e| e.owner == PlayerId(p) && e.kind == k).count();
    assert_eq!(count(1, UnitKind::Scout), 2);
    assert_eq!(w.entities.iter().filter(|e| e.owner == PlayerId(1)).count(), 2, "P1 has only scouts");
    assert_eq!(count(2, UnitKind::Villager), 6);
    assert_eq!(count(2, UnitKind::TownCenter), 1);
    assert!(w.entities.iter().all(|e| !e.kind.is_wildlife()));
    let gathering = w.entities.iter().filter(|e| e.owner == PlayerId(2) && e.kind == UnitKind::Villager && !e.is_idle()).count();
    assert_eq!(gathering, 6, "villagers start busy");
}

/// The greedy baseline kills villagers; rewards add up to the stats.
#[test]
fn greedy_raid_scores() {
    let d = dat();
    let mut env = Env::new(raid_cfg(), 11, d.as_deref());
    let mut ret = 0.0;
    loop {
        let a = greedy_raid(&env.world, PlayerId(1));
        let r = env.step(&a);
        ret += r.rewards[1];
        assert_eq!(r.dropped[1], 0, "greedy policy only sends allowed commands");
        if r.done {
            break;
        }
    }
    let s = &env.world.player(PlayerId(1)).stats;
    eprintln!("greedy raid: {} villagers killed, {} scouts lost, return {ret:.2}, {} ticks", s.villagers_killed, s.units_lost, env.world.tick);
    assert!(s.villagers_killed >= 1, "greedy raid should kill something");
    assert_eq!(s.kill_value, 50.0 * s.villagers_killed as f32, "fixed civ: villagers cost 50");
    let won = if env.summary().winner == Some(Side::A) { 1.0 } else if env.summary().winner == Some(Side::B) { -1.0 } else { 0.0 };
    let expect = (s.kill_value - s.loss_value) / 50.0 + won;
    assert!((ret - expect).abs() < 1e-3, "return {ret} vs stats {expect}");
}

/// A masked command is dropped and does not touch the world (in `World::step` a rejected
/// command still re-tasks the listed units).
#[test]
fn masked_commands_are_dropped() {
    let d = dat();
    let env = Env::new(raid_cfg(), 11, d.as_deref());
    let scout = env.world.entities.iter().find(|e| e.owner == PlayerId(1)).unwrap().id;
    let mut a = env.clone();
    let mut b = env.clone();
    // Attack your own scout: never allowed.
    let r = a.step(&[(PlayerId(1), Command::AttackUnit { units: vec![scout], target: scout })]);
    b.step(&[]);
    assert_eq!(r.dropped[1], 1);
    assert_eq!(format!("{:?}", a.world.entities), format!("{:?}", b.world.entities));
    // A command kind without a mask is dropped too (default deny).
    let r = a.step(&[(PlayerId(1), Command::AttackGround { units: vec![scout], target: glam::Vec2::new(1.5, 1.5) })]);
    b.step(&[]);
    assert_eq!(r.dropped[1], 1);
    assert_eq!(format!("{:?}", a.world.entities), format!("{:?}", b.world.entities));
    // Commands for a non-RL player are ignored entirely.
    let r = a.step(&[(PlayerId(2), Command::Stop { units: vec![] })]);
    assert_eq!(r.dropped[2], 0);
    assert_eq!(a.sent, 2);
}

fn pool_hash(threads: usize) -> (u64, usize) {
    use std::hash::{Hash, Hasher};
    let d = dat();
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
    pool.install(|| {
        let mut p = EnvPool::new(raid_cfg(), 6, 100, d.clone());
        for _ in 0..400 {
            let acts: Vec<_> = p.envs.iter().map(|e| greedy_raid(&e.world, PlayerId(1))).collect();
            p.step(&acts);
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for e in &p.envs {
            format!("{:?}{:?}", e.world.entities, e.world.players).hash(&mut h);
        }
        for s in &p.finished {
            format!("{s:?}").hash(&mut h);
        }
        (h.finish(), p.finished.len())
    })
}

#[test]
fn pool_is_thread_count_independent() {
    let (h1, n1) = pool_hash(1);
    let (h4, n4) = pool_hash(4);
    eprintln!("episodes finished: {n1}");
    assert!(n1 > 0, "some episodes should finish and reset");
    assert_eq!((h1, n1), (h4, n4));
}

#[test]
fn match_pool_is_thread_count_independent() {
    use std::hash::{Hash, Hasher};
    use Controller::*;
    let run = |threads: usize| {
        let d = dat();
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
        pool.install(|| {
            let mut p = EnvPool::new(match_cfg(vec![Script, Rl], vec![Script, Script], MapSize::Small), 3, 7, d.clone());
            for _ in 0..150 {
                let acts: Vec<_> = p.envs.iter().map(|e| greedy_raid(&e.world, PlayerId(2))).collect();
                p.step(&acts);
            }
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for e in &p.envs {
                format!("{:?}{:?}", e.world.entities, e.world.players).hash(&mut h);
            }
            h.finish()
        })
    };
    assert_eq!(run(1), run(4));
}

#[test]
fn two_v_two_scripted_rewards_shared_by_side() {
    use Controller::*;
    let d = dat();
    let mut env = Env::new(match_cfg(vec![Script, Script], vec![Script, Script], MapSize::Small), 5, d.as_deref());
    for _ in 0..600 {
        let r = env.step(&[]);
        assert_eq!(r.rewards[1], r.rewards[2]);
        assert_eq!(r.rewards[3], r.rewards[4]);
        if r.done {
            break;
        }
    }
}




/// Sweep of the M1 arena: nothing stuck, villagers really gather, and what the greedy
/// baseline scores in a 60 s episode (sets the M1 bar).
fn raid_sweep(seeds: std::ops::Range<u64>) -> (Vec<u32>, usize, usize, f32) {
    let d = dat();
    let cfg = EnvConfig { max_secs: 60, ..raid_cfg() };
    let mut kills = Vec::new();
    let (mut stuck_seeds, mut idle_vil_seeds, mut gathered) = (0, 0, 0.0);
    for seed in seeds {
        let mut env = Env::new(cfg.clone(), seed, d.as_deref());
        // Villagers left alone keep working (scouts idle far away; removing them would
        // end the game, since P1 would have nothing left).
        let mut calm = env.clone();
        let start: Vec<_> =
            env.world.entities.iter().filter(|e| e.kind.is_mobile() && !e.owner.is_gaia()).map(|e| (e.id, e.pos)).collect();
        // Scouts walk towards the enemy start for 10 s.
        for _ in 0..30 {
            let a = greedy_raid(&env.world, PlayerId(1));
            env.step(&a);
        }
        let not_moved = start
            .iter()
            .filter(|(id, p)| env.world.entity(*id).is_some_and(|e| e.pos.distance(*p) < 0.05 && e.carry_amount <= 0.0))
            .count();
        if not_moved > 0 {
            stuck_seeds += 1;
        }
        for _ in 0..180 {
            calm.step(&[]);
        }
        let g = calm.world.player(PlayerId(2)).stats.gathered;
        let total = g.food + g.wood + g.gold + g.stone;
        if total <= 0.0 {
            idle_vil_seeds += 1;
        }
        gathered += total;
        loop {
            let a = greedy_raid(&env.world, PlayerId(1));
            if env.step(&a).done {
                break;
            }
        }
        kills.push(env.world.player(PlayerId(1)).stats.villagers_killed);
    }
    let n = kills.len() as f32;
    (kills, stuck_seeds, idle_vil_seeds, gathered / n)
}

#[test]
fn scout_raid_sweep_short() {
    let (kills, stuck, idle, gathered) = raid_sweep(0..20);
    eprintln!("kills {kills:?} stuck {stuck} idle {idle} gathered/seed {gathered:.0}");
    assert_eq!(stuck, 0, "units that never moved");
    assert_eq!(idle, 0, "seeds where villagers gathered nothing");
}

#[test]
#[ignore = "M1 bar: 200 seeds"]
fn scout_raid_sweep_200() {
    let (kills, stuck, idle, gathered) = raid_sweep(0..200);
    let mut hist = [0usize; 7];
    for &k in &kills {
        hist[k.min(6) as usize] += 1;
    }
    let mean = kills.iter().sum::<u32>() as f32 / kills.len() as f32;
    eprintln!("greedy 60 s kills: mean {mean:.2}, histogram 0..=6 {hist:?}; stuck seeds {stuck}; idle-villager seeds {idle}; P2 gathered per seed (60 s, unraided) {gathered:.0}");
}

