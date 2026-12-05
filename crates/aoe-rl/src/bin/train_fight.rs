//! PPO for `ĐánhNhau1` (`envs::fight`): two Palmyra sides, every age open, kill everything to win.
//!
//! `cargo run --release -p aoe-rl --bin train_fight -- --minutes 600 --envs 16 --bot 0.5`
//! - `--bot F`: share of games against the engine's `ScriptedAi` (the rest is self-play).
//! - `--load PATH`: start from a saved model (`.bpk`).
//! - `--fast-bonus B --fast-min M`: a win pays `1 + B·max(0, 1 − minutes/M)` (default 0.5, 60);
//!   a loss stays −1.
//! - `--res low|medium|high|default`: starting resources (default low: 200 food, 200 wood,
//!   100 stone, as the original's Low setting).
//! - `--lessons berries,granary,scout,wood,bs,herd,hunt_easy,hunt,elephant,farm,farm_age,farm_full,eco,full`: the curriculum (`envs::lessons`, this by default; the age lessons `age_easy,age_mid,age`, which pay for the age itself, are left out);
//!   `--full F` the share of full games (default 0.3), the other lessons split the rest, a
//!   lesson done well less often. `--lessons full` is the full game only.
//! - `--cap-min N`: a full game ends as a draw (result 0) after N game minutes (default 0:
//!   no cap, it lasts until a side is defeated or has no way left).
//! - `--gather W`: full-game economy reward per 100 resources brought home more than the
//!   enemy (default 0.05; 0 = only the result), kept, not paid back at the end.
//! - `--gather-vs-enemy 0|1`: the economy reward less the enemy's gathering (1, default:
//!   zero-sum) or own gathering only (0: the economy stage, the sides do not fight yet).
//! - `--age-tool A`, `--age-bronze B`: full-game reward, kept, when the Tool / Bronze Age is
//!   done (default 1 and 1.5; 1 is the reward of 2000 resources gathered at `--gather 0.05`).
//! - `--explore-cap P`: only the first P% of the map newly explored counts (default 10).
//! - `--explore W`: full-game reward per 1% of the map newly explored, own only, kept (default
//!   0.01: the whole map opened pays 1, as the Tool Age).
//! - `--wood-cap1 N`, `--wood-cap2 N`: wood counted in full in the Stone / Tool Age (350,
//!   750), `--wood-over W` after (0.1); `--gold2 W`: gold in the Tool Age (0.2). The age
//!   counted is the next one once its research has started.
//! - `--drop W`: full-game reward per 1000 of short trips (amount brought home × how much
//!   less than 10 tiles it was carried, weighed by age like the gathering), kept (default 0.05).
//! - `--vil-cap1 N`: the villager cap before the Bronze Age (default 16: Palmyra goes up with
//!   about that, and makes none more from the Tool to the Bronze Age); `--vil-cap` after.
//! - `--vil W`, `--vil-cap N`: full-game reward per villager alive beyond the 3 at the start,
//!   up to N, kept (default 0.05, 25).
//! - `--kill W`: full-game reward per 100 of value (cost) of enemy units and buildings
//!   destroyed less own losses, kept (default 0.03).
//! - `--win W`: weight of the full game's result in the reward (default 1; 0: economy only).
//!   The win/loss statistics are not scaled.
//! - `--gamma G`: discount per decision (default 0.997, ~330 decisions, a few game minutes):
//!   with the economy reward kept and G = 1, dragging a game on would pay more than winning.
//! - `--eval-every MIN` (default 10, 0 = off), `--eval-n N` (default 20): every MIN minutes,
//!   N games of each placement lesson on (`bg`, `bs`) with the build cell the most likely
//!   one, on a thread of their own (`envs::lesson_eval`); printed and written to
//!   `<csv-out>_eval.csv`.
//! - `--try "A,B,..."`, `--try-share S`: targeted exploration: a share S (default 0.1) of the
//!   choice goes to the named actions whenever one is legal (names as `verb_by_name`: "house",
//!   "BS", "BG", "BM", "BF", "tool age", "train villager", ...), counted in the PPO ratio as `--eps`.
//! - `--build-cost F` (default 1): each building placed costs F × the gathering reward of its
//!   cost, so a drop site pays only through the shorter trips it brings.
//! - `--try "BG"`: Granary building tried, and every one put at a random spot by a berry patch
//!   without one whatever cell was picked (imitated); called off when there is none.
//! - `--try "force 3 BE first two age"`: in the Stone and Tool Ages, 3 houses built as soon as
//!   the wood is there, one at a time, by the villager nearest the TC (the house script; imitated).
//! - `--try "scout first BG"`: at the start the villagers fan out (a sector each) till a berry
//!   patch is found, then the nearest builds a Granary by it, the rest let go (imitated).
//! - `--try "BG2 after BS"`: a second Granary is called off while there is no Storage Pit.
//! - `--try "force BS"`: no Storage Pit yet, the wood there and house room for more than 2
//!   more villagers: one is built at once by the forest (a woodcutter taken; imitated).
//! - `--try "smart BE"`: House building tried, and every House (the policy's or the house
//!   script's) put at least 4 tiles (a farm and a lane) from the Town Centre (imitated).
//! - `--try "first berry"`: the first 6 villagers asked once berries are known go to the
//!   berry patch nearest home, whatever the policy picked (a build or script verb let through).
//! - `--try "BB tool age"`: a Barracks the policy builds in the Stone Age is called off.
//! - `--try "first BS"`: the Storage Pit tried, and the policy's first one called off before
//!   any Granary, else put right by the forest whatever cell it picked (the spot imitated).
//! - `--sil S`: self-imitation (default 0.1 with `--try`, else 0): a pick exploration made
//!   that paid off is learnt into the policy itself, so it stays once `--try` is dropped.
//! - `--imitate C`: the scripts' orders (the elephant hunt) turned into each unit's own action
//!   and imitated after each update, weight C (off by default).
//! - `--eps E`: epsilon exploration on the verb head (default 0.05): a share E of the choice is
//!   uniform over the legal verbs.
//! - `--demos DIR`: first learn by imitation from the games a person played in the client
//!   (`demo_starts`, then `aoe-client --play`; `DIR` default there `demos/played`), `--bc-epochs N`
//!   passes over them (default 5; 0: only list what each game teaches and stop); `--bc-only`:
//!   save the model after it (to `--model-out`) and stop.
//! - `--stream PORT`: live page on http://127.0.0.1:PORT/ (8 games, P1's view).
//! Writes the model after every update (`--model-out`, default `target/fight_model`) and a
//! CSV log (`--csv-out`, default `target/train_fight.csv`).

use aoe_rl::entity_ppo::EntityPpo;
use aoe_rl::envs::fight::{AsyncFightEnv, DIMS, N_VERBS, STEP_BASE, Verb, heads, verb_name};
use aoe_rl::envs::lessons::{Curriculum, LESSONS, Lesson, N_LESSONS};
use aoe_rl::ppo::PpoConfig;
use aoe_rl::vecenv::Episode;
use burn::module::Module;
use burn::tensor::Device;
use std::io::Write;
use std::time::Instant;

fn arg<T: std::str::FromStr>(args: &[String], name: &str, def: T) -> T {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(def)
}

fn main() {
    // The gazelle hunt script's planner (`--gazelle-planner`): `spot` (default: a rule, no
    // copy of the world run ahead; a push it stalls on, away from home, is handed to the learnt
    // planner's best tried one by one), `spot-only` (the rule alone: cheapest, shot where stalled), `net` (the
    // learnt planner's best `--plan-topk K`, default 5, tried on copies of the world), `full`
    // (every way tried; slowest). Trying ways takes the CPU the policy needs.
    {
        let a: Vec<String> = std::env::args().collect();
        let mode: String = arg(&a, "--gazelle-planner", "spot".to_string());
        let k: String = arg(&a, "--plan-topk", "5".to_string());
        let net: String = arg(&a, "--plan-net", "target/plan_net.bpk".to_string());
        if std::env::var("PLAN_NET").is_err() && std::env::var("PLAN_FAST").is_err() {
            // SAFETY: at the start of main, before any other thread.
            unsafe {
                match mode.as_str() {
                    "spot-only" => std::env::set_var("PLAN_FAST", "spot"),
                    "spot" => {
                        std::env::set_var("PLAN_FAST", "spot");
                        // A push the rule stalls on is handed to the learnt planner's best.
                        if std::path::Path::new(&net).exists() {
                            std::env::set_var("PLAN_NET", &net);
                            std::env::set_var("PLAN_TOPK", &k);
                        }
                    }
                    "net" if std::path::Path::new(&net).exists() => {
                        std::env::set_var("PLAN_NET", &net);
                        std::env::set_var("PLAN_TOPK", &k);
                    }
                    _ => {}
                }
            }
        }
        let tag = aoe_rl::envs::hunt_group::planner_tag();
        let handed = if tag == "spot" && std::env::var("PLAN_NET").is_ok() { " (stalled pushes handed to the learnt planner)" } else { "" };
        println!("gazelle planner: {tag}{handed}");
    }
    let args: Vec<String> = std::env::args().collect();
    let minutes: f64 = arg(&args, "--minutes", 60.0);
    let n_envs: usize = arg(&args, "--envs", 16);
    let maps: u64 = arg(&args, "--maps", 64);
    let bot: f32 = arg(&args, "--bot", 0.5);
    let seed: u64 = arg(&args, "--seed", 1);
    let res: String = arg(&args, "--res", "low".to_string());
    aoe_rl::envs::fight::RES_LEVEL.store(aoe_rl::envs::fight::parse_res(&res), std::sync::atomic::Ordering::Relaxed);
    println!("starting resources: {res}");
    let fast_bonus: f32 = arg(&args, "--fast-bonus", 0.5);
    let fast_min: f32 = arg(&args, "--fast-min", 60.0);
    aoe_rl::envs::fight::FAST_BONUS.store(fast_bonus.to_bits(), std::sync::atomic::Ordering::Relaxed);
    aoe_rl::envs::fight::FAST_REF_TICKS.store((fast_min * 60.0 * 30.0) as u64, std::sync::atomic::Ordering::Relaxed);
    let cap_min: f32 = arg(&args, "--cap-min", 0.0);
    aoe_rl::envs::fight::CAP.store((cap_min * 60.0 * 30.0) as u64, std::sync::atomic::Ordering::Relaxed);
    if cap_min > 0.0 {
        println!("full games end as a draw after {cap_min} min");
    }
    let gather: f32 = arg(&args, "--gather", 0.05);
    aoe_rl::envs::fight::GATHER_SHAPE.store(gather.to_bits(), std::sync::atomic::Ordering::Relaxed);
    let vs_enemy = arg(&args, "--gather-vs-enemy", 1u8) != 0;
    aoe_rl::envs::fight::GATHER_VS_ENEMY.store(vs_enemy, std::sync::atomic::Ordering::Relaxed);
    println!("economy reward {gather} per 100 resources brought home{}", if vs_enemy { " (less the enemy's)" } else { " (own only)" });
    let (age_tool, age_bronze): (f32, f32) = (arg(&args, "--age-tool", 1.0), arg(&args, "--age-bronze", 1.5));
    aoe_rl::envs::fight::AGE_TOOL.store(age_tool.to_bits(), std::sync::atomic::Ordering::Relaxed);
    aoe_rl::envs::fight::AGE_BRONZE.store(age_bronze.to_bits(), std::sync::atomic::Ordering::Relaxed);
    println!("age reward: Tool {age_tool}, Bronze {age_bronze}");
    let explore: f32 = arg(&args, "--explore", 0.01);
    aoe_rl::envs::fight::EXPLORE_SHAPE.store(explore.to_bits(), std::sync::atomic::Ordering::Relaxed);
    let explore_cap: f32 = arg(&args, "--explore-cap", 10.0);
    aoe_rl::envs::fight::EXPLORE_CAP.store(explore_cap.to_bits(), std::sync::atomic::Ordering::Relaxed);
    println!("exploration reward {explore} per 1% of the map, the first {explore_cap}% newly explored only");
    {
        let mut ew = aoe_rl::envs::fight::ECO_WEIGHTS.write().unwrap();
        ew.wood_cap[0] = arg(&args, "--wood-cap1", ew.wood_cap[0]);
        ew.wood_cap[1] = arg(&args, "--wood-cap2", ew.wood_cap[1]);
        ew.over = arg(&args, "--wood-over", ew.over);
        ew.w[1][2] = arg(&args, "--gold2", ew.w[1][2]);
        ew.w[0][1] = arg(&args, "--wood1", ew.w[0][1]);
        ew.food_cap[0] = arg(&args, "--food-cap1", ew.food_cap[0]);
        println!("gathering by age (food, wood, gold, stone): {:?}, wood counted in full up to {:?}, food up to {:?}, then × {}", ew.w, ew.wood_cap, ew.food_cap, ew.over);
    }
    let drop: f32 = arg(&args, "--drop", 0.05);
    aoe_rl::envs::fight::DROP_SHAPE.store(drop.to_bits(), std::sync::atomic::Ordering::Relaxed);
    println!("short trip reward {drop} per 1000 of amount × (10 − tiles carried), weighed by age like the gathering");
    let vil: f32 = arg(&args, "--vil", 0.05);
    let vil_cap: u32 = arg(&args, "--vil-cap", 25);
    aoe_rl::envs::fight::VIL_SHAPE.store(vil.to_bits(), std::sync::atomic::Ordering::Relaxed);
    aoe_rl::envs::fight::VIL_CAP.store(vil_cap, std::sync::atomic::Ordering::Relaxed);
    let vil_cap1: u32 = arg(&args, "--vil-cap1", 16);
    aoe_rl::envs::fight::VIL_CAP_STONE.store(vil_cap1, std::sync::atomic::Ordering::Relaxed);
    println!("villager reward {vil} per villager alive beyond the first 3, up to {vil_cap1} before the Bronze Age (Stone and Tool), {vil_cap} from the Bronze Age");
    let build_cost: f32 = arg(&args, "--build-cost", 1.0);
    aoe_rl::envs::fight::BUILD_COST.store(build_cost.to_bits(), std::sync::atomic::Ordering::Relaxed);
    println!("building costs {build_cost} × the gathering reward of its resources (repaid only by what it brings)");
    let kill: f32 = arg(&args, "--kill", 0.03);
    aoe_rl::envs::fight::KILL_SHAPE.store(kill.to_bits(), std::sync::atomic::Ordering::Relaxed);
    println!("fight reward {kill} per 100 of value destroyed less value lost");
    let win_w: f32 = arg(&args, "--win", 1.0);
    aoe_rl::envs::fight::WIN_WEIGHT.store(win_w.to_bits(), std::sync::atomic::Ordering::Relaxed);
    println!("result × {win_w}: win 1 + {fast_bonus} × max(0, 1 − minutes / {fast_min}), loss −1");
    let model_out: String = arg(&args, "--model-out", "target/fight_model".to_string());
    let csv_out: String = arg(&args, "--csv-out", "target/train_fight.csv".to_string());
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    println!("dat: {}, envs {n_envs}, maps {maps}, bot share {bot}", dat.is_some());

    let cfg = PpoConfig {
        seed,
        n_steps: arg(&args, "--steps", 128),
        epochs: 3,
        minibatch: arg(&args, "--minibatch", 256),
        lr: arg(&args, "--lr", 3e-4),
        gamma: arg(&args, "--gamma", 0.997f32),
        lam: arg(&args, "--lam", 0.98f32),
        ent_coef: arg(&args, "--ent", 0.01f32),
        hidden: 128,
        ..Default::default()
    };
    println!("gamma {}, lambda {}", cfg.gamma, cfg.lam);
    let mut ppo = EntityPpo::new(cfg, DIMS, heads(), Device::flex());
    ppo.eps = arg(&args, "--eps", 0.05f32);
    // Targeted exploration: `--try "house,BS,BG,tool age" --try-share 0.1`.
    let tries: String = arg(&args, "--try", String::new());
    if !tries.trim().is_empty() {
        let mut boost = vec![false; aoe_rl::envs::fight::N_VERBS];
        for name in tries.split(',').map(str::trim).filter(|x| !x.is_empty()) {
            // "first BS": the Storage Pit tried, and the first one put by the script: called off
            // before any Granary, else right by the forest whatever cell was picked (imitated).
            let key = name.to_lowercase().replace([' ', '_', '-'], "");
            if key == "force3befirsttwoage" || key == "force3befirsttwoages" || key == "force3be" || key == "force3houses" {
                aoe_rl::envs::fight::HOOK_FORCE_HOUSES.store(true, std::sync::atomic::Ordering::Relaxed);
                println!("force 3 BE first two age: in the Stone and Tool Ages, 3 houses built as soon as the wood is there, one at a time (imitated)");
                continue;
            }
            if key == "scoutfirstbg" || key == "scoutbg" {
                aoe_rl::envs::fight::HOOK_SCOUT_BG.store(true, std::sync::atomic::Ordering::Relaxed);
                println!("scout first BG: at the start the villagers fan out till a berry patch is found, then the nearest builds a Granary by it (imitated)");
                continue;
            }
            if key == "bg2afterbs" || key == "nobg2" {
                aoe_rl::envs::fight::HOOK_BG2_AFTER_BS.store(true, std::sync::atomic::Ordering::Relaxed);
                println!("BG2 after BS: no second Granary before a Storage Pit");
                continue;
            }
            if key == "forcebs" {
                aoe_rl::envs::fight::HOOK_FORCE_BS.store(true, std::sync::atomic::Ordering::Relaxed);
                println!("force BS: no Storage Pit yet, the wood there and house room for more than 2 more villagers: one is built at once by the forest (imitated)");
                continue;
            }
            if key == "smartbe" || key == "smartbarracks" {
                aoe_rl::envs::fight::HOOK_SMART_BE.store(true, std::sync::atomic::Ordering::Relaxed);
                println!("smart BE: every House at least 4 tiles (a farm and a lane) from the Town Centre (imitated)");
                boost[aoe_rl::envs::fight::verb_by_name("BE").unwrap()] = true;
                continue;
            }
            if key == "firstberry" || key == "firstberries" {
                aoe_rl::envs::fight::HOOK_FIRST_BERRY.store(true, std::sync::atomic::Ordering::Relaxed);
                println!("first berry: the first 6 villagers asked once berries are known go to the patch nearest home and stay till it is picked clean (imitated)");
                continue;
            }
            if key == "bbtoolage" || key == "nobbstone" {
                aoe_rl::envs::fight::HOOK_BB_TOOL.store(true, std::sync::atomic::Ordering::Relaxed);
                println!("BB tool age: a Barracks in the Stone Age is called off");
                continue;
            }
            let name = if key == "firstbs" || key == "firststoragepit" {
                aoe_rl::envs::fight::HOOK_FIRST_BS.store(true, std::sync::atomic::Ordering::Relaxed);
                println!("first BS: the first Storage Pit called off before any Granary, else put right by the forest (imitated)");
                "BS"
            } else if key == "bg" {
                aoe_rl::envs::fight::HOOK_BG.store(true, std::sync::atomic::Ordering::Relaxed);
                println!("BG: every Granary put at a random spot by a berry patch without one, else called off (imitated)");
                "build granary"
            } else {
                name
            };
            let v = aoe_rl::envs::fight::verb_by_name(name).unwrap_or_else(|| panic!("--try: no action named {name:?}"));
            boost[v] = true;
        }
        ppo.boost = boost;
        ppo.boost_eps = arg(&args, "--try-share", 0.1f32);
        let names: Vec<String> = (0..aoe_rl::envs::fight::N_VERBS).filter(|&v| ppo.boost[v]).map(aoe_rl::envs::fight::verb_name).collect();
        println!("targeted exploration: {:.0}% of the choice to {names:?} when legal", ppo.boost_eps * 100.0);
    }
    ppo.sil = arg(&args, "--sil", if ppo.boost_eps > 0.0 { 0.1f32 } else { 0.0 });
    if ppo.sil > 0.0 {
        println!("self-imitation {}: what exploration picked and paid off is learnt by the policy itself", ppo.sil);
    }
    // The gazelle hunt verb only when asked for (its planner is costly).
    let gazelle = args.iter().any(|a| a == "--gazelle") || ppo.boost.get(aoe_rl::envs::fight::GAZELLE).copied().unwrap_or(false);
    aoe_rl::envs::fight::GAZELLE_ON.store(gazelle, std::sync::atomic::Ordering::Relaxed);
    println!("hunt gazelle: {}", if gazelle { "on" } else { "off (name it in --try, or --gazelle)" });
    // The scripts' orders (the elephant hunt) imitated by the policy, each unit's own action.
    let imitate: f32 = arg(&args, "--imitate", 0.0f32);
    if imitate > 0.0 {
        aoe_rl::envs::fight::IMITATE.store(true, std::sync::atomic::Ordering::Relaxed);
        println!("imitating the scripts' orders × {imitate}");
    }
    ppo.kl_coef = arg(&args, "--kl-coef", 0.0f32);
    let value_warmup: usize = arg(&args, "--value-warmup", 0);
    println!("epsilon (verb head) {}", ppo.eps);
    let mut loaded = false;
    if let Some(i) = args.iter().position(|a| a == "--load") {
        let p = args[i + 1].trim_end_matches(".bpk").to_string();
        if p == model_out.trim_end_matches(".bpk") {
            println!("WARNING: --load and --model-out both point to {p}; updates will overwrite it!");
        }
        aoe_rl::envs::fight::load_model(&mut ppo, &p);
        loaded = true;
        println!("loaded {p}");
    }
    let has_demos = args.iter().any(|a| a == "--demos");
    if let Some(i) = args.iter().position(|a| a == "--demos") {
        let dir = args.get(i + 1).cloned().unwrap_or_else(|| "demos/played".to_string());
        let bc_epochs: usize = arg(&args, "--bc-epochs", 5);
        let bc_click_weight: f32 = arg(&args, "--bc-click-weight", 4.0f32);
        println!("học bắt chước từ {dir} (click weight {bc_click_weight}):");
        let d = aoe_rl::envs::fight::load_demos(&dir, dat.as_ref());
        let kinds: Vec<String> = d.kinds.iter().map(|(k, n)| format!("{k} {n}")).collect();
        println!("tổng {} mẫu | {}", d.act.len(), kinds.join(", "));
        // `--bc-epochs 0`: only what the games teach, nothing learnt or saved.
        if bc_epochs == 0 {
            return;
        }
        if !d.act.is_empty() {
            let mut verb_weights = vec![1.0f32; N_VERBS];
            verb_weights[Verb::Click as usize] = bc_click_weight;
            let fmt_grp = |h: usize, t: usize| if t == 0 { "-".to_string() } else { format!("{:.0}%", h as f32 / t as f32 * 100.0) };
            for e in 0..bc_epochs {
                let (acc, per_verb) = ppo.bc_update(&d.obs, &d.mask, &d.act, &d.ret, &verb_weights, 1);
                let (sh, st) = per_verb[STEP_BASE..aoe_rl::envs::fight::GAZELLE].iter().fold((0usize, 0usize), |a, &(h, t)| (a.0 + h, a.1 + t));
                let (ch, ct) = per_verb[Verb::Click as usize];
                let (kh, kt) = per_verb[Verb::Keep as usize];
                println!(
                    "  lượt {}: đoán đúng lệnh {:.0}% (bước {}, click {}, giữ việc {})",
                    e + 1,
                    acc * 100.0,
                    fmt_grp(sh, st),
                    fmt_grp(ch, ct),
                    fmt_grp(kh, kt),
                );
            }
        }
        if args.iter().any(|a| a == "--bc-only") {
            ppo.model().clone().save_file(&model_out).expect("cannot save the model");
            println!("đã lưu {model_out}");
            return;
        }
    }
    if (loaded || has_demos) && ppo.kl_coef > 0.0 {
        ppo.freeze_reference();
        println!("kl anchor enabled: kl_coef = {}", ppo.kl_coef);
    }
    if value_warmup > 0 {
        println!("value warmup: {value_warmup} updates");
    }
    let min_batch: usize = arg(&args, "--min-batch", (n_envs / 2).clamp(1, 8));
    let wait_us: u64 = arg(&args, "--batch-wait-us", 1500);
    let stream = args.iter().position(|a| a == "--stream").map(|i| {
        let port = args.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(8765u16);
        let hub = aoe_rl::stream::StreamHub::start(port).expect("stream port in use");
        hub.set_labels("Thắng − thua (50 ván gần nhất)", "Tỉ lệ thắng (50 ván)");
        println!("live page: http://127.0.0.1:{}/", hub.port());
        hub
    });
    let lessons: String = arg(&args, "--lessons", "berries,granary,scout,wood,bs,herd,hunt_easy,hunt,elephant,farm,farm_age,farm_full,eco,full".to_string());
    let mut on = [false; N_LESSONS];
    for l in lessons.split(',') {
        on[Lesson::parse(l.trim()).unwrap_or_else(|| panic!("--lessons: berries, granary, scout, wood, bs, hunt_easy, hunt, elephant, age_easy, age_mid, age, farm, farm_age, farm_full, eco, full")).index()] = true;
    }
    let full_share: f32 = arg(&args, "--full", 0.3);
    let curriculum = Curriculum::new(on, full_share);
    println!("lessons: {}", LESSONS.iter().filter(|l| on[l.index()]).map(|l| l.name()).collect::<Vec<_>>().join(", "));
    let seeds: Vec<u64> = (1..=maps).collect();
    let eval_every: f64 = arg(&args, "--eval-every", 10.0);
    let eval_n: usize = arg(&args, "--eval-n", 20);
    let eval_lessons: Vec<Lesson> = [Lesson::Granary, Lesson::StoragePit].into_iter().filter(|l| on[l.index()] && eval_every > 0.0).collect();
    let eval_dat = std::sync::Arc::new(dat.clone());
    let eval_model = format!("{model_out}_eval");
    let eval_csv_path = format!("{}_eval.csv", csv_out.trim_end_matches(".csv"));
    let mut eval_csv = (!eval_lessons.is_empty()).then(|| {
        let mut f = std::fs::File::create(&eval_csv_path).unwrap();
        writeln!(f, "secs,samples,lesson,games,mean_score,summary").unwrap();
        let names: Vec<&str> = eval_lessons.iter().map(|l| l.name()).collect();
        println!("eval: {} every {eval_every} min, {eval_n} games each -> {eval_csv_path}", names.join(", "));
        f
    });
    let mut eval_job: Option<(std::thread::JoinHandle<Vec<aoe_rl::envs::lesson_eval::LessonEval>>, usize)> = None;
    let mut next_eval = eval_every * 60.0;
    let mut env = AsyncFightEnv::with_curriculum(n_envs, seeds, bot, seed, dat, stream.clone(), curriculum);
    let target = n_envs * ppo.cfg.n_steps;
    let mut csv = std::fs::File::create(&csv_out).unwrap();
    let lesson_cols: Vec<String> = LESSONS.iter().filter(|l| **l != Lesson::Full).map(|l| format!("{l:?}").to_lowercase()).collect();
    writeln!(csv, "update,samples,secs,games,win50,loss50,draw50,len50,bot_games,bot_wins,gathered10,vils10,tool_share,tool_min,killed,lost,entropy,approx_kl,clip_frac,explained_var,{}", lesson_cols.join(",")).unwrap();
    let mut eps: Vec<Episode> = Vec::new();
    let t0 = Instant::now();
    let (mut samples, mut upd) = (0usize, 0usize);
    // Script orders imitated since the last report, and how many of the last batch's verbs
    // the policy already picks most.
    let mut imit_seen = (0usize, 0.0f32);
    while t0.elapsed().as_secs_f64() < minutes * 60.0 {
        let (r, cs) = env.collect(&mut ppo, target, min_batch, wait_us, &mut eps);
        samples += r.rew.len();
        let was_warmup = ppo.value_only;
        ppo.value_only = upd < value_warmup;
        if was_warmup && !ppo.value_only {
            println!("value warmup finished at update {upd}");
        }
        let t = Instant::now();
        let st = ppo.update(&r);
        let shown = env.take_shown();
        let imit = (imitate > 0.0 && !ppo.value_only && !shown.is_empty()).then(|| {
            let obs: Vec<f32> = shown.iter().flat_map(|x| x.obs.iter().copied()).collect();
            let mask: Vec<bool> = shown.iter().flat_map(|x| x.mask.iter().copied()).collect();
            let act: Vec<_> = shown.iter().map(|x| x.act).collect();
            (shown.len(), ppo.imitate(&obs, &mask, &act, imitate))
        });
        let ppo_s = t.elapsed().as_secs_f64();
        if let Some(x) = imit {
            imit_seen.0 += x.0;
            imit_seen.1 = x.1;
        }
        upd += 1;
        let k = eps.len().min(50);
        let last = || eps.iter().rev().take(k);
        let frac = |f: &dyn Fn(&Episode) -> bool| last().filter(|e| f(e)).count() as f32 / k.max(1) as f32;
        let (win, loss, draw) = (frac(&|e| e.ret > 0.5), frac(&|e| e.ret < -0.5), frac(&|e| e.ret.abs() <= 0.5));
        let len = last().map(|e| e.len as f32).sum::<f32>() / k.max(1) as f32 / 60.0;
        let fr = env.full_report();
        let (lesson_avg, lesson_report) = {
            let c = env.curriculum.lock().unwrap();
            (c.avg, c.report())
        };
        writeln!(
            csv,
            "{upd},{samples},{:.0},{},{win:.3},{loss:.3},{draw:.3},{len:.2},{},{},{:.0},{:.1},{:.3},{:.2},{:.0},{:.0},{:.4},{:.5},{:.4},{:.4},{}",
            t0.elapsed().as_secs_f64(),
            eps.len(),
            fr.bot_games,
            fr.bot_wins,
            fr.gathered10,
            fr.vils10,
            fr.tool_share,
            fr.tool_min,
            fr.killed,
            fr.lost,
            st.entropy,
            st.approx_kl,
            st.clip_frac,
            st.explained_var,
            LESSONS.iter().filter(|l| **l != Lesson::Full).map(|l| format!("{:.3}", lesson_avg[l.index()])).collect::<Vec<_>>().join(",")
        )
        .unwrap();
        csv.flush().ok();
        if let Some(h) = &stream {
            h.push_metrics(upd, samples, t0.elapsed().as_secs_f64(), eps.len(), win - loss, win, st.entropy, st.approx_kl, st.clip_frac, st.explained_var, false);
            h.push_status("PPO", t0.elapsed().as_secs_f64(), &format!("upd {upd} | {samples} samples | {} full games | win {win:.2} loss {loss:.2} draw {draw:.2} | {lesson_report}", eps.len()));
        }
        if upd == 1 || upd % 5 == 0 {
            let v = env.take_verbs();
            let tot = v.iter().sum::<u64>().max(1) as f32;
            let mix: Vec<String> = (0..N_VERBS).filter(|&i| v[i] > 0).map(|i| format!("{} {:.0}%", verb_name(i), v[i] as f32 / tot * 100.0)).collect();
            println!(
                "{:>6.1} min upd {upd:>4} {samples:>8} samples {:>5} games | last50 win {win:.2} loss {loss:.2} draw {draw:.2} len {len:.1} min | ent {:.3} kl {:.4} clip {:.3} ev {:.2} | wait {:.1}s infer {:.1}s (b={:.1}) ppo {ppo_s:.1}s | {}",
                t0.elapsed().as_secs_f64() / 60.0,
                eps.len(),
                st.entropy,
                st.approx_kl,
                st.clip_frac,
                st.explained_var,
                cs.sim_wait_s,
                cs.infer_s,
                cs.infer_items as f64 / cs.infer_calls.max(1) as f64,
                mix.join(", ")
            );
            println!("         bài tập: {lesson_report}");
            // The policy's own probability (no exploration) of the actions tried more, and of
            // the elephant hunt, when legal: whether it learns them for real.
            let watch: Vec<usize> = (0..N_VERBS).filter(|&v| ppo.boost.get(v).copied().unwrap_or(false) || v == aoe_rl::envs::fight::Verb::Elephant as usize || v == aoe_rl::envs::fight::GAZELLE || v == aoe_rl::envs::fight::HOUSE || v == aoe_rl::envs::fight::SCOUT || v == aoe_rl::envs::fight::BG_SCRIPT || v == aoe_rl::envs::fight::LION || v == aoe_rl::envs::fight::WOOD).collect();
            let own: Vec<String> = watch
                .iter()
                .filter_map(|&v| ppo.own_prob.get(v).filter(|p| p.1 > 0).map(|p| format!("{} {:.1}% ({} lần)", verb_name(v), p.0 / p.1 as f64 * 100.0, p.1)))
                .collect();
            if !own.is_empty() || imit_seen.0 > 0 {
                println!(
                    "         tự học: xác suất riêng khi được phép: {} | bắt chước script: {} mẫu, mạng đã chọn đúng {:.0}%",
                    if own.is_empty() { "-".to_string() } else { own.join(", ") },
                    imit_seen.0,
                    imit_seen.1 * 100.0
                );
                imit_seen.0 = 0;
            }
            println!(
                "         ván đủ: thắng bot {}/{} | phút 10: khai thác {:.0}, dân {:.1} | lên đời công cụ {:.0}% (phút {:.1}) | phá {:.0}, mất {:.0}",
                fr.bot_wins,
                fr.bot_games,
                fr.gathered10,
                fr.vils10,
                fr.tool_share * 100.0,
                fr.tool_min,
                fr.killed,
                fr.lost
            );
        }
        if eval_job.as_ref().is_some_and(|j| j.0.is_finished()) {
            let (job, at) = eval_job.take().unwrap();
            if let (Ok(evals), Some(f)) = (job.join(), eval_csv.as_mut()) {
                for e in evals {
                    let l = e.lesson;
                    println!("  >> eval {} ({at} samples): {}", l.name(), e.summary());
                    writeln!(f, "{:.0},{at},{:?},{},{:.3},\"{}\"", t0.elapsed().as_secs_f64(), l, e.games.len(), e.mean_score(), e.summary()).unwrap();
                }
                f.flush().ok();
            }
        }
        if !eval_lessons.is_empty()
            && eval_job.is_none()
            && t0.elapsed().as_secs_f64() >= next_eval
        {
            next_eval += eval_every * 60.0;
            // A snapshot of its own: the model file is rewritten after every update.
            if Module::save_file(ppo.model().clone(), &eval_model).is_ok() {
                let (path, dat, ls) = (eval_model.clone(), std::sync::Arc::clone(&eval_dat), eval_lessons.clone());
                let job = std::thread::spawn(move || {
                    ls.iter().map(|&l| aoe_rl::envs::lesson_eval::eval_lesson(l, eval_n, maps, &path, dat.as_ref().as_ref(), true)).collect()
                });
                eval_job = Some((job, samples));
            }
        }
        if let Err(e) = Module::save_file(ppo.model().clone(), &model_out) {
            eprintln!("model not saved: {e:?}");
        }
    }
    println!("trained {samples} samples ({} games) in {:.1} min", eps.len(), t0.elapsed().as_secs_f64() / 60.0);
}
