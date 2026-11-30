use aoe_rl::envs::villager_scout::{ACT, OBS, SLOTS, ScoutOutcome, VillagerScout, frontier_action};
use aoe_rl::vecenv::VecEnv;

fn dat() -> Option<aoe_assets::DatFile> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap())
}

pub fn run(env: &mut VillagerScout, episodes: usize, pol: &dyn Fn(&[f32], &[bool]) -> usize) -> Vec<ScoutOutcome> {
    let n = env.n_envs();
    let (mut obs, mut mask) = (vec![0.0; n * OBS], vec![false; n * ACT]);
    let (mut rew, mut done) = (vec![0.0; n], vec![false; n]);
    env.reset(&mut obs, &mut mask);
    while env.outcomes.len() < episodes {
        let act: Vec<usize> = (0..n).map(|i| pol(&obs[i * OBS..(i + 1) * OBS], &mask[i * ACT..(i + 1) * ACT])).collect();
        for (i, &a) in act.iter().enumerate() {
            assert!(mask[i * ACT + a], "masked action");
        }
        env.step(&act, &mut obs, &mut mask, &mut rew, &mut done);
    }
    env.outcomes[..episodes].to_vec()
}

fn summary(name: &str, o: &[ScoutOutcome]) -> f32 {
    let n = o.len() as f32;
    let frac = o.iter().map(|x| x.explored as f32 / x.tiles as f32).sum::<f32>() / n;
    let res = o.iter().map(|x| x.resources_seen as f32).sum::<f32>() / n;
    let tc = o.iter().filter(|x| x.enemy_tc_seen).count();
    let art = o.iter().map(|x| x.artifacts).sum::<u32>();
    let died = o.iter().filter(|x| x.villager_died).count();
    eprintln!("{name}: explored {:.1}% of map, {res:.1} resources seen, enemy TC found {tc}/{}, artifacts {art}, villager died {died}", frac * 100.0, o.len());
    frac
}

#[test]
fn frontier_baseline_beats_standing_still() {
    let d = dat();
    let idle = summary("idle", &run(&mut VillagerScout::new(8, 900, 8, d.as_ref()), 16, &|_, _| 0));
    let fr = summary("frontier", &run(&mut VillagerScout::new(8, 900, 8, d.as_ref()), 16, &frontier_action));
    assert!(fr > idle + 0.1, "frontier {fr} vs idle {idle}");
    let _ = SLOTS;
}

