//! Plays the saved fight policy against itself and tells what happens in each game: a
//! line per minute per side (villagers, soldiers, buildings, stock, kills), then how it ended.
//!
//!   PLAN_NET=target/plan_net.bpk PLAN_TOPK=5 cargo run --release -p aoe-rl --bin eval_fight -- \
//!       [--n 6] [--maps 64] [--model target/fight_model.bpk] [--eps 0] [--max-min 60] [--res low] [--replays DIR]
//!
//! `--lesson all` plays every lesson (one summary line each), `--lesson age_easy,age` those
//! lessons; `--lesson berries|bg|...` plays that lesson instead (`envs::lessons`): actions sampled as
//! in training but the build cell the most likely one (`--sample`: the cell sampled too), and
//! tells per side where the Granary went and the score. `--replays DIR` also writes each
//! lesson game as `DIR/<lesson>_<n>.json`, to watch in the game:
//! `cargo run --release -p aoe-client -- --replay DIR` (or one file).

use aoe_core::{PlayerId, UnitKind, World};
use aoe_rl::entity_ppo::EntityPpo;
use aoe_rl::envs::fight::{DIMS, Game, MASK, OBS, Opponent, heads, start, verb_name};
use aoe_rl::envs::lessons::Lesson;
use aoe_rl::ppo::PpoConfig;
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
        "dân {vils:2} lính {mil:2} nhà {blds:3} | khai thác {:5.0} | thịt {:4.0} gỗ {:4.0} | giết dân {:2} lính {:2} nhà {:2} | đời {:?} điểm {}",
        aoe_rl::envs::fight::gathered(w, p),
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
        // `all`: every lesson but the full game, one summary line each.
        let all = args[i + 1] == "all";
        let lessons: Vec<Lesson> = if all {
            aoe_rl::envs::lessons::LESSONS.iter().copied().filter(|&l| l != Lesson::Full).collect()
        } else {
            args[i + 1]
                .split(',')
                .map(|l| Lesson::parse(l.trim()).unwrap_or_else(|| panic!("--lesson {l}: all, or some of berries, bg, scout, wood, bs, herd, hunt_easy, hunt, elephant, age_easy, age_mid, age, farm, farm_age, farm_full, eco")))
                .collect()
        };
        // More than one: a summary line each, as `all`.
        let all = all || lessons.len() > 1;
        let greedy_cells = !args.iter().any(|a| a == "--sample");
        println!("{n} ván mỗi bài, lệnh bốc như lúc train, ô xây {}, ô đi bốc theo xác suất", if greedy_cells { "chọn ô tốt nhất" } else { "cũng bốc theo xác suất" });
        let replays: Option<std::path::PathBuf> = args.iter().position(|a| a == "--replays").map(|i| args[i + 1].clone().into());
        if let Some(dir) = &replays {
            std::fs::create_dir_all(dir).expect("--replays: cannot create the folder");
        }
        for lesson in lessons {
            let e = aoe_rl::envs::lesson_eval::eval_lesson(lesson, n, maps, &model, dat.as_ref(), greedy_cells);
            if let Some(dir) = &replays {
                let tag = args[i + 1].split(',').find(|l| Lesson::parse(l.trim()) == Some(lesson)).map_or_else(|| format!("{lesson:?}").to_lowercase(), |l| l.trim().to_string());
                for (k, r) in e.replays.iter().enumerate() {
                    let path = dir.join(format!("{tag}_{:02}.json", k + 1));
                    std::fs::write(&path, serde_json::to_string(r).unwrap()).expect("--replays: cannot write");
                }
            }
            if all {
                println!("{:<11} {}", lesson.name(), e.summary());
            } else {
                println!("bài {}", lesson.name());
                print!("{}", e.rows_text());
                println!("tổng: {}", e.summary());
            }
        }
        if let Some(dir) = &replays {
            println!("replay đã ghi vào {}; xem: cargo run --release -p aoe-client -- --replay {}", dir.display(), dir.display());
        }
        return;
    }
    let replays: Option<std::path::PathBuf> = args.iter().position(|a| a == "--replays").map(|i| args[i + 1].clone().into());
    if let Some(dir) = &replays {
        std::fs::create_dir_all(dir).expect("--replays: cannot create the folder");
    }
    let reports: Vec<String> = (0..n)
        .into_par_iter()
        .map(|i| {
            let seed = 1 + (i as u64 * 37) % maps;
            let cfg = PpoConfig { hidden: 128, ..Default::default() };
            let mut ppo = EntityPpo::new(cfg, DIMS, heads(), Device::flex());
            ppo.eps = eps;
            aoe_rl::envs::fight::load_model(&mut ppo, &model);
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
            if let (Some(dir), Some(r)) = (&replays, g.replay()) {
                let mut r = r.clone();
                r.game_id = i as u64 + 1;
                r.note = format!("ván đầy đủ {} (bản đồ {seed})", i + 1);
                std::fs::write(dir.join(format!("full_{:02}.json", i + 1)), serde_json::to_string(&r).unwrap()).expect("--replays: cannot write");
            }
            out
        })
        .collect();
    for r in reports {
        println!("{r}");
    }
    if let Some(dir) = &replays {
        println!("replay đã ghi vào {}; xem: cargo run --release -p aoe-client -- --replay {}", dir.display(), dir.display());
    }
}

