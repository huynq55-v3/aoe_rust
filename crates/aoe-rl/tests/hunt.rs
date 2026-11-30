use aoe_rl::envs::hunt::{ACT, Hunt, HuntOutcome, OBS, Prey, hunt_in_place};
use aoe_rl::vecenv::VecEnv;

fn dat() -> Option<aoe_assets::DatFile> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap())
}

fn run(env: &mut Hunt, episodes: usize, pol: &dyn Fn(&[f32], &[bool]) -> usize) -> Vec<HuntOutcome> {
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

fn summary(name: &str, o: &[HuntOutcome]) -> f32 {
    let n = o.len() as f32;
    let food = o.iter().map(|x| x.food).sum::<f32>() / n;
    let lost = o.iter().map(|x| x.villagers_lost).sum::<u32>();
    eprintln!("{name}: food {food:.0}/episode (4 min), villagers lost {lost} over {} episodes", o.len());
    food
}

#[test]
fn gazelle_baseline_brings_food() {
    let d = dat();
    let idle = summary("gazelle idle", &run(&mut Hunt::new(Prey::Gazelle, 8, 3, 8, 0.997, d.as_ref()), 16, &|_, _| 0));
    let base = summary("gazelle hunt-in-place", &run(&mut Hunt::new(Prey::Gazelle, 8, 3, 8, 0.997, d.as_ref()), 16, &hunt_in_place));
    assert!(base > idle + 50.0, "baseline {base} vs idle {idle}");
}

#[test]
fn elephant_baseline_runs() {
    let d = dat();
    summary("elephant hunt-in-place", &run(&mut Hunt::new(Prey::Elephant, 8, 4, 8, 0.997, d.as_ref()), 16, &hunt_in_place));
}


#[test]
#[ignore = "diagnostic"]
fn diag_push() {
    let d = dat();
    let mut env = Hunt::new(Prey::Gazelle, 1, 3, 1, 0.997, d.as_ref());
    let n = env.n_envs();
    let (mut obs, mut mask) = (vec![0.0; n * OBS], vec![false; n * ACT]);
    let (mut rew, mut done) = (vec![0.0; n], vec![false; n]);
    env.reset(&mut obs, &mut mask);
    for k in 0..480 {
        let act: Vec<usize> = (0..n).map(|i| aoe_rl::envs::hunt::push_then_hunt(&obs[i * OBS..(i + 1) * OBS], &mask[i * ACT..(i + 1) * ACT])).collect();
        if k % 30 == 0 {
            eprintln!("{}\n  act {act:?}", env.debug(0));
        }
        env.step(&act, &mut obs, &mut mask, &mut rew, &mut done);
    }
}
