//! M0.5: PPO self-check (docs/RL_DESIGN.md §7).
//!
//!   cargo run --release -p aoe-rl --bin ppo_check -- cartpole
//!   cargo run --release -p aoe-rl --bin ppo_check -- goto [--dat ~/AOE1]
//!
//! cartpole: pass = mean return ≥ 475 over 100 greedy evaluation episodes, within 500k
//! training steps. goto: pass = ≥ 95% success over 500 greedy evaluation episodes.
//! A CSV of every update is written to target/ppo_check_<env>.csv.

use aoe_rl::envs::{cartpole::CartPole, scout_goto::ScoutGoto};
use aoe_rl::ppo::{Ppo, PpoConfig, collect};
use aoe_rl::vecenv::{Episode, VecEnv};
use burn::tensor::Device;
use std::io::Write;
use std::time::Instant;

fn evaluate(ppo: &mut Ppo, env: &mut dyn VecEnv, episodes: usize, greedy: bool) -> Vec<Episode> {
    let (n, od, na) = (env.n_envs(), env.obs_dim(), env.n_actions());
    let mut obs = vec![0.0; n * od];
    let mut mask = vec![false; n * na];
    let (mut rew, mut done) = (vec![0.0; n], vec![false; n]);
    env.reset(&mut obs, &mut mask);
    let mut out = Vec::new();
    while out.len() < episodes {
        let (a, _, _) = ppo.act(&obs, &mask, greedy);
        out.extend(env.step(&a, &mut obs, &mut mask, &mut rew, &mut done));
    }
    out.truncate(episodes);
    out
}

fn train(name: &str, ppo: &mut Ppo, env: &mut dyn VecEnv, budget: usize, early_stop: impl Fn(&[Episode]) -> bool) -> usize {
    let (n, od, na) = (env.n_envs(), env.obs_dim(), env.n_actions());
    let mut obs = vec![0.0; n * od];
    let mut mask = vec![false; n * na];
    env.reset(&mut obs, &mut mask);
    let mut eps: Vec<Episode> = Vec::new();
    let mut steps = 0;
    let path = format!("target/ppo_check_{name}.csv");
    let mut csv = std::fs::File::create(&path).unwrap();
    writeln!(csv, "steps,secs,mean_ret_20,success_20,policy_loss,value_loss,entropy,approx_kl,clip_frac,explained_var").unwrap();
    let t0 = Instant::now();
    let (mut t_collect, mut t_update) = (0.0, 0.0);
    let mut upd = 0;
    while steps < budget {
        let tc = Instant::now();
        let r = collect(ppo, env, &mut obs, &mut mask, &mut eps);
        t_collect += tc.elapsed().as_secs_f64();
        steps += r.rew.len();
        let tu = Instant::now();
        let st = ppo.update(&r);
        t_update += tu.elapsed().as_secs_f64();
        let last: Vec<&Episode> = eps.iter().rev().take(20).collect();
        let mret = last.iter().map(|e| e.ret).sum::<f32>() / last.len().max(1) as f32;
        let succ = last.iter().filter(|e| e.success).count() as f32 / last.len().max(1) as f32;
        writeln!(
            csv,
            "{steps},{:.1},{mret:.3},{succ:.3},{:.5},{:.5},{:.4},{:.5},{:.4},{:.4}",
            t0.elapsed().as_secs_f64(),
            st.policy_loss,
            st.value_loss,
            st.entropy,
            st.approx_kl,
            st.clip_frac,
            st.explained_var
        )
        .unwrap();
        upd += 1;
        if upd % 10 == 0 {
            println!(
                "{name} {steps:>7} steps {:>6.1}s  ret20 {mret:>7.2}  succ20 {succ:.2}  ent {:.3}  kl {:.4}  clip {:.3}  ev {:.3}",
                t0.elapsed().as_secs_f64(),
                st.entropy,
                st.approx_kl,
                st.clip_frac,
                st.explained_var
            );
        }
        if early_stop(&eps) {
            break;
        }
    }
    println!(
        "{name}: {steps} steps in {:.1}s (collect {t_collect:.1}s, update {t_update:.1}s, {:.0} samples/s trained); csv {path}",
        t0.elapsed().as_secs_f64(),
        steps as f64 / t_update.max(1e-9)
    );
    steps
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let which = args.get(1).map(String::as_str).unwrap_or("cartpole");
    let seed: u64 = args.iter().position(|a| a == "--seed").and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(1);
    let dev = Device::flex();
    // --full: train the whole budget (no early stop).
    let full = args.iter().any(|a| a == "--full");
    let goto_budget: usize = args.iter().position(|a| a == "--steps").and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(2_000_000);
    match which {
        "cartpole" => {
            let mut env = CartPole::new(8, seed);
            let mut ppo = Ppo::new(PpoConfig { seed, ..Default::default() }, 4, 2, dev);
            let steps = train("cartpole", &mut ppo, &mut env, 500_000, |e| e.len() >= 20 && e[e.len() - 20..].iter().all(|x| x.ret >= 500.0));
            let ev = evaluate(&mut ppo, &mut CartPole::new(10, seed + 100), 100, true);
            let mean = ev.iter().map(|e| e.ret).sum::<f32>() / ev.len() as f32;
            let pass = mean >= 475.0 && steps <= 500_000;
            println!("RESULT cartpole: eval mean return {mean:.1} over 100 episodes after {steps} steps -> {}", if pass { "PASS" } else { "FAIL" });
            std::process::exit(if pass { 0 } else { 1 });
        }
        "goto" => {
            let dat_dir = args
                .iter()
                .position(|a| a == "--dat")
                .and_then(|i| args.get(i + 1).cloned())
                .unwrap_or_else(|| format!("{}/AOE1", std::env::var("HOME").unwrap_or_default()));
            let path = std::path::Path::new(&dat_dir).join("data2/empires.dat");
            let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
            let mut env = ScoutGoto::new(32, seed, 64, dat.as_ref());
            let cfg = PpoConfig { seed, n_steps: 128, minibatch: 256, ent_coef: 0.01, hidden: 128, ..Default::default() };
            let mut ppo = Ppo::new(cfg, env.obs_dim(), env.n_actions(), dev);
            let steps = train("goto", &mut ppo, &mut env, goto_budget, |e| {
                !full && e.len() >= 2000 && e[e.len() - 200..].iter().filter(|x| x.success).count() >= 196
            });
            // Evaluation on 16 map seeds never used in training, greedy and sampled.
            let mut pass = false;
            for greedy in [true, false] {
                let ev = evaluate(&mut ppo, &mut ScoutGoto::new(32, seed + 777, 16, dat.as_ref()), 500, greedy);
                let ok = ev.iter().filter(|e| e.success).count();
                let s = ok as f32 / ev.len() as f32;
                let len = ev.iter().filter(|e| e.success).map(|e| e.len as f32).sum::<f32>() / ok.max(1) as f32;
                println!(
                    "RESULT goto ({}): success {:.1}% over 500 episodes on unseen maps (mean {len:.1} decisions when reached), after {steps} steps",
                    if greedy { "greedy" } else { "sampled" },
                    s * 100.0
                );
                pass |= s >= 0.95;
            }
            println!("RESULT goto -> {}", if pass { "PASS" } else { "FAIL" });
            std::process::exit(if pass { 0 } else { 1 });
        }
        _ => eprintln!("usage: ppo_check cartpole|goto"),
    }
}
