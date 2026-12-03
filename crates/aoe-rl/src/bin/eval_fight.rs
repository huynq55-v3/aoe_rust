//! Plays the saved fight policy against itself and tells what happens in each game: a
//! line per minute per side (villagers, soldiers, buildings, stock, kills), then how it ended.
//!
//!   PLAN_NET=target/plan_net.bpk PLAN_TOPK=5 cargo run --release -p aoe-rl --bin eval_fight -- \
//!       [--n 6] [--maps 64] [--model target/fight_model.bpk] [--eps 0] [--max-min 60] [--res low]
//!
//! `--lesson berries|bg|...` plays that lesson instead (`envs::lessons`): actions sampled as
//! in training but the build cell the most likely one (`--sample`: the cell sampled too), and
//! tells per side where the Granary went and the score.

use aoe_core::{PlayerId, UnitKind, World};
use aoe_rl::entity_ppo::EntityPpo;
use aoe_rl::envs::fight::{DIMS, Game, MASK, OBS, Opponent, heads, start, verb_name};
use aoe_rl::envs::lessons::Lesson;
use aoe_rl::ppo::PpoConfig;
use burn::module::Module;
use burn::tensor::Device;
use rayon::prelude::*;
use std::collections::BTreeMap;

fn arg<T: std::str::FromStr>(args: &[String], name: &str, def: T) -> T {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(def)
}

/// One side at one moment.
fn snapshot(w: &World, p: PlayerId) -> String {
    let live = |f: &dyn Fn(UnitKind) -> bool| w.entities.iter().filter(|e| e.owner == p && !e.is_dying() && !e.is_carcass && f(e.kind)).count();
    let vils = live(&|k| k == UnitKind::Villager);
    let mil = live(&|k| k.is_mobile() && k != UnitKind::Villager && !k.is_artifact());
    let blds = live(&|k| k.is_building());
    let pl = w.player(p);
    let r = pl.resources;
    let s = &pl.stats;
    format!(
        "dân {vils:2} lính {mil:2} nhà {blds:3} | thịt {:4.0} gỗ {:4.0} | giết dân {:2} lính {:2} nhà {:2} | đời {:?} điểm {}",
        r.food,
        r.wood,
        s.villagers_killed,
        s.units_killed - s.villagers_killed,
        s.buildings_destroyed,
        pl.age,
        pl.score.total
    )
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: usize = arg(&args, "--n", 6);
    let maps: u64 = arg(&args, "--maps", 64);
    let eps: f32 = arg(&args, "--eps", 0.0);
    let max_min: u64 = arg(&args, "--max-min", 60);
    let res: String = arg(&args, "--res", "low".to_string());
    aoe_rl::envs::fight::RES_LEVEL.store(aoe_rl::envs::fight::parse_res(&res), std::sync::atomic::Ordering::Relaxed);
    println!("starting resources: {res}");
    let model: String = arg(&args, "--model", "target/fight_model.bpk".to_string());
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    println!("model {model}, {n} games, eps {eps}, dat {}", dat.is_some());

    if let Some(i) = args.iter().position(|a| a == "--lesson") {
        let lesson = Lesson::parse(&args[i + 1]).expect("--lesson: berries, bg, wood, eco");
        let greedy_cells = !args.iter().any(|a| a == "--sample");
        eval_lesson(lesson, n, maps, &model, dat.as_ref(), greedy_cells);
        return;
    }
    let reports: Vec<String> = (0..n)
        .into_par_iter()
        .map(|i| {
            let seed = 1 + (i as u64 * 37) % maps;
            let cfg = PpoConfig { hidden: 128, ..Default::default() };
            let mut ppo = EntityPpo::new(cfg, DIMS, heads(), Device::flex());
            ppo.eps = eps;
            let m = ppo.model().clone().load_file(model.trim_end_matches(".bpk"));
            ppo.set_model(m);
            let mut g = Game::new(start(seed, dat.as_ref()), seed, Opponent::Policy);
            let (mut o, mut mk) = (vec![0.0; OBS], vec![false; MASK]);
            let mut out = format!("=== ván {} (bản đồ {seed}) ===\n", i + 1);
            let mut next_min = 1u64;
            let mut built: [BTreeMap<String, u32>; 2] = Default::default();
            while !g.done && g.w.tick < max_min * 60 * 30 {
                g.ask_reward();
                g.obs(&mut o, &mut mk);
                let a = ppo.act_probs(&o, &mk, false).0[0];
                let name = verb_name(a.verb);
                if name.starts_with("build") || name.starts_with("train") || name.starts_with("research") {
                    *built[g.cur].entry(name).or_insert(0) += 1;
                }
                g.act(a);
                while g.w.tick >= next_min * 60 * 30 && next_min % 2 == 0 || g.w.tick >= next_min * 60 * 30 {
                    if next_min % 2 == 0 {
                        for s in 0..2 {
                            out += &format!("  {:2}' P{} {}\n", next_min, s + 1, snapshot(&g.w, PlayerId(s as u8 + 1)));
                        }
                    }
                    next_min += 1;
                }
            }
            let t = g.w.tick / 30;
            out += &format!("  -- kết thúc {}:{:02}: ", t / 60, t % 60);
            match g.w.winner {
                Some(p) if p.0 == 0 => out += "hòa (cả hai hết đường)\n",
                Some(p) => {
                    let loser = PlayerId(3 - p.0);
                    let has_bld = g.w.entities.iter().any(|e| e.owner == loser && !e.is_dying() && e.kind.is_building() && e.is_completed());
                    out += &format!(
                        "P{} thắng ({})\n",
                        p.0,
                        if has_bld { "phe thua hết đường: còn nhà nhưng hết quân và hết tiền" } else { "phe thua mất hết công trình" }
                    );
                }
                None => out += &format!("chưa xong sau {max_min} phút\n"),
            }
            for s in 0..2 {
                out += &format!("  P{} cuối: {}\n  P{} lệnh xây/ra quân/nghiên cứu: {:?}\n", s + 1, snapshot(&g.w, PlayerId(s as u8 + 1)), s + 1, built[s]);
            }
            out
        })
        .collect();
    for r in reports {
        println!("{r}");
    }
}

/// Plays `n` games of `lesson` and tells, per side, where the Granary went and the score.
fn eval_lesson(lesson: Lesson, n: usize, maps: u64, model: &str, dat: Option<&aoe_assets::DatFile>, greedy_cells: bool) {
    println!("bài {}, {} ván, lệnh bốc như lúc train, ô xây {}", lesson.name(), n, if greedy_cells { "chọn ô tốt nhất" } else { "cũng bốc theo xác suất" });
    // (distance from the Granary's centre to the nearest bush, the TC's, score) per side.
    let rows: Vec<Vec<(Option<f32>, f32, f32)>> = (0..n)
        .into_par_iter()
        .map(|i| {
            let seed = 1 + (i as u64 * 37) % maps;
            let cfg = PpoConfig { hidden: 128, ..Default::default() };
            let mut ppo = EntityPpo::new(cfg, DIMS, heads(), Device::flex());
            ppo.eps = 0.0;
            ppo.greedy_cells = greedy_cells;
            let m = ppo.model().clone().load_file(model.trim_end_matches(".bpk"));
            ppo.set_model(m);
            let mut w = start(seed, dat);
            lesson.setup(&mut w, &mut aoe_rl::rng::Rng::new(seed ^ 0x5eed));
            let bushes: Vec<glam::Vec2> = w.entities.iter().filter(|e| e.kind == UnitKind::BerryBush).map(|e| e.pos).collect();
            let mut g = Game::with_lesson(w, seed, Opponent::Policy, lesson);
            let (mut o, mut mk) = (vec![0.0; OBS], vec![false; MASK]);
            let mut first_bg: [Option<glam::Vec2>; 2] = [None; 2];
            while !g.done {
                g.ask_reward();
                g.obs(&mut o, &mut mk);
                let a = ppo.act_probs(&o, &mk, false).0[0];
                g.act(a);
                for s in 0..2 {
                    if first_bg[s].is_none() {
                        first_bg[s] = g.w.entities.iter().find(|e| e.owner == PlayerId(s as u8 + 1) && e.kind == UnitKind::Granary).map(|e| e.pos);
                    }
                }
            }
            (0..2)
                .map(|s| {
                    let p = PlayerId(s as u8 + 1);
                    let tc = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).map_or(glam::Vec2::ZERO, |e| e.pos);
                    let mine: Vec<glam::Vec2> = bushes.iter().copied().filter(|b| b.distance(tc) < 20.0).collect();
                    let near = |x: glam::Vec2| mine.iter().map(|b| b.distance(x)).fold(f32::MAX, f32::min);
                    (first_bg[s].map(near), near(tc), g.sides[s].result.unwrap_or(0.0))
                })
                .collect()
        })
        .collect();
    let mut all = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        for (s, &(bg, tc, sc)) in r.iter().enumerate() {
            let bg_txt = bg.map_or("không xây BG".to_string(), |d| format!("BG cách bụi gần nhất {d:4.1} ô"));
            println!("  ván {:2} P{}: {bg_txt} (TC cách {tc:4.1}) | điểm {sc:.2} = {:.0} thịt/phút", i + 1, s + 1, sc * 75.0);
            all.push((bg, sc));
        }
    }
    let k = all.len().max(1) as f32;
    let built: Vec<f32> = all.iter().filter_map(|a| a.0).collect();
    println!(
        "tổng: xây BG {}/{} | BG sát bụi (≤ 3 ô) {} | khoảng cách TB {:.1} ô | điểm TB {:.2} ({:.0} thịt/phút)",
        built.len(),
        all.len(),
        built.iter().filter(|&&d| d <= 3.0).count(),
        built.iter().sum::<f32>() / built.len().max(1) as f32,
        all.iter().map(|a| a.1).sum::<f32>() / k,
        all.iter().map(|a| a.1).sum::<f32>() / k * 75.0
    );
}
