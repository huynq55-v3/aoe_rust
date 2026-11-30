//! Records hunt episodes of a trained model and of the hunt-in-place script on the same
//! unseen maps, as JSON for the replay page.
//!
//!   cargo run --release -p aoe-rl --bin replay_hunt -- gazelle [--episodes 4] [--out target/replay_gazelle.json]

use aoe_core::{EntityState, PlayerId, World};
use aoe_rl::envs::hunt::{ACT, Hunt, OBS, Prey, SLOTS, hunt_in_place};
use aoe_rl::ppo::{Ppo, PpoConfig};
use aoe_rl::vecenv::VecEnv;
use burn::module::Module;
use burn::tensor::Device;
use std::fmt::Write;

fn arg<T: std::str::FromStr>(args: &[String], name: &str, def: T) -> T {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(def)
}

fn state(s: &EntityState) -> &'static str {
    match s {
        EntityState::Idle => "idle",
        EntityState::Move(_) => "move",
        EntityState::Gather { .. } => "gather",
        EntityState::ReturnResource { .. } => "return",
        EntityState::AttackUnit(_) => "hunt",
        EntityState::Build(_) => "build",
        _ => "other",
    }
}

/// One episode: map box, then a frame per decision.
fn record(env: &mut Hunt, mut pol: impl FnMut(&[f32], &[bool]) -> Vec<usize>, prey: Prey) -> String {
    let n = env.n_envs();
    let (mut obs, mut mask) = (vec![0.0; n * SLOTS * OBS], vec![false; n * SLOTS * ACT]);
    let (mut rew, mut done) = (vec![0.0; n * SLOTS], vec![false; n * SLOTS]);
    env.reset(&mut obs, &mut mask);
    let (_, tc, herd, _) = env.view(0);
    let w: &World = env.world(0);
    // Box around the TC and the herd.
    let lo = tc.min(herd) - glam::Vec2::splat(12.0);
    let hi = tc.max(herd) + glam::Vec2::splat(12.0);
    let (x0, y0) = (lo.x.max(0.0) as i32, lo.y.max(0.0) as i32);
    let (x1, y1) = ((hi.x as i32).min(w.map.width as i32 - 1), (hi.y as i32).min(w.map.height as i32 - 1));
    let mut grid = String::new();
    for y in y0..=y1 {
        for x in x0..=x1 {
            grid.push(if w.map.is_walkable(x, y) { '.' } else { '#' });
        }
    }
    let mut out = format!(
        "{{\"box\":[{x0},{y0},{},{}],\"grid\":\"{grid}\",\"tc\":[{:.2},{:.2}],\"herd\":[{:.2},{:.2}],\"frames\":[",
        x1 - x0 + 1,
        y1 - y0 + 1,
        tc.x,
        tc.y,
        herd.x,
        herd.y
    );
    let mut first = true;
    loop {
        let act = pol(&obs, &mask);
        let (slots, _, _, t) = env.view(0);
        let w = env.world(0);
        if !first {
            out.push(',');
        }
        first = false;
        let mut f = format!("{{\"t\":{t},\"food\":{:.0},\"v\":[", w.player(PlayerId(1)).stats.gathered.food);
        let mut k = 0;
        for (s, id) in slots.iter().enumerate() {
            let Some(e) = id.and_then(|id| w.entity(id)) else { continue };
            if k > 0 {
                f.push(',');
            }
            k += 1;
            let _ = write!(f, "[{:.2},{:.2},\"{}\",{:.0},{}]", e.pos.x, e.pos.y, state(&e.state), e.carry_amount, act[s]);
        }
        f.push_str("],\"p\":[");
        let mut k = 0;
        for i in 0..w.entities.len() {
            let e = &w.entities[i];
            if e.kind != prey.kind() {
                continue;
            }
            if k > 0 {
                f.push(',');
            }
            k += 1;
            let _ = write!(f, "[{:.2},{:.2},{},{:.0},{}]", e.pos.x, e.pos.y, e.is_carcass as u8, e.resource_left, w.shown_to(PlayerId(1), i) as u8);
        }
        f.push_str("]}");
        out.push_str(&f);
        env.step(&act, &mut obs, &mut mask, &mut rew, &mut done);
        if done[0] {
            break;
        }
    }
    out.push_str("]}");
    out
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let prey = if args.get(1).map(String::as_str) == Some("elephant") { Prey::Elephant } else { Prey::Gazelle };
    let name = if prey == Prey::Gazelle { "gazelle" } else { "elephant" };
    let episodes: usize = arg(&args, "--episodes", 4);
    let out_path: String = arg(&args, "--out", format!("target/replay_{name}.json"));
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    let cfg = PpoConfig {
        hidden: 128,
        logit_prior: {
            let mut v = vec![0.0; ACT];
            v[0] = 2.0;
            v[12] = -3.0;
            v
        },
        ..Default::default()
    };
    let mut ppo = Ppo::new(cfg, OBS, ACT, Device::flex());
    ppo.model = ppo.model.clone().load_file(format!("target/{name}_model"));
    let eval_seed = 1 + 5000;
    let mut json = String::from("[");
    for ep in 0..episodes {
        // Same map and herd for both: one env, rng seeded by the episode.
        let mk = || Hunt::new(prey, 1, eval_seed + ep as u64 * 7, 32, 0.995, dat.as_ref());
        let rl = record(&mut mk(), |o, m| ppo.act(o, m, false).0, prey);
        let base = record(&mut mk(), |o, m| (0..o.len() / OBS).map(|i| hunt_in_place(&o[i * OBS..(i + 1) * OBS], &m[i * ACT..(i + 1) * ACT])).collect(), prey);
        if ep > 0 {
            json.push(',');
        }
        let _ = write!(json, "{{\"rl\":{rl},\"base\":{base}}}");
        eprintln!("episode {ep} recorded");
    }
    json.push(']');
    std::fs::write(&out_path, json).unwrap();
    println!("wrote {out_path}");
}
