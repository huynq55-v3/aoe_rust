//! Data for learning the push planner: runs the push script on the training maps (seed 1,
//! 128 map seeds, as train_hunt_group) for a wall-clock budget, recording every planner
//! pick (`hunt_group::record_plans`): rows of `FEATURES` inputs then `WAYS` scores (each way's
//! score less the walk home now; NaN: the villager could not get round). Written as
//! little-endian f32 to target/plan_data.bin.
//!
//!   cargo run --release -p aoe-rl --bin collect_plan -- [--minutes 10] [--seed 1] [--out target/plan_data.bin]

use aoe_rl::envs::hunt_group::{ACT, FEATURES, HuntGroup, OBS, WAYS, push_group, record_plans, take_plans};
use aoe_rl::vecenv::VecEnv;
use std::io::Write;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |n: &str, d: f64| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(d);
    let minutes = arg("--minutes", 10.0);
    let seed = arg("--seed", 1.0) as u64;
    let out_path = args.iter().position(|a| a == "--out").and_then(|i| args.get(i + 1)).cloned().unwrap_or_else(|| "target/plan_data.bin".into());
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    let mut env = HuntGroup::new(64, seed, 128, dat.as_ref());
    let n = env.n_envs();
    let (mut obs, mut mask) = (vec![0.0; n * OBS], vec![false; n * ACT]);
    let (mut rew, mut done) = (vec![0.0; n], vec![false; n]);
    env.reset(&mut obs, &mut mask);
    record_plans(true);
    let t0 = Instant::now();
    let mut out = std::io::BufWriter::new(std::fs::File::create(&out_path).unwrap());
    let mut rows = 0usize;
    let mut last = 0.0;
    while t0.elapsed().as_secs_f64() < minutes * 60.0 {
        let a: Vec<usize> = (0..n).map(|i| push_group(&obs[i * OBS..(i + 1) * OBS], &mask[i * ACT..(i + 1) * ACT])).collect();
        env.step(&a, &mut obs, &mut mask, &mut rew, &mut done);
        let d = take_plans();
        rows += d.len() / (FEATURES + WAYS);
        for x in d {
            out.write_all(&x.to_le_bytes()).unwrap();
        }
        if t0.elapsed().as_secs_f64() - last > 60.0 {
            last = t0.elapsed().as_secs_f64();
            println!("{:.1} min: {rows} picks, {} episodes", last / 60.0, env.outcomes.len());
        }
    }
    println!("{rows} picks ({} episodes) in {:.1} min; row = {FEATURES} inputs + {WAYS} scores", env.outcomes.len(), t0.elapsed().as_secs_f64() / 60.0);
}
