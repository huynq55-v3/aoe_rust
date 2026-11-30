//! Records hunt_one episodes of the trained model and of the push script on the same
//! unseen maps, as JSON for the replay page.
//!
//!   cargo run --release -p aoe-rl --bin replay_hunt_one -- [--episodes 8] [--out target/replay_hunt_one.json]

use aoe_core::{EntityState, PlayerId, UnitKind, World};
use aoe_rl::envs::hunt_one::{ACT, HuntOne, OBS, push_home_hl};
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
        _ => "other",
    }
}

fn record(env: &mut HuntOne, mut pol: impl FnMut(&[f32], &[bool]) -> usize) -> String {
    let (mut obs, mut mask) = (vec![0.0; OBS], vec![false; ACT]);
    let (mut rew, mut done) = (vec![0.0; 1], vec![false; 1]);
    env.reset(&mut obs, &mut mask);
    let w: &World = env.world(0);
    let (me, target, helpers, tc, _) = env.view(0);
    // Box around the TC, the villagers, the herd and the drop sites.
    let mut pts = vec![tc];
    for e in &w.entities {
        if e.kind == UnitKind::Gazelle || (e.owner == PlayerId(1) && matches!(e.kind, UnitKind::Villager | UnitKind::StoragePit)) {
            pts.push(e.pos);
        }
    }
    let lo = pts.iter().fold(glam::Vec2::splat(1e9), |a, p| a.min(*p)) - glam::Vec2::splat(7.0);
    let hi = pts.iter().fold(glam::Vec2::splat(-1e9), |a, p| a.max(*p)) + glam::Vec2::splat(7.0);
    let (x0, y0) = (lo.x.max(0.0) as i32, lo.y.max(0.0) as i32);
    let (x1, y1) = ((hi.x as i32).min(w.map.width as i32 - 1), (hi.y as i32).min(w.map.height as i32 - 1));
    let mut grid = String::new();
    for y in y0..=y1 {
        for x in x0..=x1 {
            grid.push(if w.map.is_walkable(x, y) { '.' } else { '#' });
        }
    }
    let pit = w.entities.iter().find(|e| e.owner == PlayerId(1) && e.kind == UnitKind::StoragePit).map(|e| e.pos);
    let mut out = format!(
        "{{\"box\":[{x0},{y0},{},{}],\"grid\":\"{grid}\",\"tc\":[{:.2},{:.2}],\"pit\":{},\"frames\":[",
        x1 - x0 + 1,
        y1 - y0 + 1,
        tc.x,
        tc.y,
        pit.map_or("null".to_string(), |p| format!("[{:.2},{:.2}]", p.x, p.y))
    );
    let mut delivered = 0.0f32;
    let mut prev = 0.0f32;
    let mut first = true;
    loop {
        let a = pol(&obs, &mask);
        let w = env.world(0);
        let (_, _, _, _, t) = env.view(0);
        if !first {
            out.push(',');
        }
        first = false;
        let m = me.and_then(|id| w.entity(id));
        let carry = m.map_or(0.0, |e| e.carry_amount);
        if carry < prev {
            delivered += prev - carry;
        }
        prev = carry;
        let mut f = format!("{{\"t\":{t},\"food\":{delivered:.0},\"a\":{a},\"push\":{},", (obs[18] > 0.0) as u8);
        match m {
            Some(e) => { let _ = write!(f, "\"me\":[{:.2},{:.2},\"{}\",{:.0}],", e.pos.x, e.pos.y, state(&e.state), e.carry_amount); }
            None => f.push_str("\"me\":null,"),
        }
        f.push_str("\"h\":[");
        let mut k = 0;
        for h in &helpers {
            if let Some(e) = w.entity(*h) {
                if k > 0 {
                    f.push(',');
                }
                k += 1;
                let _ = write!(f, "[{:.2},{:.2},\"{}\"]", e.pos.x, e.pos.y, state(&e.state));
            }
        }
        f.push_str("],\"g\":[");
        let mut k = 0;
        for (i, e) in w.entities.iter().enumerate() {
            if e.kind != UnitKind::Gazelle || (e.is_carcass && e.resource_left <= 0.0) {
                continue;
            }
            if k > 0 {
                f.push(',');
            }
            k += 1;
            let _ = write!(f, "[{:.2},{:.2},{},{:.0},{},{}]", e.pos.x, e.pos.y, e.is_carcass as u8, e.resource_left, w.shown_to(PlayerId(1), i) as u8, (e.id == target) as u8);
        }
        f.push_str("]}");
        out.push_str(&f);
        env.step(&[a], &mut obs, &mut mask, &mut rew, &mut done);
        if done[0] {
            break;
        }
    }
    let oc = *env.outcomes.last().unwrap();
    let _ = write!(out, "],\"result\":{{\"food\":{:.0},\"secs\":{:.0},\"rate\":{:.1}}}}}", oc.food, oc.secs, oc.per_minute());
    out
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let episodes: usize = arg(&args, "--episodes", 8);
    let out_path: String = arg(&args, "--out", "target/replay_hunt_one.json".to_string());
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    let cfg = PpoConfig {
        hidden: 128,
        logit_prior: {
            let mut v = vec![0.0; ACT];
            v[0] = 2.0;
            v
        },
        ..Default::default()
    };
    let mut ppo = Ppo::new(cfg, OBS, ACT, Device::flex());
    ppo.model = ppo.model.clone().load_file("target/hunt_one_model");
    let mut json = String::from("[");
    for ep in 0..episodes {
        let mk = || HuntOne::new(1, 5001 + ep as u64 * 13, 32, dat.as_ref());
        let rl = record(&mut mk(), |o, m| ppo.act(o, m, false).0[0]);
        let sc = record(&mut mk(), push_home_hl);
        if ep > 0 {
            json.push(',');
        }
        let _ = write!(json, "{{\"rl\":{rl},\"base\":{sc}}}");
        eprintln!("episode {ep} recorded");
    }
    json.push(']');
    std::fs::write(&out_path, json).unwrap();
    println!("wrote {out_path}");
}
