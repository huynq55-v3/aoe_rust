//! Plays the saved spatial policy (`target/age_model.bpk`) and the script on the eval maps
//! and reports time to Tool Age, BS/BG counts, elephant lures, and villager deaths.
//!
//!   PLAN_FAST=spot cargo run --release -p aoe-rl --bin eval_age -- \
//!       [--maps 32] [--n 24] [--model target/age_model.bpk] [--sampled]

use aoe_core::UnitKind;
use aoe_rl::envs::age_up::{GRID, GRID_C, Game, MASK_LEN, N_VERBS, OBS, SCALAR_OBS, SIDES, Verb};
use aoe_rl::ppo::PpoConfig;
use aoe_rl::spatial_ppo::SpatialPpo;
use burn::module::Module;
use burn::tensor::Device;
use rayon::prelude::*;

fn arg<T: std::str::FromStr>(args: &[String], name: &str, def: T) -> T {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(def)
}

fn mmss(s: f32) -> String {
    format!("{}:{:02}", (s / 60.0) as u32, (s % 60.0) as u32)
}

fn play(games: &mut [Game], mut ppo: Option<&mut SpatialPpo>, greedy: bool) {
    loop {
        let live: Vec<usize> = (0..games.len()).filter(|&i| !games[i].done).collect();
        if live.is_empty() {
            break;
        }
        let a = match ppo.as_deref_mut() {
            Some(p) => {
                let (mut o, mut m) = (vec![0.0; live.len() * OBS], vec![false; live.len() * MASK_LEN]);
                for (k, &i) in live.iter().enumerate() {
                    games[i].obs(&mut o[k * OBS..(k + 1) * OBS], &mut m[k * MASK_LEN..(k + 1) * MASK_LEN]);
                }
                p.act(&o, &m, greedy).0
            }
            None => live.iter().map(|&i| games[i].script_pick()).collect(),
        };
        let mut refs: Vec<&mut Game> = games.iter_mut().filter(|g| !g.done).collect();
        refs.par_iter_mut().zip(a.par_iter()).for_each(|(g, &x)| g.act(x));
    }
}

/// Both sides of every game count (2 per map); deaths are side 0's only.
fn report(name: &str, games: &[Game]) {
    let sides: Vec<&aoe_rl::envs::age_up::Side> = games.iter().flat_map(|g| g.sides.iter()).collect();
    let n = sides.len() as f32;
    let times: Vec<f32> = sides.iter().filter_map(|s| s.tool).collect();
    let mut sorted = times.clone();
    sorted.sort_by(f32::total_cmp);
    let bs_mean = sides
        .iter()
        .map(|s| s.belief.own_buildings().filter(|e| e.kind == UnitKind::StoragePit).count() as f32)
        .sum::<f32>()
        / n;
    let bg_mean = sides
        .iter()
        .map(|s| s.belief.own_buildings().filter(|e| e.kind == UnitKind::Granary).count() as f32)
        .sum::<f32>()
        / n;
    let lures = |g: &Game| g.sides[0].sk.log.iter().filter(|l| l.contains("elephant lure")).count();
    let lured_maps = games.iter().filter(|g| lures(g) > 0).count();
    let all_lures: usize = games.iter().map(lures).sum();
    let deaths: usize = games.iter().map(|g| g.deaths.len()).sum();
    let by_el: usize = games.iter().map(|g| g.deaths.iter().filter(|d| d.2 == Some(aoe_core::UnitKind::Elephant)).count()).sum();
    let by_lion: usize = games.iter().map(|g| g.deaths.iter().filter(|d| d.2 == Some(aoe_core::UnitKind::Lion)).count()).sum();
    let el_job: usize = games.iter().map(|g| g.deaths.iter().filter(|d| d.1 == "elephant").count()).sum();
    let maps_el_death = games.iter().filter(|g| g.deaths.iter().any(|d| d.2 == Some(aoe_core::UnitKind::Elephant) || d.1 == "elephant")).count();
    println!(
        "{name} (both sides): Tool Age on {}/{} map-sides, time mean {} median {} (best {}, worst {}), food mean {:.0}, BS {:.2}, BG {:.2}",
        times.len(),
        sides.len(),
        mmss(times.iter().sum::<f32>() / times.len().max(1) as f32),
        mmss(sorted.get(sorted.len() / 2).copied().unwrap_or(0.0)),
        mmss(sorted.first().copied().unwrap_or(0.0)),
        mmss(sorted.last().copied().unwrap_or(0.0)),
        sides.iter().map(|s| s.food).sum::<f32>() / n,
        bs_mean,
        bg_mean
    );
    println!(
        "  side 0 only: elephant lures: {all_lures} on {lured_maps}/{} maps ({:.2} per map); villager deaths {deaths} ({:.2}/map): next to an elephant {by_el}, lion {by_lion}, job 'elephant' {el_job}; maps with an elephant death {maps_el_death}/{}; deaths per lure {:.2}",
        games.len(),
        all_lures as f32 / games.len() as f32,
        deaths as f32 / games.len() as f32,
        games.len(),
        if all_lures > 0 { by_el.max(el_job) as f32 / all_lures as f32 } else { 0.0 }
    );
    let per: Vec<String> = games
        .iter()
        .filter(|g| !g.deaths.is_empty())
        .map(|g| {
            let d: Vec<String> = g.deaths.iter().map(|(t, j, k)| format!("{} {j}{}", mmss(*t), k.map_or(String::new(), |k| format!("/{k:?}")))).collect();
            format!("{}:[{}]", g.seed, d.join(", "))
        })
        .collect();
    if !per.is_empty() {
        println!("  deaths per map: {}", per.join(" "));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let maps: u64 = arg(&args, "--maps", 32);
    let n: usize = arg(&args, "--n", 24);
    let model: String = arg(&args, "--model", "target/age_model.bpk".to_string());
    let greedy = !args.iter().any(|a| a == "--sampled");
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    let seeds: Vec<u64> = (1..=maps).collect();
    let new_games = || -> Vec<Game> {
        seeds
            .par_iter()
            .map(|&s| {
                let mut g = Game::new(s, n, [None; SIDES], dat.as_ref());
                g.track_deaths = true;
                g
            })
            .collect()
    };
    let cfg = PpoConfig { hidden: 128, ..Default::default() };
    let mut ppo = SpatialPpo::new(
        cfg,
        SCALAR_OBS,
        GRID_C,
        GRID,
        N_VERBS,
        Verb::BuildBS as usize,
        Verb::BuildBG as usize,
        Device::flex(),
    );
    let script_only = args.iter().any(|a| a == "--script-only");
    if !script_only {
        let loaded = ppo.model().clone().load_file(model.trim_end_matches(".bpk"));
        ppo.set_model(loaded);
    }
    let t0 = std::time::Instant::now();
    if !script_only {
        let mut pol = new_games();
        play(&mut pol, Some(&mut ppo), greedy);
        report(&format!("policy ({}, {model})", if greedy { "greedy" } else { "sampled" }), &pol);
    }
    let mut scr = new_games();
    play(&mut scr, None, true);
    report("script", &scr);
    println!("{:.1} min", t0.elapsed().as_secs_f64() / 60.0);
}
