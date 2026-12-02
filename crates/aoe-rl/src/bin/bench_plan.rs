//! Where the hunt_group env's time goes: runs the push script on the eval setting (300
//! episodes, 32 envs, 32 unseen map seeds, as train_hunt_group's eval) and reports the
//! time in the planner (`plan_ways`) against whole env steps.
//!
//!   [PLAN_NET=target/plan_net.bpk PLAN_TOPK=5] cargo run --release -p aoe-rl --bin bench_plan -- [--episodes 300]

use aoe_rl::envs::hunt_group::{ACT, HuntGroup, OBS, plan_stats, push_group};
use aoe_rl::vecenv::VecEnv;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let episodes: usize = args.iter().position(|a| a == "--episodes").and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(300);
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    let mut env = HuntGroup::new(32, 5001, 32, dat.as_ref());
    let n = env.n_envs();
    let (mut obs, mut mask) = (vec![0.0; n * OBS], vec![false; n * ACT]);
    let (mut rew, mut done) = (vec![0.0; n], vec![false; n]);
    env.reset(&mut obs, &mut mask);
    let t0 = Instant::now();
    let mut steps = 0usize;
    while env.outcomes.len() < episodes {
        let a: Vec<usize> = (0..n).map(|i| push_group(&obs[i * OBS..(i + 1) * OBS], &mask[i * ACT..(i + 1) * ACT])).collect();
        env.step(&a, &mut obs, &mut mask, &mut rew, &mut done);
        steps += 1;
    }
    let wall = t0.elapsed().as_secs_f64();
    let [pn, pc, sn, sc, tries, try_secs, stn, st] = plan_stats();
    let s = |ns: u64| ns as f64 / 1e9;
    let oc = &env.outcomes[..episodes];
    let rate = oc.iter().map(|o| o.rate()).sum::<f32>() / episodes as f32;
    let hunters: usize = oc.iter().map(|o| o.hunters).sum();
    let lost: usize = oc.iter().map(|o| o.lost).sum();
    let dropped: usize = oc.iter().map(|o| o.dropped).sum();
    let sd = (oc.iter().map(|o| (o.rate() - rate).powi(2)).sum::<f32>() / (episodes as f32 - 1.0)).sqrt();
    println!(
        "{episodes} episodes, {steps} vec steps ({st} env steps), wall {wall:.1} s on {} threads; food per villager-minute {rate:.1} ± {:.1} (95% CI); of {hunters} hunters lost {lost}, left their gazelle {dropped}; planner: {} ({})",
        rayon::current_num_threads(),
        1.96 * sd / (episodes as f32).sqrt(),
        aoe_rl::envs::hunt_group::planner_tag(),
        std::env::var("PLAN_NET").map_or("off".to_string(), |p| format!("{p}, top {}", std::env::var("PLAN_TOPK").unwrap_or("5".into())))
    );
    // `--per FILE`: one line per episode (env, seq, rate, food, hunters, lost, dropped).
    if let Some(f) = args.iter().position(|a| a == "--per").and_then(|i| args.get(i + 1)) {
        let rows: String = oc.iter().map(|o| format!("{}\t{}\t{:.2}\t{:.0}\t{}\t{}\t{}\n", o.env, o.seq, o.rate(), o.food, o.hunters, o.lost, o.dropped)).collect();
        std::fs::write(f, rows).unwrap();
    }
    println!("env steps: {:.1} s CPU, {:.2} ms each", s(stn), s(stn) * 1e3 / st.max(1) as f64);
    println!(
        "planner: {:.1} s CPU = {:.0}% of env step time; push picks {pc} ({:.1} ms each), shoot picks {sc} ({:.1} ms each)",
        s(pn + sn),
        (pn + sn) as f64 / stn.max(1) as f64 * 100.0,
        s(pn) * 1e3 / pc.max(1) as f64,
        s(sn) * 1e3 / sc.max(1) as f64
    );
    println!(
        "tries: {tries} ({:.1} per pick), {try_secs} game-seconds simulated ({:.1} per try, {:.0} per env step)",
        tries as f64 / (pc + sc).max(1) as f64,
        try_secs as f64 / tries.max(1) as f64,
        try_secs as f64 / st.max(1) as f64
    );
}
