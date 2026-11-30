//! Records M1a scouting episodes (envs/villager_scout.rs) as JSON for the replay page:
//! the frontier script and the trained policy (target/m1a_model.bpk) on the same unseen
//! maps (train_m1a's eval setting: seed 5001, 32 map seeds).
//!
//!   cargo run --release -p aoe-rl --bin replay_scout -- [--episodes 4] [--out target/replay_scout.json]
//!
//! Per episode: the map (walkable / water / blocked), both TCs, then one frame a second:
//! the scouting units, the food sources and mines P1 sees, and the tiles whose fog state
//! changed (0 unexplored, 1 explored, 2 visible).

use aoe_core::{FogState, PlayerId, UnitKind};
use aoe_rl::envs::villager_scout::{ACT, OBS, SLOTS, VillagerScout, frontier_action};
use aoe_rl::ppo::{Ppo, PpoConfig};
use aoe_rl::vecenv::VecEnv;
use burn::module::Module;
use burn::tensor::Device;
use std::fmt::Write;

fn arg<T: std::str::FromStr>(args: &[String], name: &str, def: T) -> T {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(def)
}

fn kind_name(k: UnitKind) -> Option<&'static str> {
    Some(match k {
        UnitKind::Gazelle => "gazelle",
        UnitKind::Elephant => "elephant",
        UnitKind::Lion => "lion",
        UnitKind::BerryBush => "bush",
        UnitKind::GoldMine => "gold",
        UnitKind::StoneMine => "stone",
        UnitKind::Artifact => "artifact",
        _ => return None,
    })
}

fn fog(w: &aoe_core::World) -> Vec<u8> {
    let (mw, mh) = (w.map.width as i32, w.map.height as i32);
    (0..mh)
        .flat_map(|y| (0..mw).map(move |x| (x, y)))
        .map(|(x, y)| match w.view_state(PlayerId(1), x, y) {
            FogState::Unexplored => 0,
            FogState::Explored => 1,
            FogState::Visible => 2,
        })
        .collect()
}

/// One episode of env 0 with `pol`; JSON object.
fn record(env: &mut VillagerScout, label: &str, mut pol: impl FnMut(&[f32], &[bool]) -> Vec<usize>) -> String {
    let n = env.n_envs();
    let (mut obs, mut mask) = (vec![0.0; n * OBS], vec![false; n * ACT]);
    let (mut rew, mut done) = (vec![0.0; n], vec![false; n]);
    env.reset(&mut obs, &mut mask);
    let w = env.world(0);
    let (mw, mh) = (w.map.width, w.map.height);
    let mut grid = String::new();
    for y in 0..mh as i32 {
        for x in 0..mw as i32 {
            let water = w.map.terrain[y as usize * mw + x as usize].is_water();
            grid.push(if water { '~' } else if w.map.is_walkable(x, y) { '.' } else { '#' });
        }
    }
    let tcs: Vec<String> = w
        .entities
        .iter()
        .filter(|e| e.kind == UnitKind::TownCenter)
        .map(|e| format!("[{},{:.1},{:.1}]", e.owner.0, e.pos.x, e.pos.y))
        .collect();
    let mut last = fog(w);
    let init: String = last.iter().map(|b| (b'0' + b) as char).collect();
    let mut out = format!("{{\"label\":\"{label}\",\"w\":{mw},\"h\":{mh},\"grid\":\"{grid}\",\"tcs\":[{}],\"fog0\":\"{init}\",\"frames\":[", tcs.join(","));
    let mut ret = 0.0f32;
    let mut t = 0;
    let done_before = env.outcomes.len();
    loop {
        let a = pol(&obs, &mask);
        env.step(&a, &mut obs, &mut mask, &mut rew, &mut done);
        ret += (0..SLOTS).map(|s| rew[s]).fold(0.0, f32::max);
        t += 1;
        if env.outcomes.len() > done_before {
            break;
        }
        if t % 2 != 0 {
            continue;
        }
        let w = env.world(0);
        let now = fog(w);
        let mut diff = Vec::new();
        for (i, (&a, &b)) in last.iter().zip(&now).enumerate() {
            if a != b {
                diff.push(format!("{i},{b}"));
            }
        }
        last = now;
        let units: Vec<String> = (0..SLOTS)
            .filter_map(|s| env.slot_unit(0, s).and_then(|id| w.entity(id)).map(|e| (s, e)))
            .map(|(s, e)| format!("[{s},{:.2},{:.2},{:.2}]", e.pos.x, e.pos.y, if e.max_hp > 0.0 { e.hp / e.max_hp } else { 1.0 }))
            .collect();
        let things: Vec<String> = w
            .entities
            .iter()
            .enumerate()
            .filter(|(i, e)| e.owner.is_gaia() && !e.is_dying() && w.shown_to(PlayerId(1), *i))
            .filter_map(|(_, e)| kind_name(e.kind).map(|k| format!("[\"{k}\",{:.1},{:.1}]", e.pos.x, e.pos.y)))
            .collect();
        if t > 2 {
            out.push(',');
        }
        let _ = write!(out, "{{\"t\":{},\"r\":{ret:.3},\"u\":[{}],\"o\":[{}],\"d\":[{}]}}", t / 2, units.join(","), things.join(","), diff.join(","));
    }
    let o = env.outcomes[done_before];
    let _ = write!(
        out,
        "],\"result\":{{\"explored\":{:.1},\"again\":{},\"gazelles\":{},\"elephants\":{},\"bushes\":{},\"enemy_tc\":{},\"artifacts\":{},\"died\":{}}}}}",
        o.explored as f32 / o.tiles as f32 * 100.0,
        o.again,
        o.gazelles,
        o.elephants,
        o.bushes,
        o.enemy_tc_seen,
        o.artifacts,
        o.villager_died
    );
    out
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let episodes: usize = arg(&args, "--episodes", 4);
    let out_path: String = arg(&args, "--out", "target/replay_scout.json".to_string());
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    let cfg = PpoConfig { hidden: 128, ..Default::default() };
    let mut ppo = Ppo::new(cfg, OBS, ACT, Device::flex());
    ppo.model = ppo.model.clone().load_file("target/m1a_model.bpk");
    let mut eps = Vec::new();
    for k in 0..episodes {
        // The same map and start for both: a fresh env with one seed per episode.
        let fr = record(&mut VillagerScout::new(1, 5001 + k as u64, 32, dat.as_ref()), "frontier", |o, m| {
            (0..o.len() / OBS).map(|i| frontier_action(&o[i * OBS..(i + 1) * OBS], &m[i * ACT..(i + 1) * ACT])).collect()
        });
        let rl = record(&mut VillagerScout::new(1, 5001 + k as u64, 32, dat.as_ref()), "rl", |o, m| ppo.act(o, m, false).0);
        eprintln!("episode {} recorded", k + 1);
        eps.push(fr);
        eps.push(rl);
    }
    std::fs::write(&out_path, format!("[{}]", eps.join(","))).unwrap();
    println!("wrote {out_path} ({} runs)", eps.len());
}
