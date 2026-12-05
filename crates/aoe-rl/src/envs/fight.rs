//! `ĐánhNhau1`: two Palmyra sides under the standard solo rules (Large Hill Country, up to the
//! Bronze Age, no walls or towers, Medium resources), playing until one side is defeated or
//! [`hopeless`]. Reward: a win pays +1 plus a fast-win bonus ([`win_reward`]), −1 loss,
//! 0 draw, plus an economy reward kept as it comes (not paid back at the end): [`GATHER_SHAPE`]
//! per 100 resources brought to a drop site, less the same for the enemy (zero-sum; or own
//! gathering only, [`GATHER_VS_ENEMY`]), and a reward once each for the Tool and the Bronze Age
//! ([`AGE_TOOL`], [`AGE_BRONZE`]), a light one per 1% of the map explored ([`EXPLORE_SHAPE`],
//! own only; weighed by age, [`ECO_WEIGHTS`]), the value of enemy units and buildings destroyed less own losses ([`KILL_SHAPE`]);
//! the result weighs [`WIN_WEIGHT`]. With a
//! discount below 1 (`train_fight --gamma`) it pays within a few game minutes.
//!
//! The policy commands each unit on its own (`docs/RL_DESIGN.md` §7.0g): `Hold`, `Move` to a
//! cell, `Click` (right-click) an entity of the list, build any building of `BUILD_KINDS` on a
//! cell, hand a villager and its 4 nearest to the elephant hunt script (`Verb::Elephant`), or `Keep` the current job; a building trains any
//! unit of `TRAIN_KINDS` or researches any tech of `TECHS` (ages included) the engine allows
//! there. A unit is asked when it goes idle, after a drop-off, when hit, on a timer, and a
//! building when its queue is empty. The actor sees only its side's
//! fog-honest belief; the critic also gets both sides' true networth.

use crate::entity_ppo::{Dims, EntityPpo, EntityRollout, F_VALID, Heads, UnitAction};
use crate::envs::hunt::as_player;
use crate::envs::lessons::{Curriculum, Lesson, N_LESSONS, Track};
use crate::rng::Rng;
use crate::skills::build::{has_spot_for_building, spot_for_building};
use crate::skills::{Belief, Cmds, Ctx, EmitStats, Skill};
use crate::stream::{FrameInfo, StreamHub};
use crate::vecenv::Episode;
use aoe_core::{CivChoice, CivId, Command, Entity, EntityId, EntityState, FogState, MapSize, PlayerId, ScriptedAi, UnitKind, World};
use glam::Vec2;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const SIDES: usize = 2;
/// Time scale of the clock feature (frames): 30 game minutes.
const TIME_SCALE: u64 = 30 * 60 * 30;

/// Fast-win bonus: a win at tick `t` pays `1 + bonus × max(0, 1 − t / ref)`; a loss stays −1
/// (so the losing side gains nothing by stalling). `train_fight --fast-bonus B --fast-min M`;
/// stored as `f32` bits.
pub static FAST_BONUS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f00_0000); // 0.5
pub static FAST_REF_TICKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(60 * 60 * 30);

/// Full-game length cap in frames; 0 = none (a game lasts until a side is defeated or
/// [`hopeless`]). At the cap the game is a draw (result 0). `train_fight --cap-min N` sets it.
pub static CAP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn capped(tick: u64) -> bool {
    let c = CAP.load(std::sync::atomic::Ordering::Relaxed);
    c > 0 && tick >= c
}

/// Full-game economy reward per 100 resources brought home (more than the enemy), stored as
/// `f32` bits; `train_fight --gather W` sets it, 0 turns it off.
pub static GATHER_SHAPE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3d4ccccd); // 0.05

/// Whether the economy reward subtracts the enemy's gathering (zero-sum; `train_fight
/// --gather-vs-enemy 0/1`). Off: each side is paid for its own gathering only, the cleaner
/// signal while the sides do not fight yet.
pub static GATHER_VS_ENEMY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Weight of the full game's result (win, loss, draw) in the reward, stored as `f32` bits
/// (`train_fight --win W`, default 1; 0 while only the economy is taught). The result kept
/// for the statistics is not scaled.
pub static WIN_WEIGHT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000); // 1.0

/// Full-game reward for reaching the Tool and the Bronze Age (kept, paid once when the age is
/// done), stored as `f32` bits (`train_fight --age-tool`, `--age-bronze`; default 1 and 1.5).
pub static AGE_TOOL: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000); // 1.0
pub static AGE_BRONZE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3fc0_0000); // 1.5

/// The age reward `p` has earned: [`AGE_TOOL`] from the Tool Age, plus [`AGE_BRONZE`] from the
/// Bronze Age.
fn age_reward(w: &World, p: PlayerId) -> f32 {
    let age = w.player(p).age;
    let f = |a: &std::sync::atomic::AtomicU32| f32::from_bits(a.load(std::sync::atomic::Ordering::Relaxed));
    (age >= aoe_core::Age::Tool) as u8 as f32 * f(&AGE_TOOL) + (age >= aoe_core::Age::Bronze) as u8 as f32 * f(&AGE_BRONZE)
}

/// Full-game reward per 1% of the map newly explored (since the start), own only, kept;
/// stored as `f32` bits (`train_fight --explore W`, default 0.01: light, to open the map).
pub static EXPLORE_SHAPE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3c23_d70a); // 0.01

/// Only this many percent of the map newly explored count for [`EXPLORE_SHAPE`] (about the
/// land around home: what is worth a villager's time early); stored as `f32` bits
/// (`train_fight --explore-cap P`, default 10).
pub static EXPLORE_CAP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x4120_0000); // 10

/// The exploration reward for `explored` percent of the map newly explored.
fn explore_reward(explored: f32) -> f32 {
    let f = |a: &std::sync::atomic::AtomicU32| f32::from_bits(a.load(std::sync::atomic::Ordering::Relaxed));
    f(&EXPLORE_SHAPE) * explored.clamp(0.0, f(&EXPLORE_CAP))
}

/// Full-game reward per 100 of value (what they cost) of enemy units and buildings destroyed,
/// less the same for the side's own losses (zero-sum), kept; stored as `f32` bits
/// (`train_fight --kill W`, default 0.03). Farms (they run out) are left out.
pub static KILL_SHAPE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3cf5c28f); // 0.03

/// What a unit or building of `p` is worth when lost: its cost (farms, which run out, and
/// artifacts are worth nothing).
fn loss_value(w: &World, p: PlayerId, k: UnitKind) -> f32 {
    if k == UnitKind::Farm || k.is_artifact() {
        return 0.0;
    }
    let c = w.unit_cost(p, k);
    c.food + c.wood + c.gold + c.stone
}

/// Full-game gathering weights by age (`ECO_WEIGHTS`): what a resource brought home is worth
/// times `GATHER_SHAPE` per 100, by the age the side is in or researching (0 Stone, 1 Tool,
/// 2 Bronze), and per resource (food, wood, gold, stone). Wood counts in full only up to
/// `wood_cap` gathered in that age (enough for what the age needs), `over` after.
#[derive(Clone, Copy, Debug)]
pub struct EcoWeights {
    pub w: [[f32; 4]; 3],
    pub wood_cap: [f32; 3],
    /// Food counts in full only up to this much gathered in an age, `over` after.
    pub food_cap: [f32; 3],
    pub over: f32,
}

/// Stone Age: food, and wood (× 1.3) enough for houses, two Granaries, a Storage Pit, a
/// Barracks, and the Market and Stable (150 each) built as soon as the Tool Age comes (850). Tool Age: food, wood for Market, Stable, farms, houses (750), a little
/// gold. Bronze Age: food, wood, gold. Stone never (no walls or towers).
pub static ECO_WEIGHTS: std::sync::RwLock<EcoWeights> = std::sync::RwLock::new(EcoWeights {
    w: [[1.0, 1.3, 0.0, 0.0], [1.0, 1.0, 0.2, 0.0], [1.0, 1.0, 1.0, 0.0]],
    wood_cap: [850.0, 750.0, f32::INFINITY],
    // Stone Age: 13 villagers (to 16) × 75, the Tool Age's 500 and the Bronze Age's 800 (the
    // Market and Stable go up as soon as the Tool Age is reached, and the Bronze Age is
    // clicked at once), less the 200 at the start.
    food_cap: [2075.0, f32::INFINITY, f32::INFINITY],
    over: 0.1,
});

/// The age `p` gathers for: the one it is in, or the next once its research has started.
fn eco_phase(w: &World, p: PlayerId) -> usize {
    let pl = w.player(p);
    let age = pl.researching_age.map_or(pl.age, |a| a.max(pl.age));
    match age {
        aoe_core::Age::Stone => 0,
        aoe_core::Age::Tool => 1,
        _ => 2,
    }
}

/// What gathering `by_phase` (per age, per resource) is worth, before `GATHER_SHAPE`.
fn eco_value(by_phase: &[[f32; 4]; 3]) -> f32 {
    let ew = *ECO_WEIGHTS.read().unwrap();
    let mut v = 0.0;
    for (ph, got) in by_phase.iter().enumerate() {
        for r in 0..4 {
            let x = got[r];
            v += if r == 0 || r == 1 {
                let cap = if r == 0 { ew.food_cap[ph] } else { ew.wood_cap[ph] };
                ew.w[ph][r] * x.min(cap) + ew.over * (x - cap).max(0.0)
            } else {
                ew.w[ph][r] * x
            };
        }
    }
    v
}

/// Full-game reward per 1000 of short trips (`stats.short_trips`: amount brought home times
/// how much less than 10 tiles it was carried), weighed by age and resource like the
/// gathering (`ECO_WEIGHTS`, without the wood cap), kept, less the enemy's with
/// `GATHER_VS_ENEMY`; stored as `f32` bits (`train_fight --drop W`, default 0.05).
pub static DROP_SHAPE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3d4c_cccd); // 0.05

/// What short trips `by_phase` (per age, per resource) are worth, before `DROP_SHAPE`.
fn trips_value(by_phase: &[[f32; 4]; 3]) -> f32 {
    let ew = *ECO_WEIGHTS.read().unwrap();
    by_phase.iter().enumerate().map(|(ph, got)| (0..4).map(|r| ew.w[ph][r] * got[r]).sum::<f32>()).sum()
}

/// Full-game reward per villager alive beyond the 3 a side starts with (up to
/// [`VIL_CAP`]), kept, less the enemy's with `GATHER_VS_ENEMY`: a villager pays back in
/// minutes, too late for the credit to reach the houses and the training that made it;
/// stored as `f32` bits (`train_fight --vil W`, default 0.05).
pub static VIL_SHAPE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3d4c_cccd); // 0.05
/// Villagers beyond this many count for nothing more (`train_fight --vil-cap N`, default 25),
/// in the Bronze Age and after.
pub static VIL_CAP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(25);
/// Before the Bronze Age (Stone and Tool): about the villagers Palmyra goes up with, and none
/// more are made on the way from the Tool Age to the Bronze Age (`train_fight --vil-cap1 N`,
/// default 16).
pub static VIL_CAP_STONE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(16);

/// What building costs, as a share of the gathering reward (`GATHER_SHAPE` per 100 of the
/// buildings' cost, every building placed after the start, foundations included, never paid
/// back): a drop site is worth building only when the short trips and the faster gathering it
/// brings repay its wood (`train_fight --build-cost F`, stored as `f32` bits; 0 = free).
pub static BUILD_COST: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// `n` villagers' reward for a side in `age`.
fn vil_reward(n: u32, age: aoe_core::Age) -> f32 {
    let cap = if age < aoe_core::Age::Bronze { VIL_CAP_STONE.load(std::sync::atomic::Ordering::Relaxed) } else { VIL_CAP.load(std::sync::atomic::Ordering::Relaxed) };
    f32::from_bits(VIL_SHAPE.load(std::sync::atomic::Ordering::Relaxed)) * n.min(cap).saturating_sub(3) as f32
}

/// Resources `p` has brought to a drop site so far (counted at the drop, as the engine does).
pub fn gathered(w: &World, p: PlayerId) -> f32 {
    let r = w.player(p).stats.gathered;
    r.food + r.wood + r.gold + r.stone
}

/// The win reward at tick `t`.
pub fn win_reward(t: u64) -> f32 {
    let bonus = f32::from_bits(FAST_BONUS.load(std::sync::atomic::Ordering::Relaxed));
    let r = FAST_REF_TICKS.load(std::sync::atomic::Ordering::Relaxed).max(1);
    1.0 + bonus * (1.0 - t as f32 / r as f32).max(0.0)
}

pub const K: usize = 64;
const F_BASE: usize = 17 + UnitKind::ALL.len() + 1;
/// Extra per-entity features added after `F_BASE`: `(dx_home, dy_home, dist_home)`, then what an
/// own unit carries (one-hot food, wood, gold, stone, hunted meat; all 0 when empty): food
/// from bushes and farms goes to a Granary, hunted meat to a Storage Pit.
pub const EXTRA_F: usize = 8;
/// Per-entity features: 17 numbers, a one-hot over `UnitKind::ALL`, carcass flag, home offset, carried kind.
pub const F: usize = F_BASE + EXTRA_F;
pub const G: usize = 32;
pub const CELLS: usize = G * G;
/// Grid channels: own units, own buildings, enemy units, enemy buildings, trees, bushes and
/// farms, explored, the asked unit, gold, stone, wildlife and carcasses (hunted meat), own
/// drop sites for bush food (Granary, TC), own drop sites for wood/gold/stone/meat (Storage
/// Pit, TC).
pub const GC: usize = 13;
/// Scalars: 24 base, the age (one-hot), the techs of `TECHS` (1 done, the part done while
/// researching).
pub const S: usize = 24 + 4 + TECHS.len();
const P_BASE: usize = 4 + 2;
/// Fixed one-hot slots for the active lesson (critic only, keeps `P` stable across lessons).
pub const EXTRA_P: usize = 24;
/// Privileged (critic only): networths, enemy army, lesson flag + time left, lesson one-hot.
pub const P: usize = P_BASE + EXTRA_P;

/// The fixed verbs; builds, trains and researches follow at `BUILD_BASE`, `TRAIN_BASE`,
/// `RESEARCH_BASE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Verb {
    Hold,
    Move,
    Click,
    /// Hand the villager, with its 4 nearest, to the elephant hunt script (`ElephantHunt`,
    /// luring the elephant home); was the (never used) gazelle hunt verb, the same slot.
    Elephant,
    Keep,
}

/// Buildings a villager can place (walls, docks and wonders left out).
pub const BUILD_KINDS: [UnitKind; 13] = [
    UnitKind::House,
    UnitKind::StoragePit,
    UnitKind::Granary,
    UnitKind::Barracks,
    UnitKind::ArcheryRange,
    UnitKind::Stable,
    UnitKind::Market,
    UnitKind::Farm,
    UnitKind::WatchTower,
    UnitKind::Academy,
    UnitKind::GovernmentCenter,
    UnitKind::SiegeWorkshop,
    UnitKind::Temple,
];
/// Units a building can train (each at the building the engine says).
pub const TRAIN_KINDS: [UnitKind; 19] = [
    UnitKind::Villager,
    UnitKind::Clubman,
    UnitKind::Axeman,
    UnitKind::Slinger,
    UnitKind::ShortSwordsman,
    UnitKind::Bowman,
    UnitKind::ImprovedBowman,
    UnitKind::ChariotArcher,
    UnitKind::HorseArcher,
    UnitKind::ElephantArcher,
    UnitKind::Scout,
    UnitKind::Chariot,
    UnitKind::Cavalry,
    UnitKind::WarElephant,
    UnitKind::Camel,
    UnitKind::Hoplite,
    UnitKind::StoneThrower,
    UnitKind::Ballista,
    UnitKind::Priest,
];
/// DAT techs researched at a building (ages 101–103 at the TC); naval and the nameless
/// Academy techs left out. The engine (`research_blocker`) says which are open.
pub const TECHS: [u16; 77] = [
    101, 102, 103, // Town Center: ages
    63, 64, 65, 66, 77, // Barracks
    38, 56, 57, 59, 60, 61, // Archery Range
    68, 69, 70, 71, 78, 125, 126, // Stable
    73, 79, // Academy
    27, 36, 54, 58, // Siege Workshop
    18, 19, 20, 21, 22, 23, 24, 119, 120, // Temple
    40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 117, 122, // Storage Pit
    2, 11, 12, 13, 14, 15, 16, // Granary
    28, 30, 31, 32, 80, 81, 107, 108, 109, 110, 111, // Market
    34, 35, 37, 106, 112, 113, 114, 121, // Government Center
];
const N_CORE: usize = 5;
pub const BUILD_BASE: usize = N_CORE;
pub const TRAIN_BASE: usize = BUILD_BASE + BUILD_KINDS.len();
pub const RESEARCH_BASE: usize = TRAIN_BASE + TRAIN_KINDS.len();
/// A step of one tile, one verb per direction (added last, so older models grow into them).
pub const STEP_BASE: usize = RESEARCH_BASE + TECHS.len();
/// `(dx, dy)` in tiles, named by where they go on screen.
pub const STEPS: [(i32, i32, &str); 8] =
    [(-1, -1, "↑"), (0, -1, "↗"), (1, -1, "→"), (1, 0, "↘"), (1, 1, "↓"), (0, 1, "↙"), (-1, 1, "←"), (-1, 0, "↖")];
/// Hand the villager to the gazelle hunt script (`GazelleHunt`, pushing the herd home; its
/// planner should be the learnt one alone, `PLAN_NET` with `PLAN_TOPK=0`: trying ways on
/// copies of the world is far too slow beside training, `train_fight` sets it): the
/// last verb (added after the steps, so older models grow into it).
pub const GAZELLE: usize = STEP_BASE + STEPS.len();
/// Hand the villager to the house script (`Side::step_house`): a house near the TC, the wood
/// for it cut first when short. Legal only when the population is about full (`HOUSE_ROOM`).
pub const HOUSE: usize = GAZELLE + 1;
/// Hand the villager to the scout script (`skills::scout::Scout`: the unexplored tile nearest
/// in rings round home) for `SCOUT_FOR`; one scout at a time.
pub const SCOUT: usize = HOUSE + 1;
/// Hand the villager to the granary script (`Side::step_bg`): a Granary at a random good spot
/// by a known berry patch without one (`BG_NEAR`).
pub const BG_SCRIPT: usize = SCOUT + 1;
/// Hand the villager, with up to `LION_HELP` others near, to the lion fight script
/// (`Side::step_lion`): all strike the live lion in sight nearest it till it is down.
pub const LION: usize = BG_SCRIPT + 1;
/// Wood by home (`Side::home_tree`): in the Stone Age, the villager cuts a known tree within
/// `WOOD_NEAR` of the Town Centre, the one fewest own villagers cut (nearest it on a tie); a
/// single order, imitated, the villager then the policy's again.
pub const WOOD: usize = LION + 1;
pub const N_VERBS: usize = WOOD + 1;
/// How far short of its goal a walk stops (the engine's arrival range and the unit's size;
/// measured: a 2-tile walk goes 1.42).
const STOP_SHORT: f32 = 0.58;
/// Spatial verbs: Move, then one per building of `BUILD_KINDS` (cell-head order).
pub const N_SPATIAL: usize = 1 + BUILD_KINDS.len();

pub fn train_verb(k: UnitKind) -> usize {
    TRAIN_BASE + TRAIN_KINDS.iter().position(|&x| x == k).expect("not a trained kind")
}

pub fn build_verb(k: UnitKind) -> usize {
    BUILD_BASE + BUILD_KINDS.iter().position(|&x| x == k).expect("not a built kind")
}

pub fn research_verb(tech: u16) -> usize {
    RESEARCH_BASE + TECHS.iter().position(|&x| x == tech).expect("not a listed tech")
}

/// A short name for verb `v` (logs).
pub fn verb_name(v: usize) -> String {
    const CORE: [&str; N_CORE] = ["hold", "move", "click", "hunt elephant", "keep"];
    if v < BUILD_BASE {
        CORE[v].to_string()
    } else if v < TRAIN_BASE {
        format!("build {:?}", BUILD_KINDS[v - BUILD_BASE])
    } else if v < RESEARCH_BASE {
        format!("train {:?}", TRAIN_KINDS[v - TRAIN_BASE])
    } else if v < STEP_BASE {
        format!("tech {}", TECHS[v - RESEARCH_BASE])
    } else if v < GAZELLE {
        format!("bước {}", STEPS[v - STEP_BASE].2)
    } else if v == GAZELLE {
        "hunt gazelle".to_string()
    } else if v == HOUSE {
        "house script".to_string()
    } else if v == SCOUT {
        "scout script".to_string()
    } else if v == BG_SCRIPT {
        "BG script".to_string()
    } else if v == LION {
        "fight lion".to_string()
    } else {
        "wood by home".to_string()
    }
}

/// The verb named `name` (case and spaces ignored): a name from [`verb_name`] ("build
/// House", "train Villager", "tech 101"), a building alone ("house"), the players'
/// shorthands BS, BG, BE, BM, BL, BF (Storage Pit, Granary, Barracks, Market, Stable, Farm), or an age
/// ("tool age", "bronze age").
pub fn verb_by_name(name: &str) -> Option<usize> {
    let norm = |x: &str| x.to_lowercase().replace([' ', '_', '-'], "");
    let n = norm(name);
    let alias = match n.as_str() {
        "bs" => "buildstoragepit",
        "bg" => "buildgranary",
        "bgscript" | "granaryscript" => "bgscript",
        "lion" | "lions" | "fightlion" | "fightlions" | "killlion" => "fightlion",
        "wood" | "woodbyhome" | "homewood" | "chop" | "chopwood" => "woodbyhome",
        "be" => "buildhouse",
        "bb" => "buildbarracks",
        "bm" => "buildmarket",
        "bl" => "buildstable",
        "bf" => "buildfarm",
        "toolage" | "clicktoolage" | "researchtoolage" => "tech101",
        "bronzeage" | "clickbronzeage" | "researchbronzeage" => "tech102",
        "ironage" | "clickironage" => "tech103",
        "elephant" | "huntelephant" | "huntelephants" => "huntelephant",
        "gazelle" | "gazelles" | "huntgazelle" | "huntgazelles" | "deer" => "huntgazelle",
        "housescript" | "scripthouse" | "househelper" => "housescript",
        "scout" | "scoutscript" | "explore" => "scoutscript",
        other => other,
    };
    (0..N_VERBS).find(|&v| {
        let vn = norm(&verb_name(v));
        vn == alias || vn == format!("build{alias}") || vn == format!("train{alias}") || vn == format!("tech{alias}")
    })
}

/// Loads a saved model into `ppo`, growing older checkpoints into current `F` (1 feature fewer:
/// before hunted meat was told from other food; 5: before the carried kind; 8: before the home
/// offset too), `P`, step verbs and the gazelle hunt, house, scout, granary, lion and wood
/// script verbs (1 to 6 verbs fewer: before them; 14: before the steps too).
pub fn load_model(ppo: &mut crate::entity_ppo::EntityPpo, path: &str) {
    let hidden = ppo.cfg.hidden;
    let m = ppo.model().clone().load_growing(path.trim_end_matches(".bpk"), DIMS, hidden, &[1, 5, EXTRA_F], EXTRA_P, &[1, 2, 3, 4, 5, 6, STEPS.len() + 6]);
    ppo.set_model(m);
}

pub const DIMS: Dims = Dims { s: S, p: P, k: K, f: F, c: GC, g: G, v: N_VERBS, nsp: N_SPATIAL };
pub const OBS: usize = S + P + K * F + GC * CELLS;
pub const MASK: usize = N_VERBS + K + N_SPATIAL * CELLS;

pub fn heads() -> Heads {
    Heads {
        pointer: (0..N_VERBS).map(|v| v == Verb::Click as usize).collect(),
        cell: (0..N_VERBS)
            .map(|v| match v {
                v if v == Verb::Move as usize => Some(0),
                v if (BUILD_BASE..TRAIN_BASE).contains(&v) => Some(1 + v - BUILD_BASE),
                _ => None,
            })
            .collect(),
    }
}

/// At most this many buildings of a kind.
fn build_cap(k: UnitKind) -> usize {
    match k {
        UnitKind::StoragePit | UnitKind::Granary | UnitKind::Barracks => 3,
        UnitKind::ArcheryRange | UnitKind::Stable | UnitKind::Academy | UnitKind::SiegeWorkshop | UnitKind::Temple => 2,
        UnitKind::Market | UnitKind::GovernmentCenter => 1,
        UnitKind::WatchTower => 8,
        UnitKind::Farm => 16,
        _ => usize::MAX,
    }
}

/// Buildings that are asked what to train or research.
/// A side that cannot come back: no unit left, nothing in training and no unit it could
/// pay for anywhere. The engine only defeats a side with no finished building or unit, so
/// such a side would sit behind its houses for ever while the other side never razes them;
/// the env counts it as beaten.
pub fn hopeless(w: &World, p: PlayerId) -> bool {
    let res = w.player(p).resources;
    !w.entities.iter().any(|e| {
        e.owner == p
            && !e.is_dying()
            && !e.is_carcass
            && if e.kind.is_building() {
                e.is_completed()
                    && (!e.train_queue.is_empty()
                        || (producer(e.kind) && w.trainable_at(p, e.kind).iter().any(|&u| res.can_afford(w.unit_cost(p, u)))))
            } else {
                !e.kind.is_artifact()
            }
    })
}

fn producer(k: UnitKind) -> bool {
    k.is_building() && !matches!(k, UnitKind::House | UnitKind::Farm | UnitKind::WatchTower | UnitKind::Wall)
}

/// Frames between event checks, and the minimum gaps before asking a unit again.
const EVENT_EVERY: u64 = 10;
const IDLE_AGAIN: u64 = 60;
const HIT_AGAIN: u64 = 30;
const MIL_AGAIN: u64 = 150;
const VIL_AGAIN: u64 = 900;
const PROD_AGAIN: u64 = 30;
/// A unit that took a step: asked again once it stands, at least this many frames on.
const STEP_AGAIN: u64 = 10;
/// Build masks are recomputed at most this often (frames).
const BUILD_MASK_EVERY: u64 = 60;
/// Elephants hunted (`Verb::Elephant`) only within this many tiles of a meat drop, by this
/// many villagers (the lurer and 4 who wait at home, `ElephantHunt`).
const ELEPHANT_FAR: f32 = 32.0;
const ELEPHANT_TEAM: usize = 5;
/// Whether the policy may hand villagers to the gazelle hunt script (`GAZELLE`): its planner
/// is costly, so only when asked for (`train_fight` turns it on when `--try` names it, or
/// `--gazelle`).
pub static GAZELLE_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Gazelle herds hunted (`GAZELLE`) only within this many tiles of a meat drop.
const GAZELLE_FAR: f32 = 32.0;

/// Whether the scripts' orders (the elephant hunt) are turned into the policy's actions to
/// imitate (`Side::shown`, `--imitate`).
pub static IMITATE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The house script (`HOUSE`) may be given only with fewer than this many villagers' room
/// left under the cap (about full), no house going up, and a cap below 50.
const HOUSE_ROOM: i32 = 2;
/// Hook on every Granary the policy builds (`train_fight --try "BG"`): the action stays
/// allowed; it goes to a random good spot by a random known berry patch with no own Granary
/// near (`Side::berry_spot`) whatever cell was picked, and that spot is imitated; with no such
/// patch it is called off.
pub static HOOK_BG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `train_fight --try "BB tool age"`: a Barracks the policy builds in the Stone Age is called
/// off (the action stays allowed; the villager keeps its job), so the Tool Age is reached with
/// a Granary and a Storage Pit.
pub static HOOK_BB_TOOL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `train_fight --try "first berry"`: the first `FIRST_BERRY` villagers asked once berries
/// are known go to the berry patch nearest the Town Centre, whatever the policy picked
/// (`Side::berry_order`, imitated), and are held there (not asked) till it is picked clean
/// (`Side::step_berry`); a build or a script verb is let through (the builder goes when
/// asked again).
pub static HOOK_FIRST_BERRY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const FIRST_BERRY: usize = 6;
/// The patch: the known bushes within this many tiles of the bush nearest the Town Centre.
const BERRY_PATCH: f32 = 6.0;
/// At most this many of the crew on one bush; the rest are let go.
const BERRY_PER_BUSH: usize = 2;

/// `train_fight --try "smart BE"`: every House (BE) the policy or the house script builds goes
/// to a random good spot whose edge is at least `smart_be_gap` tiles from the Town Centre's (a farm and a lane for
/// its farmer between them; up to 2 tiles beyond first, then up to 8), the spot imitated; with
/// no such spot it is called off.
pub static HOOK_SMART_BE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The gap from the Town Centre's edge to a House's edge (`HOOK_SMART_BE`): a farm's size
/// and one tile of lane (3 + 1 = 4).
fn smart_be_gap() -> i32 {
    UnitKind::Farm.footprint().0 + 1
}

/// Tiles between two footprints (top-left tile, size), the larger of the gaps along x and y.
fn footprint_gap(a: (i32, i32), asz: (i32, i32), b: (i32, i32), bsz: (i32, i32)) -> i32 {
    let gx = (b.0 - (a.0 + asz.0)).max(a.0 - (b.0 + bsz.0)).max(0);
    let gy = (b.1 - (a.1 + asz.1)).max(a.1 - (b.1 + bsz.1)).max(0);
    gx.max(gy)
}

/// `train_fight --try "scout first BG"`: at the start the villagers fan out from the Town
/// Centre, each scouting its own sector (`Scout::set_sector`), till a berry patch is known;
/// then the one nearest it builds the first Granary by it (the granary script, `step_bg`) and
/// the others are let go (asked at once). Their walks and the build are imitated. Given up
/// after `SCOUT_BG_FOR`.
pub static HOOK_SCOUT_BG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const SCOUT_BG_FOR: u64 = 30 * 120;

/// `train_fight --try "force 3 BE first two age"`: in the Stone and Tool Ages, while fewer than
/// `FORCE_HOUSES` own houses stand or go up and the wood for one is there, the villager nearest
/// the Town Centre is put on the house script (`step_house`: the spot as "smart BE" when on),
/// one house at a time; its orders imitated. Once that many stand, no more houses are built
/// before the Bronze Age (`Side::houses_full`).
pub static HOOK_FORCE_HOUSES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const FORCE_HOUSES: usize = 3;

/// `train_fight --try "BG2 after BS"`: a second Granary (the policy's or the granary
/// script's) is called off while no own Storage Pit stands or goes up.
pub static HOOK_BG2_AFTER_BS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Trees within this many tiles of an own Storage Pit are served by it (`forest_spot`).
const BS_SERVES: f32 = 8.0;
/// `train_fight --try "force BS"`: while there is no own Storage Pit, once the wood is there
/// and the houses have room for more than `FORCE_BS_ROOM` villagers beyond those alive, a
/// villager (a woodcutter first, the nearest) is taken to build one at once at `forest_spot`,
/// the order imitated; it is let go when the pit stands. Not before a Granary when "first BS"
/// is on too.
pub static HOOK_FORCE_BS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const FORCE_BS_ROOM: i32 = 2;

/// `WOOD`: trees within this many tiles of the Town Centre.
const WOOD_NEAR: f32 = 12.0;
const WOOD_WALK: u64 = 30 * 15;

/// Hook on the policy's first Storage Pit (`train_fight --try "first BS"`): the action stays
/// allowed; carried out before any Granary (a foundation counts) it is called off, after one
/// it goes to the spot with the most trees round it (`forest_spot`) whatever cell the policy
/// picked, and that spot is imitated.
pub static HOOK_FIRST_BS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// `forest_spot`: the known trees nearest home looked round, and the trees counted within this
/// many tiles of a spot's centre.
const FOREST_LOOK: usize = 40;
const FOREST_COUNT: f32 = 4.0;

/// The lion fight (`LION`): a live lion seen within `LION_NEAR` tiles of the villager, up to
/// `LION_HELP` more villagers within `LION_NEAR` of it join; given up after `LION_GIVE_UP`
/// or once the lion is out of sight `LION_LOST`.
const LION_NEAR: f32 = 10.0;
const LION_HELP: usize = 2;
const LION_GIVE_UP: u64 = 30 * 60;
const LION_LOST: u64 = 30 * 5;

/// A lion fight under way.
#[derive(Clone, Debug)]
struct LionFight {
    lion: EntityId,
    team: Vec<EntityId>,
    since: u64,
    seen: u64,
    last_order: u64,
}

/// The granary script builds by berry bushes with no own Granary within this many tiles,
/// within `BG_REACH` of one of them.
const BG_NEAR: f32 = 7.0;
const BG_REACH: i32 = 4;
/// A villager handed the scout script scouts this many ticks, then is asked again.
const SCOUT_FOR: u64 = 30 * 60;
/// A house job given up after this many ticks (wood never came, no spot).
const HOUSE_GIVE_UP: u64 = 30 * 120;

/// A villager on the house script: the build ordered (when), and since when it is on it.
#[derive(Clone, Copy, Debug)]
struct HouseJob {
    v: EntityId,
    since: u64,
    built_at: Option<u64>,
    last_order: u64,
}

/// A unit's script orders are sampled again only when the action changes or after this many
/// ticks; a side keeps at most `SHOWN_MAX` until they are sent.
const SHOWN_AGAIN: u64 = 90;
const SHOWN_MAX: usize = 256;

/// A script's order to one unit as the policy's action: what the policy saw (as if the unit
/// were asked), its mask, and the action nearest the order.
pub struct Shown {
    pub obs: Vec<f32>,
    pub mask: Vec<bool>,
    pub act: UnitAction,
}

/// Starting resources of every game: 0 the engine default, 1 low, 2 medium, 3 high
/// (`train_fight --res low|medium|high|default`).
pub static RES_LEVEL: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);

/// Parses `--res`.
pub fn parse_res(s: &str) -> u8 {
    match s {
        "low" => 1,
        "medium" => 2,
        "high" => 3,
        "default" => 0,
        _ => panic!("--res: low, medium, high or default"),
    }
}

pub fn start(seed: u64, dat: Option<&aoe_assets::DatFile>) -> World {
    // The standard solo rules ("Đời 3 Không Thành"): Large Hill Country, up to the Bronze Age,
    // no walls or towers.
    let mut cfg = aoe_env::scenario::two_side_config(MapSize::Large, 1, 1, seed);
    cfg.map_type = aoe_core::MapType::HillCountry;
    cfg.max_age = Some(aoe_core::Age::Bronze);
    cfg.no_walls_or_towers = true;
    cfg.resource_level = match RES_LEVEL.load(std::sync::atomic::Ordering::Relaxed) {
        1 => Some(aoe_core::ResourceLevel::Low),
        2 => Some(aoe_core::ResourceLevel::Medium),
        3 => Some(aoe_core::ResourceLevel::High),
        _ => None,
    };
    for s in &mut cfg.players {
        s.civ = CivChoice::Fixed(CivId::Palmyra);
    }
    World::new(cfg, dat)
}

/// The centre of grid cell `c` (a `G`×`G` grid over the map).
fn cell_center(mw: usize, mh: usize, c: usize) -> Vec2 {
    let (gx, gy) = (c % G, c / G);
    Vec2::new((gx as f32 + 0.5) * mw as f32 / G as f32, (gy as f32 + 0.5) * mh as f32 / G as f32)
}

/// How far (tiles) a build spot may lie from the centre of the cell picked.
fn cell_reach(mw: usize, mh: usize) -> i32 {
    (((mw.max(mh) as f32 / G as f32) * 0.5).ceil() as i32 + 1).max(3)
}

/// The cell holding world position `p`.
fn world_to_cell(mw: usize, mh: usize, p: Vec2) -> usize {
    let gx = ((p.x / mw as f32 * G as f32) as usize).min(G - 1);
    let gy = ((p.y / mh as f32 * G as f32) as usize).min(G - 1);
    gy * G + gx
}

fn side_player(s: usize) -> PlayerId {
    PlayerId(s as u8 + 1)
}

/// Networth: stock, what villagers carry, and what the player's units and buildings cost —
/// foundations and queued units included, so spending on them is neutral (the resources
/// only change form) and losing them is not.
pub fn networth(w: &World, p: PlayerId) -> f32 {
    let r = w.player(p).resources;
    let cost = |k: UnitKind| {
        let c = w.unit_cost(p, k);
        c.food + c.wood + c.gold + c.stone
    };
    let mut nw = r.food + r.wood + r.gold + r.stone;
    // Techs paid for (researching or done): research only changes the resources' form.
    for t in 0..w.techs().len() {
        if w.tech_state(p, t) >= aoe_core::tech::tech_state::RESEARCHING {
            let c = w.tech_cost(t);
            nw += c.food + c.wood + c.gold + c.stone;
        }
    }
    for e in w.entities.iter().filter(|e| e.owner == p && !e.is_dying() && e.hp > 0.0) {
        nw += cost(e.kind) + e.carry_amount;
        for j in &e.train_queue {
            if let aoe_core::TrainJobKind::Unit(k) = j.kind {
                nw += cost(k);
            }
        }
    }
    nw
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Why {
    Idle,
    Reask,
    Prod,
}

/// An entity in a question's list.
#[derive(Clone, Copy)]
struct Slot {
    id: EntityId,
    owner: u8, // 0 own, 1 enemy, 2 gaia
    kind: UnitKind,
    carcass: bool,
    live: bool,
    completed: bool,
    damaged: bool,
}

/// One policy side.
pub struct Side {
    pub player: PlayerId,
    pub belief: Belief,
    stats: EmitStats,
    cmds: Cmds,
    /// Elephant hunts under way (`Verb::Elephant`), and the elephants taken by one.
    el: Vec<crate::skills::elephant::ElephantHunt>,
    el_taken: Vec<EntityId>,
    /// Gazelle hunts under way (`GAZELLE`), and the gazelles of the herds they took.
    gz: Vec<crate::skills::gazelle::GazelleHunt>,
    gz_taken: Vec<EntityId>,
    /// The scripts' orders as the policy's actions (`IMITATE`), and per unit the last sampled
    /// action and when.
    pub shown: Vec<Shown>,
    /// The villager on the house script (`HOUSE`).
    house_job: Option<HouseJob>,
    /// The lion fight (`LION`).
    lion: Option<LionFight>,
    /// `WOOD`'s orders: (villager, tree, tick), counted as cutting it for `WOOD_WALK` (still
    /// walking there, not yet in a gather state).
    wood_given: Vec<(EntityId, EntityId, u64)>,
    /// Villagers sent to the berries by "first berry" (`HOOK_FIRST_BERRY`), and to which bush.
    berry_sent: Vec<(EntityId, EntityId)>,
    /// "first berry": the villagers it holds on the patch (round `berry_patch`) till it is
    /// picked clean; not asked meanwhile.
    berry_crew: Vec<EntityId>,
    berry_patch: Option<Vec2>,
    /// When each crew member was last given a bush (`step_berry`).
    berry_order_at: HashMap<EntityId, u64>,
    /// (member, bush) it was sent to and could not get at (searching again at once: hemmed in
    /// by a gold mine, trees, the others on it).
    berry_failed: HashSet<(EntityId, EntityId)>,
    /// Answers dropped because a script had taken the unit meanwhile.
    pub script_dropped: u64,
    /// `forest_spot` as of when (refreshed every `BUILD_MASK_EVERY`).
    forest: Option<(u64, Option<(i32, i32)>)>,
    /// The villager on the granary script (`BG_SCRIPT`).
    bg_job: Option<HouseJob>,
    /// "scout first BG": the villagers scouting for the first berry patch, and whether it
    /// started (`Some(start tick)`) and is over.
    sbg: Vec<crate::skills::scout::Scout>,
    sbg_at: Option<u64>,
    sbg_over: bool,
    /// The villager building the Storage Pit "force BS" asked for.
    bs_job: Option<HouseJob>,
    /// The scout script (`SCOUT`) and since when.
    scout: Option<(crate::skills::scout::Scout, u64)>,
    shown_last: HashMap<EntityId, (u64, UnitAction)>,
    queue: VecDeque<(EntityId, Why)>,
    asked: HashMap<EntityId, u64>,
    last_hp: HashMap<EntityId, f32>,
    last_carry: HashMap<EntityId, f32>,
    /// The open question: unit, why, entity slots, mask.
    q: Option<(EntityId, Why, Vec<Slot>, Vec<bool>)>,
    build_masks: [Vec<bool>; BUILD_KINDS.len()],
    build_masks_at: Option<u64>,
    last: Option<f32>,
    /// +1 win, −1 loss, 0 draw, once the game is over.
    pub result: Option<f32>,
    /// What this game is (a lesson or the full game).
    pub lesson: Lesson,
    /// What the lesson keeps track of for this side.
    pub track: Track,
    pub steps: u32,
    /// Resources brought home and villagers alive at 10 game minutes (full games).
    pub eco10: Option<(f32, f32)>,
    /// When the side reached the Tool Age (frame), in a full game.
    pub tool_at: Option<u64>,
    /// Percent of the map explored: at the start and now (refreshed every game second).
    pub explored: Option<(f32, f32)>,
    /// Value lost so far: `[own, the enemy's]` (full games, refreshed every half second).
    pub lost: [f32; 2],
    /// Cost of the buildings placed so far: `[own, the enemy's]` (`BUILD_COST`).
    pub built: [f32; 2],
    /// Gathering weighed by age (`eco_value`): `[own, the enemy's]` (full games, refreshed
    /// every half second).
    pub eco: [f32; 2],
    /// Short trips weighed by age (`trips_value`): `[own, the enemy's]`.
    pub trips: [f32; 2],
    /// Villagers alive: `[own, the enemy's]` (full games, refreshed every half second).
    pub vils: [u32; 2],
    pub verb_hist: [u32; N_VERBS],
    /// Units that took a step and are asked again as soon as they stand.
    stepped: HashSet<EntityId>,
    /// A person's game played back: a unit on a long walk is asked at each new tile (the
    /// policy walks a tile an answer), with the tile it was last asked on.
    demo_walk: Option<HashMap<EntityId, (i32, i32)>>,
    /// Questions opened per reason (idle, re-ask, production) and dropped for lack of choice.
    pub why_hist: [u32; 4],
}

impl Side {
    fn new(w: &World, s: usize) -> Self {
        let player = side_player(s);
        Side {
            player,
            belief: Belief::new(w, player),
            stats: EmitStats::default(),
            cmds: Vec::new(),
            el: Vec::new(),
            el_taken: Vec::new(),
            gz: Vec::new(),
            gz_taken: Vec::new(),
            shown: Vec::new(),
            house_job: None,
            scout: None,
            bg_job: None,
            bs_job: None,
            sbg: Vec::new(),
            sbg_at: None,
            sbg_over: false,
            lion: None,
            forest: None,
            wood_given: Vec::new(),
            script_dropped: 0,
            berry_sent: Vec::new(),
            berry_crew: Vec::new(),
            berry_patch: None,
            berry_order_at: HashMap::new(),
            berry_failed: HashSet::new(),
            shown_last: HashMap::new(),
            queue: VecDeque::new(),
            asked: HashMap::new(),
            last_hp: HashMap::new(),
            last_carry: HashMap::new(),
            q: None,
            build_masks: std::array::from_fn(|_| vec![false; CELLS]),
            build_masks_at: None,
            last: None,
            result: None,
            lesson: Lesson::Full,
            track: Track::default(),
            steps: 0,
            eco10: None,
            tool_at: None,
            explored: None,
            lost: [0.0; 2],
            built: [0.0; 2],
            eco: [0.0; 2],
            trips: [0.0; 2],
            vils: [3; 2],
            verb_hist: [0; N_VERBS],
            stepped: HashSet::new(),
            demo_walk: None,
            why_hist: [0; 4],
        }
    }

    fn hunting(&self, v: EntityId) -> bool {
        self.berry_crew.contains(&v) || self.lion.as_ref().is_some_and(|l| l.team.contains(&v)) || self.house_job.is_some_and(|j| j.v == v) || self.bg_job.is_some_and(|j| j.v == v) || self.bs_job.is_some_and(|j| j.v == v) || self.sbg.iter().any(|x| x.unit == v) || self.scout.as_ref().is_some_and(|s| s.0.unit == v) || self.el.iter().any(|h| h.units().contains(&v)) || self.gz.iter().any(|g| g.hunters().contains(&v))
    }

    fn push(&mut self, id: EntityId, why: Why) {
        if !self.queue.iter().any(|q| q.0 == id) {
            self.queue.push_back((id, why));
        }
    }

    /// Queues units and buildings that should be asked now.
    fn events(&mut self, w: &World) {
        let t = w.tick;
        let since = |asked: &HashMap<EntityId, u64>, id: EntityId, gap: u64| asked.get(&id).is_none_or(|&a| t >= a + gap);
        let mut ask = Vec::new();
        for e in self.belief.own_entities() {
            if !e.is_alive() {
                continue;
            }
            match e.kind {
                k if k.is_mobile() && !k.is_artifact() && !k.is_wildlife() => {
                    if self.hunting(e.id) {
                        continue;
                    }
                    // A gatherer waiting with nothing left nearby stands as an idle one does.
                    let idle = matches!(e.state, EntityState::Idle) || e.searching;
                    if let Some(walk) = &mut self.demo_walk
                        && matches!(e.state, EntityState::Move(_) | EntityState::AttackMove(_))
                    {
                        let tile = (e.pos.x.floor() as i32, e.pos.y.floor() as i32);
                        // Asked as after a step of its own (idle, nothing to keep).
                        if walk.insert(e.id, tile) != Some(tile) {
                            ask.push((e.id, Why::Idle));
                            continue;
                        }
                    }
                    let carry = e.carry_amount;
                    let dropped = self.last_carry.insert(e.id, carry).is_some_and(|c| c > 0.0 && carry <= 0.0);
                    let hit = self.last_hp.insert(e.id, e.hp).is_some_and(|h| e.hp < h - 0.5);
                    // A unit that took a step is asked again as soon as it stands.
                    let again = if self.stepped.contains(&e.id) { STEP_AGAIN } else { IDLE_AGAIN };
                    if idle && since(&self.asked, e.id, again) {
                        self.stepped.remove(&e.id);
                        ask.push((e.id, Why::Idle));
                    } else if !idle && (dropped || hit && since(&self.asked, e.id, HIT_AGAIN)) {
                        ask.push((e.id, Why::Reask));
                    } else if !idle
                        // A builder is not asked again while it builds or repairs (asked when it
                        // stands done, or is hit): a player leaves a builder to its work.
                        && !matches!(e.state, EntityState::Build(_))
                        && since(&self.asked, e.id, if e.kind == UnitKind::Villager { VIL_AGAIN } else { MIL_AGAIN })
                    {
                        ask.push((e.id, Why::Reask));
                    }
                }
                // A taken artifact walks like a unit (it only moves or stays).
                UnitKind::Artifact => {
                    let idle = matches!(e.state, EntityState::Idle);
                    let again = if self.stepped.contains(&e.id) { STEP_AGAIN } else { IDLE_AGAIN };
                    if since(&self.asked, e.id, if idle { again } else { MIL_AGAIN }) {
                        self.stepped.remove(&e.id);
                        ask.push((e.id, if idle { Why::Idle } else { Why::Reask }));
                    }
                }
                k if producer(k) => {
                    if e.is_completed && e.train_queue_len == 0 && since(&self.asked, e.id, PROD_AGAIN) {
                        ask.push((e.id, Why::Prod));
                    }
                }
                _ => {}
            }
        }
        for (id, why) in ask {
            self.push(id, why);
        }
    }

    /// The stock less what the orders given this frame (not yet carried out) will pay.
    fn spendable(&self, w: &World) -> aoe_core::Resources {
        let mut r = self.belief.resources_stock;
        for (_, c) in &self.cmds {
            let cost = match c {
                Command::Build { kind, .. } => w.unit_cost(self.player, *kind),
                Command::Train { kind, .. } => w.unit_cost(self.player, *kind),
                Command::Research { tech, .. } => w.tech_cost(*tech as usize),
                _ => continue,
            };
            r.food -= cost.food;
            r.wood -= cost.wood;
            r.gold -= cost.gold;
            r.stone -= cost.stone;
        }
        r
    }

    fn own_drops(&self) -> Vec<Vec2> {
        self.belief
            .own_buildings()
            .filter(|e| e.is_completed && matches!(e.kind, UnitKind::TownCenter | UnitKind::StoragePit))
            .map(|e| e.pos)
            .collect()
    }

    /// An elephant hunt `me` could lead: the known live elephant nearest a meat drop (within
    /// `ELEPHANT_FAR`, not taken by another hunt), and the team: `me` (the lurer) and its 4
    /// nearest villagers not in a hunt.
    fn elephant_option(&self, me: EntityId) -> Option<(EntityId, Vec<EntityId>)> {
        let at = self.belief.own_entity(me)?.pos;
        let drops = self.own_drops();
        let el = self
            .belief
            .live_wildlife(UnitKind::Elephant)
            .filter(|e| !self.el_taken.contains(&e.id))
            .map(|e| (e.id, drops.iter().map(|d| d.distance(e.pos)).fold(f32::MAX, f32::min)))
            .filter(|&(_, d)| d <= ELEPHANT_FAR)
            .min_by(|a, b| a.1.total_cmp(&b.1))?
            .0;
        let mut others: Vec<(EntityId, f32)> = self
            .belief
            .own_entities()
            .iter()
            .filter(|e| e.kind == UnitKind::Villager && e.is_alive() && e.id != me && !self.hunting(e.id))
            .map(|e| (e.id, e.pos.distance(at)))
            .collect();
        if others.len() + 1 < ELEPHANT_TEAM {
            return None;
        }
        others.sort_by(|a, b| a.1.total_cmp(&b.1));
        Some((el, std::iter::once(me).chain(others.iter().take(ELEPHANT_TEAM - 1).map(|o| o.0)).collect()))
    }

    /// The scripts' `orders` of this frame as the policy's actions, each unit as if asked
    /// (`Why::Reask`): kept only when legal under the mask it would have had.
    fn imitate_orders(&mut self, w: &World, orders: &[Command]) {
        for c in orders {
            for u in demo_named(c) {
                if self.shown.len() >= SHOWN_MAX {
                    return;
                }
                let Some(e) = self.belief.own_entity(u) else { continue };
                if e.kind != UnitKind::Villager || !e.is_alive() {
                    continue;
                }
                let at = e.pos;
                let slots = self.slots(u, at);
                let Some(mut m) = self.mask(w, u, Why::Reask, &slots) else { continue };
                m[Verb::Elephant as usize] = false;
                m[GAZELLE] = false;
                m[HOUSE] = false;
                m[SCOUT] = false;
                m[BG_SCRIPT] = false;
                m[LION] = false;
                m[WOOD] = false;
                let (Some(a), _) = checked(command_action(w, self.player, at, &slots, &m, c).0, "", &m) else { continue };
                if self.shown_last.get(&u).is_some_and(|&(t, last)| last == a && w.tick < t + SHOWN_AGAIN) {
                    continue;
                }
                self.shown_last.insert(u, (w.tick, a));
                let q = self.q.replace((u, Why::Reask, slots, m.clone()));
                let mut obs = vec![0.0; OBS];
                self.obs(w, &mut obs);
                self.q = q;
                self.shown.push(Shown { obs, mask: m, act: a });
            }
        }
    }

    /// A gazelle hunt `me` could join (one with room and prey left), or the known herd
    /// nearest a meat drop (within `GAZELLE_FAR`) not taken by a hunt.
    fn gazelle_option(&self) -> (Option<usize>, Option<EntityId>) {
        let room = self.gz.iter().position(|g| g.hunters().len() < crate::envs::hunt_group::SLOTS && g.has_prey(&self.belief));
        if room.is_some() {
            return (room, None);
        }
        let drops = self.own_drops();
        let first = self
            .belief
            .live_wildlife(UnitKind::Gazelle)
            .filter(|e| !self.gz_taken.contains(&e.id))
            .map(|e| (e.id, drops.iter().map(|d| d.distance(e.pos)).fold(f32::MAX, f32::min)))
            .filter(|&(_, d)| d <= GAZELLE_FAR)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|e| e.0);
        (None, first)
    }

    /// `me` joins a gazelle hunt with room, or starts one on the nearest free herd.
    fn hunt_gazelles(&mut self, w: &World, me: EntityId) {
        match self.gazelle_option() {
            (Some(i), _) => self.gz[i].join(&self.belief, me),
            (None, Some(first)) => {
                let gap = 2.0 * w.stats_for(PlayerId::GAIA).get(UnitKind::Gazelle).los;
                let h = crate::skills::gazelle::herd(&self.belief, first, gap);
                self.gz_taken.extend(h.iter().copied());
                self.gz.push(crate::skills::gazelle::GazelleHunt::new(w, &self.belief, &[me], h, crate::skills::gazelle::HuntWay::Push));
            }
            _ => {}
        }
    }

    /// The Storage Pit spot right by the forest: among the spots by the known trees nearest
    /// home, the one with the most trees within `FOREST_COUNT` tiles (nearer home on a tie).
    fn forest_spot(&self, w: &World) -> Option<(i32, i32)> {
        let home = self.belief.own_buildings().find(|b| b.kind == UnitKind::TownCenter)?.pos;
        // Trees an own Storage Pit already serves are left out (the next pit goes elsewhere).
        let pits: Vec<Vec2> = self.belief.own_buildings().filter(|b| b.kind == UnitKind::StoragePit).map(|b| b.pos).collect();
        let mut trees: Vec<Vec2> = self.belief.live_trees().map(|t| t.pos).filter(|t| pits.iter().all(|p| p.distance(*t) > BS_SERVES)).collect();
        trees.sort_by(|a, b| a.distance(home).total_cmp(&b.distance(home)));
        let (fw, fh) = UnitKind::StoragePit.footprint();
        let mut best: Option<((i32, i32), f32)> = None;
        for &t in trees.iter().take(FOREST_LOOK) {
            for tl in crate::skills::build::valid_spots(w, &self.belief, UnitKind::StoragePit, t, 3) {
                let c = Vec2::new(tl.0 as f32 + fw as f32 * 0.5, tl.1 as f32 + fh as f32 * 0.5);
                let n = trees.iter().filter(|x| x.distance(c) <= FOREST_COUNT).count() as f32;
                let score = n - c.distance(home) * 0.05;
                if best.is_none_or(|(_, b)| score > b) {
                    best = Some((tl, score));
                }
            }
        }
        best.map(|b| b.0)
    }

    /// `forest_spot`, worked out again only every `BUILD_MASK_EVERY` frames.
    fn forest_spot_cached(&mut self, w: &World) -> Option<(i32, i32)> {
        match self.forest {
            Some((t, s)) if w.tick < t + BUILD_MASK_EVERY => s,
            _ => {
                let s = self.forest_spot(w);
                self.forest = Some((w.tick, s));
                s
            }
        }
    }

    /// Whether the first-Storage-Pit hook holds now: on, and no own Storage Pit yet.
    fn first_bs_hook(&self) -> bool {
        HOOK_FIRST_BS.load(std::sync::atomic::Ordering::Relaxed) && !self.belief.own_buildings().any(|b| b.kind == UnitKind::StoragePit)
    }

    /// "smart BE" (`HOOK_SMART_BE`): a random good House spot `smart_be_gap` tiles from the
    /// Town Centre (one more if none).
    fn smart_be_spot(&self, w: &World, who: EntityId) -> Option<(i32, i32)> {
        let kind = UnitKind::House;
        let tc = self.belief.own_buildings().find(|b| b.kind == UnitKind::TownCenter)?.pos;
        let (fw, fh) = UnitKind::TownCenter.footprint();
        let tc_tl = ((tc.x - fw as f32 * 0.5).round() as i32, (tc.y - fh as f32 * 0.5).round() as i32);
        let bsz = kind.footprint();
        let mix = |x: u64| x.wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29) ^ (who.0 as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        // At least `smart_be_gap`; the ring up to 2 tiles beyond it first, then up to 8.
        let g0 = smart_be_gap();
        let reach = ((fw / 2 + g0 + 8 + bsz.0 + 1) as f32 * std::f32::consts::SQRT_2).ceil() as i32;
        let all: Vec<((i32, i32), i32)> = crate::skills::build::valid_spots(w, &self.belief, kind, tc, reach)
            .into_iter()
            .map(|tl| (tl, footprint_gap(tc_tl, (fw, fh), tl, bsz)))
            .filter(|x| x.1 >= g0)
            .collect();
        for far in [g0 + 2, g0 + 8] {
            let spots: Vec<(i32, i32)> = all.iter().filter(|x| x.1 <= far).map(|x| x.0).collect();
            if !spots.is_empty() {
                return Some(spots[(mix(w.tick) % spots.len() as u64) as usize]);
            }
        }
        None
    }

    /// "first berry" (`HOOK_FIRST_BERRY`): the order sending `me` to the berry patch nearest the
    /// Town Centre (to its bush with fewest sent, nearest `me` on a tie), while fewer than
    /// `FIRST_BERRY` villagers were sent; None when it does not apply.
    fn berry_order(&self, me: EntityId, verb: usize) -> Option<Command> {
        if !HOOK_FIRST_BERRY.load(std::sync::atomic::Ordering::Relaxed) || self.berry_sent.len() >= FIRST_BERRY || self.berry_sent.iter().any(|b| b.0 == me) || (self.berry_patch.is_some() && self.berry_crew.is_empty()) {
            return None;
        }
        let scripted = (BUILD_BASE..BUILD_BASE + BUILD_KINDS.len()).contains(&verb)
            || [HOUSE, SCOUT, BG_SCRIPT, LION, GAZELLE, Verb::Elephant as usize].contains(&verb);
        let u = self.belief.own_entity(me)?;
        if scripted || u.kind != UnitKind::Villager || matches!(u.state, EntityState::Build(_)) {
            return None;
        }
        let home = self.belief.own_buildings().find(|b| b.kind == UnitKind::TownCenter)?.pos;
        let first = match self.berry_patch {
            Some(p) => p,
            None => self.belief.live_resources(UnitKind::BerryBush).map(|b| b.pos).min_by(|a, b| a.distance(home).total_cmp(&b.distance(home)))?,
        };
        let bush = self.patch_bush(first, me, u.pos)?;
        Some(Command::Gather { units: vec![me], target: bush })
    }

    /// The live bush of the patch round `patch` with fewest crew on it (by the last bush each
    /// was given), nearest `at` on a tie.
    fn patch_bush(&self, patch: Vec2, me: EntityId, at: Vec2) -> Option<EntityId> {
        let on = |id: EntityId| self.berry_sent.iter().filter(|b| b.1 == id && b.0 != me && self.berry_crew.contains(&b.0)).count();
        self.belief
            .live_resources(UnitKind::BerryBush)
            .filter(|b| b.pos.distance(patch) <= BERRY_PATCH && on(b.id) < BERRY_PER_BUSH && !self.berry_failed.contains(&(me, b.id)))
            .min_by(|a, b| on(a.id).cmp(&on(b.id)).then(a.pos.distance(at).total_cmp(&b.pos.distance(at))))
            .map(|b| b.id)
    }

    /// "first berry": the crew kept on the patch. A member standing idle (its bush picked
    /// clean) is given another bush of it (imitated); once none is left, all are let go
    /// (asked at once).
    fn step_berry(&mut self, w: &World) {
        if self.berry_crew.is_empty() {
            return;
        }
        self.berry_crew.retain(|&v| self.belief.own_entity(v).is_some_and(|e| e.is_alive()));
        let Some(patch) = self.berry_patch else { return };
        let any = self.belief.live_resources(UnitKind::BerryBush).any(|b| b.pos.distance(patch) <= BERRY_PATCH);
        if !any {
            for v in std::mem::take(&mut self.berry_crew) {
                self.queue.retain(|q| q.0 != v);
                self.queue.push_back((v, Why::Idle));
            }
            return;
        }
        let crew = self.berry_crew.clone();
        for v in crew {
            let Some(u) = self.belief.own_entity(v) else { continue };
            let idle = matches!(u.state, EntityState::Idle) || u.searching;
            if !idle || self.berry_order_at.get(&v).is_some_and(|&t| w.tick < t + 30) {
                continue;
            }
            // Searching again soon after it was sent: it could not get at that bush.
            if let Some(&t) = self.berry_order_at.get(&v)
                && w.tick < t + 60
                && let Some(b) = self.berry_sent.iter().find(|b| b.0 == v)
            {
                self.berry_failed.insert((v, b.1));
            }
            let Some(bush) = self.patch_bush(patch, v, u.pos) else {
                // No bush it can get at with room: let it go.
                self.berry_crew.retain(|&x| x != v);
                self.queue.retain(|q| q.0 != v);
                self.queue.push_back((v, Why::Idle));
                continue;
            };
            let c = Command::Gather { units: vec![v], target: bush };
            self.berry_sent.retain(|b| b.0 != v);
            self.berry_sent.push((v, bush));
            self.berry_order_at.insert(v, w.tick);
            // Asked as if free (the crew is not).
            let crew = std::mem::take(&mut self.berry_crew);
            if IMITATE.load(std::sync::atomic::Ordering::Relaxed) {
                self.imitate_orders(w, std::slice::from_ref(&c));
            }
            self.berry_crew = crew;
            self.cmds.push((self.player, c));
        }
    }

    /// `WOOD`'s tree for `me`: in the Stone Age, among the known trees within `WOOD_NEAR` of
    /// the Town Centre, the one fewest own villagers cut, nearest `me` on a tie.
    fn home_tree(&self, w: &World, me: EntityId) -> Option<EntityId> {
        if w.player(self.player).age != aoe_core::Age::Stone {
            return None;
        }
        let home = self.belief.own_buildings().find(|b| b.kind == UnitKind::TownCenter)?.pos;
        let at = self.belief.own_entity(me)?.pos;
        let cutting = |t: EntityId| {
            let given = self.wood_given.iter().filter(|g| g.1 == t && g.0 != me && w.tick < g.2 + WOOD_WALK).map(|g| g.0);
            let at_it = self
                .belief
                .own_villagers()
                .filter(|v| v.id != me && matches!(&v.state, EntityState::Gather { target, .. } if *target == t))
                .map(|v| v.id);
            let mut who: Vec<EntityId> = given.chain(at_it).collect();
            who.sort_unstable();
            who.dedup();
            who.len()
        };
        self.belief
            .live_trees()
            .filter(|t| t.pos.distance(home) <= WOOD_NEAR)
            .map(|t| (t.id, cutting(t.id), t.pos.distance(at)))
            .min_by(|a, b| a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)))
            .map(|x| x.0)
    }

    /// The live lion in sight nearest `me` within `LION_NEAR`, when no fight is under way.
    fn lion_option(&self, me: EntityId) -> Option<EntityId> {
        if self.lion.is_some() {
            return None;
        }
        let at = self.belief.own_entity(me)?.pos;
        self.belief
            .live_wildlife(UnitKind::Lion)
            .filter(|l| l.visible_now && l.pos.distance(at) <= LION_NEAR)
            .min_by(|a, b| a.pos.distance(at).total_cmp(&b.pos.distance(at)))
            .map(|l| l.id)
    }

    /// The lion fight (`LION`): idle (or wandered off) members strike the lion; over when it
    /// is down, out of sight `LION_LOST`, or after `LION_GIVE_UP` (the team asked at once).
    fn step_lion(&mut self, w: &World) {
        let Some(mut f) = self.lion.take() else { return };
        f.team.retain(|&v| self.belief.own_entity(v).is_some_and(|u| u.is_alive()));
        let lion = self.belief.wildlife_by_id(f.lion).filter(|l| l.is_live_wildlife()).cloned();
        if lion.as_ref().is_some_and(|l| l.visible_now) {
            f.seen = w.tick;
        }
        let over = f.team.is_empty() || lion.is_none() || w.tick > f.seen + LION_LOST || w.tick > f.since + LION_GIVE_UP;
        if over {
            for &v in &f.team {
                self.queue.retain(|q| q.0 != v);
                self.queue.push_back((v, Why::Idle));
            }
            return;
        }
        if w.tick >= f.last_order + 15 {
            let lazy: Vec<EntityId> = f
                .team
                .iter()
                .copied()
                .filter(|&v| self.belief.own_entity(v).is_some_and(|u| !matches!(&u.state, EntityState::Gather { target, .. } | EntityState::AttackUnit(target) if *target == f.lion)))
                .collect();
            if !lazy.is_empty() && lion.as_ref().is_some_and(|l| l.visible_now) {
                let order = Command::Gather { units: lazy, target: f.lion };
                f.last_order = w.tick;
                if IMITATE.load(std::sync::atomic::Ordering::Relaxed) {
                    // Asked as if free (the fight's own members are not).
                    let team = std::mem::take(&mut f.team);
                    self.imitate_orders(w, std::slice::from_ref(&order));
                    f.team = team;
                }
                self.cmds.push((self.player, order));
            }
        }
        self.lion = Some(f);
    }

    /// Known berry bushes with no own Granary near (`BG_NEAR`).
    fn bare_berries(&self) -> Vec<Vec2> {
        let granaries: Vec<Vec2> = self.belief.own_buildings().filter(|b| b.kind == UnitKind::Granary).map(|b| b.pos).collect();
        self.belief
            .live_resources(UnitKind::BerryBush)
            .map(|b| b.pos)
            .filter(|p| granaries.iter().all(|g| g.distance(*p) > BG_NEAR))
            .collect()
    }

    /// A Granary spot for `who`: a random good spot within `BG_REACH` of a random known berry
    /// bush with no own Granary near (`bare_berries`); none when there is no such bush.
    fn berry_spot(&self, w: &World, who: EntityId) -> Option<(i32, i32)> {
        let berries = self.bare_berries();
        let mix = |x: u64| x.wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29) ^ (who.0 as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        if berries.is_empty() {
            return None;
        }
        let b = berries[(mix(w.tick) % berries.len() as u64) as usize];
        let spots = crate::skills::build::valid_spots(w, &self.belief, UnitKind::Granary, b, BG_REACH);
        (!spots.is_empty()).then(|| spots[(mix(w.tick + 1) % spots.len() as u64) as usize])
    }

    /// "BG2 after BS": a Granary stands (or goes up) and no Storage Pit does.
    fn bg2_waits(&self) -> bool {
        HOOK_BG2_AFTER_BS.load(std::sync::atomic::Ordering::Relaxed)
            && self.belief.own_buildings().any(|b| b.kind == UnitKind::Granary)
            && !self.belief.own_buildings().any(|b| b.kind == UnitKind::StoragePit)
    }

    /// "force 3 BE first two age": `FORCE_HOUSES` houses stand (or go up) before the Bronze
    /// Age, so no more are built (the policy's or the house script's are called off).
    fn houses_full(&self, w: &World) -> bool {
        HOOK_FORCE_HOUSES.load(std::sync::atomic::Ordering::Relaxed)
            && w.player(self.player).age < aoe_core::Age::Bronze
            && self.belief.own_buildings().filter(|b| b.kind == UnitKind::House).count() >= FORCE_HOUSES
    }

    /// "force 3 BE first two age" (`HOOK_FORCE_HOUSES`): puts a villager on the house script when
    /// its conditions hold (checked every second).
    fn step_force_houses(&mut self, w: &World) {
        if !HOOK_FORCE_HOUSES.load(std::sync::atomic::Ordering::Relaxed) || self.house_job.is_some() || w.tick % 30 != 0 {
            return;
        }
        if w.player(self.player).age >= aoe_core::Age::Bronze
            || self.belief.own_buildings().filter(|b| b.kind == UnitKind::House).count() >= FORCE_HOUSES
            || !self.spendable(w).can_afford(w.unit_cost(self.player, UnitKind::House))
            || w.can_build(self.player, UnitKind::House).is_err()
        {
            return;
        }
        let Some(home) = self.belief.own_buildings().find(|b| b.kind == UnitKind::TownCenter && b.is_completed).map(|b| b.pos) else { return };
        let Some(v) = self
            .belief
            .own_villagers()
            .filter(|v| v.is_alive() && !self.hunting(v.id) && !matches!(v.state, EntityState::Build(_)) && self.q.as_ref().is_none_or(|q| q.0 != v.id))
            .min_by(|a, b| a.pos.distance(home).total_cmp(&b.pos.distance(home)))
            .map(|v| v.id)
        else {
            return;
        };
        self.queue.retain(|q| q.0 != v);
        self.house_job = Some(HouseJob { v, since: w.tick, built_at: None, last_order: 0 });
    }

    /// "force BS" (`HOOK_FORCE_BS`): starts a Storage Pit when its conditions hold, and lets
    /// its builder go once it builds no more.
    fn step_force_bs(&mut self, w: &World) {
        if let Some(j) = self.bs_job {
            let alive = self.belief.own_entity(j.v).filter(|v| v.is_alive()).cloned();
            let building = alive.as_ref().is_some_and(|v| matches!(v.state, EntityState::Build(_)));
            let done = j.built_at.is_none_or(|t| !building && w.tick > t + 60) || alive.is_none();
            if done {
                self.bs_job = None;
                if alive.is_some() {
                    self.queue.retain(|q| q.0 != j.v);
                    self.queue.push_back((j.v, Why::Idle));
                }
            }
            return;
        }
        if !HOOK_FORCE_BS.load(std::sync::atomic::Ordering::Relaxed) || w.tick % 30 != 0 {
            return;
        }
        let p = w.player(self.player);
        if (p.pop_cap as i32 - p.pop as i32) <= FORCE_BS_ROOM
            || !self.spendable(w).can_afford(w.unit_cost(self.player, UnitKind::StoragePit))
            || w.can_build(self.player, UnitKind::StoragePit).is_err()
            || self.belief.own_buildings().any(|b| b.kind == UnitKind::StoragePit)
            || (HOOK_FIRST_BS.load(std::sync::atomic::Ordering::Relaxed) && !self.belief.own_buildings().any(|b| b.kind == UnitKind::Granary))
        {
            return;
        }
        let Some(tile) = self.forest_spot_cached(w) else { return };
        let c = Vec2::new(tile.0 as f32 + 1.5, tile.1 as f32 + 1.5);
        let cutting = |v: &&crate::skills::OwnEntity| matches!(&v.state, EntityState::Gather { kind: UnitKind::Tree, .. } | EntityState::ReturnResource { res_kind: Some(UnitKind::Tree), .. });
        let Some(v) = self
            .belief
            .own_villagers()
            .filter(|v| v.is_alive() && !self.hunting(v.id) && !matches!(v.state, EntityState::Build(_)) && self.q.as_ref().is_none_or(|q| q.0 != v.id))
            .min_by(|a, b| (!cutting(a)).cmp(&!cutting(b)).then(a.pos.distance(c).total_cmp(&b.pos.distance(c))))
            .map(|v| v.id)
        else {
            return;
        };
        let order = Command::Build { builders: vec![v], kind: UnitKind::StoragePit, tile };
        if IMITATE.load(std::sync::atomic::Ordering::Relaxed) {
            self.imitate_orders(w, std::slice::from_ref(&order));
        }
        self.queue.retain(|q| q.0 != v);
        self.bs_job = Some(HouseJob { v, since: w.tick, built_at: Some(w.tick), last_order: w.tick });
        self.forest = None;
        self.cmds.push((self.player, order));
    }

    /// Whether the granary script may be given now (`BG_SCRIPT`).
    fn bg_allowed(&self, w: &World) -> bool {
        self.bg_job.is_none()
            && self.lesson.allows_build(UnitKind::Granary)
            && self.belief.own_buildings().filter(|b| b.kind == UnitKind::Granary).count() < build_cap(UnitKind::Granary).min(self.lesson.build_cap(UnitKind::Granary))
            && w.can_build(self.player, UnitKind::Granary).is_ok()
            && self.spendable(w).can_afford(w.unit_cost(self.player, UnitKind::Granary))
            && !self.bare_berries().is_empty()
    }

    /// The granary script (`BG_SCRIPT`): a Granary at a random good spot by a random bare
    /// berry patch; its villager let go once it builds no more (or after `HOUSE_GIVE_UP`, or
    /// at once when no spot or wood is left). The order is imitated before it goes out.
    fn step_bg(&mut self, w: &World) {
        let Some(mut j) = self.bg_job else { return };
        let alive = self.belief.own_entity(j.v).filter(|v| v.is_alive()).cloned();
        let building = alive.as_ref().is_some_and(|v| matches!(v.state, EntityState::Build(_)));
        let give_up = match j.built_at {
            Some(t) => !building && w.tick > t + 60,
            None => w.tick > j.since + HOUSE_GIVE_UP,
        };
        let Some(v) = alive.filter(|_| !give_up) else {
            self.bg_job = None;
            if self.belief.own_entity(j.v).is_some() {
                self.queue.retain(|q| q.0 != j.v);
                self.queue.push_back((j.v, Why::Idle));
            }
            return;
        };
        if j.built_at.is_some() || w.tick < j.last_order + 30 {
            return;
        }
        let spot = self.berry_spot(w, j.v);
        let Some(tile) = spot.filter(|_| self.spendable(w).can_afford(w.unit_cost(self.player, UnitKind::Granary))) else {
            // Nothing to build: let it go at once.
            self.bg_job = None;
            self.queue.retain(|q| q.0 != v.id);
            self.queue.push_back((v.id, Why::Idle));
            return;
        };
        let order = Command::Build { builders: vec![j.v], kind: UnitKind::Granary, tile };
        j.built_at = Some(w.tick);
        j.last_order = w.tick;
        if IMITATE.load(std::sync::atomic::Ordering::Relaxed) {
            self.imitate_orders(w, std::slice::from_ref(&order));
        }
        self.bg_job = Some(j);
        self.cmds.push((self.player, order));
    }

    /// Whether the house script may be given now (`HOUSE`).
    fn house_allowed(&self, w: &World) -> bool {
        let p = w.player(self.player);
        self.house_job.is_none()
            && p.pop_cap < 50
            && (p.pop_cap as i32 - p.pop as i32) < HOUSE_ROOM
            && !self.belief.own_buildings().any(|b| b.kind == UnitKind::House && !b.is_completed)
            // The wood is there, or a tree to cut it from is known.
            && (self.spendable(w).can_afford(w.unit_cost(self.player, UnitKind::House)) || self.belief.live_trees().next().is_some())
    }

    /// The house script (`HOUSE`): its villager builds a house near the TC once the wood is
    /// there, else cuts wood for it; let go (asked at once) when the house stands or after
    /// `HOUSE_GIVE_UP`. Its orders are imitated before they go out (after, the house's wood
    /// would already be spoken for and the build not allowed).
    fn step_house(&mut self, w: &World) {
        let Some(mut j) = self.house_job else { return };
        let Some(v) = self.belief.own_entity(j.v).filter(|v| v.is_alive()).cloned() else {
            self.house_job = None;
            return;
        };
        let building = matches!(v.state, EntityState::Build(_));
        let done = match j.built_at {
            // The house stands (or the build fell through) once it builds no more.
            Some(t) => !building && w.tick > t + 60,
            None => w.tick > j.since + HOUSE_GIVE_UP,
        };
        if done {
            self.house_job = None;
            self.queue.retain(|q| q.0 != j.v);
            self.queue.push_back((j.v, Why::Idle));
            return;
        }
        if j.built_at.is_some() || w.tick < j.last_order + 30 {
            return;
        }
        if self.houses_full(w) {
            // Enough houses for the first two ages meanwhile: the job is let go.
            self.house_job = None;
            self.queue.retain(|q| q.0 != j.v);
            self.queue.push_back((j.v, Why::Idle));
            return;
        }
        let Some(tc) = self.belief.own_buildings().find(|b| b.kind == UnitKind::TownCenter && b.is_completed).map(|b| b.pos) else { return };
        let order = if self.spendable(w).can_afford(w.unit_cost(self.player, UnitKind::House)) {
            let reach = cell_reach(w.map.width, w.map.height);
            let spot = if HOOK_SMART_BE.load(std::sync::atomic::Ordering::Relaxed) {
                self.smart_be_spot(w, j.v)
            } else {
                spot_for_building(w, &self.belief, UnitKind::House, tc, reach, v.pos, true)
            };
            let Some(tile) = spot else { return };
            j.built_at = Some(w.tick);
            Command::Build { builders: vec![j.v], kind: UnitKind::House, tile }
        } else {
            let cutting = matches!(&v.state, EntityState::Gather { kind: UnitKind::Tree, .. } | EntityState::ReturnResource { res_kind: Some(UnitKind::Tree), .. });
            if cutting {
                return;
            }
            let Some(tree) = self.belief.live_trees().min_by(|a, b| a.pos.distance(v.pos).total_cmp(&b.pos.distance(v.pos))).map(|t| t.id) else { return };
            Command::Gather { units: vec![j.v], target: tree }
        };
        j.last_order = w.tick;
        self.house_job = Some(j);
        if IMITATE.load(std::sync::atomic::Ordering::Relaxed) {
            // Asked as the script's villager is not: imitate as if it were free.
            let job = self.house_job.take();
            self.imitate_orders(w, std::slice::from_ref(&order));
            self.house_job = job;
        }
        self.cmds.push((self.player, order));
    }

    /// Steps the scripts the policy handed villagers to (elephant and gazelle hunts); the
    /// units one lets go are asked at once, and its orders imitated (`IMITATE`).
    fn step_scripts(&mut self, w: &mut World) {
        let sbg_wanted = HOOK_SCOUT_BG.load(std::sync::atomic::Ordering::Relaxed) && !self.sbg_over;
        if self.el.is_empty() && self.gz.is_empty() && self.scout.is_none() && !sbg_wanted {
            return;
        }
        let mut freed = Vec::new();
        // "scout first BG": a berry patch known (or time up): the nearest scout builds the
        // Granary, the rest are let go; not yet started: fan out.
        if sbg_wanted {
            let home = self.belief.own_buildings().find(|b| b.kind == UnitKind::TownCenter).map(|b| b.pos);
            let berry = self.bare_berries().first().copied();
            match (self.sbg_at, berry, home) {
                (_, _, None) => {}
                (start, Some(b), _) => {
                    let mut who: Vec<EntityId> = self.sbg.drain(..).map(|x| x.unit).collect();
                    if start.is_none() {
                        who = self.belief.own_villagers().filter(|v| v.is_alive() && !self.hunting(v.id)).map(|v| v.id).collect();
                    }
                    let near = who.iter().copied().filter_map(|v| self.belief.own_entity(v).map(|e| (v, e.pos.distance(b)))).min_by(|a, c| a.1.total_cmp(&c.1)).map(|x| x.0);
                    if let Some(v) = near
                        && self.bg_job.is_none()
                    {
                        self.queue.retain(|q| q.0 != v);
                        self.bg_job = Some(HouseJob { v, since: w.tick, built_at: None, last_order: 0 });
                    }
                    if start.is_some() {
                        freed.extend(who.into_iter().filter(|&v| Some(v) != near));
                    }
                    self.sbg_over = true;
                }
                (None, None, Some(h)) if w.tick >= 15 => {
                    let vils: Vec<EntityId> = self.belief.own_villagers().filter(|v| v.is_alive() && !self.hunting(v.id)).map(|v| v.id).collect();
                    let n = vils.len().max(1) as f32;
                    for (k, v) in vils.into_iter().enumerate() {
                        let mut sc = crate::skills::scout::Scout::new(v, h);
                        sc.set_sector(k as f32 * std::f32::consts::TAU / n, std::f32::consts::PI / n);
                        self.queue.retain(|q| q.0 != v);
                        self.sbg.push(sc);
                    }
                    self.sbg_at = Some(w.tick);
                }
                (Some(t), None, _) if w.tick > t + SCOUT_BG_FOR || self.sbg.is_empty() => {
                    freed.extend(self.sbg.drain(..).map(|x| x.unit));
                    self.sbg_over = true;
                }
                _ => {}
            }
        }
        let mut el = std::mem::take(&mut self.el);
        let mut gz = std::mem::take(&mut self.gz);
        let mut scout = self.scout.take();
        let mut sbg = std::mem::take(&mut self.sbg);
        let cmds0 = self.cmds.len();
        {
            let mut ctx = Ctx::new(w, self.player, &mut self.cmds, &mut self.stats);
            sbg.retain_mut(|sc| {
                let running = sc.step(&mut ctx, &self.belief) == crate::skills::Status::Running;
                if !running {
                    freed.push(sc.unit);
                }
                running
            });
            if let Some((sc, since)) = scout.as_mut() {
                let st = sc.step(&mut ctx, &self.belief);
                if st != crate::skills::Status::Running || ctx.world.tick >= *since + SCOUT_FOR {
                    freed.push(sc.unit);
                    scout = None;
                }
            }
            gz.retain_mut(|g| {
                let before = g.hunters();
                let st = g.step(&mut ctx, &self.belief);
                let now = g.hunters();
                let running = st == crate::skills::Status::Running && !now.is_empty();
                freed.extend(before.into_iter().filter(|v| !running || !now.contains(v)));
                running
            });
            el.retain_mut(|h| {
                let before = h.units();
                let st = h.step(&mut ctx, &self.belief);
                let now = h.units();
                freed.extend(before.into_iter().filter(|v| !now.contains(v) || st != crate::skills::Status::Running));
                if st != crate::skills::Status::Running {
                    if st != crate::skills::Status::Done {
                        self.el_taken.retain(|&e| e != h.el);
                    }
                    return false;
                }
                true
            });
        }
        self.el = el;
        self.gz = gz;
        self.scout = scout;
        self.sbg = sbg;
        if IMITATE.load(std::sync::atomic::Ordering::Relaxed) && self.cmds.len() > cmds0 {
            let orders: Vec<Command> = self.cmds[cmds0..].iter().map(|c| c.1.clone()).collect();
            self.imitate_orders(w, &orders);
        }
        for v in freed {
            if !self.hunting(v) {
                self.queue.retain(|q| q.0 != v);
                self.queue.push_back((v, Why::Idle));
            }
        }
    }

    fn refresh_build_masks(&mut self, w: &World) {
        if self.build_masks_at.is_some_and(|t| w.tick < t + BUILD_MASK_EVERY) {
            return;
        }
        self.build_masks_at = Some(w.tick);
        let count = |k: UnitKind| self.belief.own_buildings().filter(|e| e.kind == k).count();
        let (mw, mh) = (self.belief.width, self.belief.height);
        let reach = cell_reach(mw, mh);
        for (i, &kind) in BUILD_KINDS.iter().enumerate() {
            let afford = self.belief.resources_stock.can_afford(w.unit_cost(self.player, kind));
            let m = &mut self.build_masks[i];
            m.iter_mut().for_each(|x| *x = false);
            // Cheap checks first: the cell scan is the costly part.
            if !afford || count(kind) >= build_cap(kind).min(self.lesson.build_cap(kind)) || w.can_build(self.player, kind).is_err() {
                continue;
            }
            for c in 0..CELLS {
                let (gx, gy) = (c % G, c / G);
                let (x0, x1, y0, y1) = (gx * mw / G, (gx + 1) * mw / G, gy * mh / G, (gy + 1) * mh / G);
                let explored = (y0..y1).any(|y| (x0..x1).any(|x| self.belief.fog[y * mw + x] != FogState::Unexplored));
                if explored && has_spot_for_building(w, &self.belief, kind, cell_center(mw, mh, c), reach) {
                    m[c] = true;
                }
            }
        }
    }

    /// Entity slots for a question about `me` (slot 0), nearest first per group.
    /// Wildlife and non-tree resources are budgeted separately from trees so dense forests
    /// never crowd out prey or food patches.
    fn slots(&self, me: EntityId, at: Vec2) -> Vec<Slot> {
        let b = &self.belief;
        let mut out = Vec::with_capacity(K);
        let near = |p: Vec2| p.distance(at);
        if let Some(e) = b.own_entity(me) {
            out.push(Slot { id: me, owner: 0, kind: e.kind, carcass: false, live: true, completed: e.is_completed, damaged: e.hp < e.max_hp });
        }
        let mut own: Vec<_> = b.own_entities().iter().filter(|e| e.is_alive() && e.id != me).collect();
        own.sort_by(|x, y| near(x.pos).total_cmp(&near(y.pos)));
        for e in own.into_iter().take(19) {
            out.push(Slot { id: e.id, owner: 0, kind: e.kind, carcass: false, live: true, completed: e.is_completed, damaged: e.hp < e.max_hp });
        }
        let mut enemy: Vec<_> = b.enemy_units().iter().chain(b.enemy_buildings()).filter(|e| !e.is_dying && e.hp > 0.0).collect();
        enemy.sort_by(|x, y| near(x.pos).total_cmp(&near(y.pos)));
        for e in enemy.into_iter().take(16) {
            out.push(Slot { id: e.id, owner: 1, kind: e.kind, carcass: false, live: true, completed: e.is_completed, damaged: false });
        }
        let mut push_gaia = |mut items: Vec<&crate::skills::SeenObject>, cap: usize| {
            items.sort_by(|x, y| near(x.pos).total_cmp(&near(y.pos)));
            items.dedup_by_key(|e| e.id);
            for e in items.into_iter().take(cap) {
                if out.len() >= K {
                    break;
                }
                out.push(Slot { id: e.id, owner: 2, kind: e.kind, carcass: e.is_carcass, live: e.is_live_wildlife(), completed: true, damaged: false });
            }
        };
        push_gaia(b.wildlife().iter().filter(|e| e.is_live_wildlife() || e.is_carcass && e.resource_left > 0.0).collect(), 12);
        push_gaia(b.resources().iter().filter(|e| e.is_live_resource()).collect(), 10);
        push_gaia(b.trees().iter().filter(|e| e.is_live_resource()).collect(), 8);
        out.truncate(K);
        out
    }

    /// The mask of a question about `me`, or `None` when it has no real choice.
    /// Units whose step is over (standing again) are asked at once, not at the next event
    /// frame: a step and its question follow each other with no wait.
    fn steps_done(&mut self, w: &World) {
        if self.stepped.is_empty() {
            return;
        }
        let mut done: Vec<EntityId> = self
            .stepped
            .iter()
            .copied()
            .filter(|&id| self.belief.own_entity(id).is_none_or(|e| !e.is_alive() || matches!(e.state, EntityState::Idle)))
            .collect();
        done.sort();
        for id in done {
            self.stepped.remove(&id);
            if self.belief.own_entity(id).is_some_and(|e| e.is_alive()) && !self.hunting(id) {
                self.asked.insert(id, w.tick);
                self.push(id, Why::Idle);
            }
        }
    }

    /// The walks a unit at `pos` is offered: coarse 32×32 `Verb::Move` in `Lesson::Full`,
    /// or 1-tile `STEPS` to walkable neighbour tiles in focused lessons.
    fn step_mask(&self, w: &World, pos: Vec2, m: &mut [bool]) {
        if self.lesson == Lesson::Full {
            m[Verb::Move as usize] = true;
            let mv = N_VERBS + K;
            m[mv..mv + CELLS].fill(true);
            return;
        }
        let (x, y) = (pos.x.floor() as i32, pos.y.floor() as i32);
        for (i, &(dx, dy, _)) in STEPS.iter().enumerate() {
            let (tx, ty) = (x + dx, y + dy);
            let inside = tx >= 0 && ty >= 0 && (tx as usize) < w.map.width && (ty as usize) < w.map.height;
            m[STEP_BASE + i] = inside && w.map.is_walkable(tx, ty);
        }
    }

    fn mask(&mut self, w: &World, me: EntityId, why: Why, slots: &[Slot]) -> Option<Vec<bool>> {
        let e = self.belief.own_entity(me)?.clone();
        if !e.is_alive() {
            return None;
        }
        let mut m = vec![false; MASK];
        let p = w.player(self.player);
        let room = p.pop < p.pop_cap;
        m[Verb::Hold as usize] = true;
        match e.kind {
            k if producer(k) => {
                if !e.is_completed || e.train_queue_len > 0 {
                    return None;
                }
                let can = w.trainable_at(self.player, k);
                for (i, &u) in TRAIN_KINDS.iter().enumerate() {
                    m[TRAIN_BASE + i] = room && can.contains(&u) && self.spendable(w).can_afford(w.unit_cost(self.player, u));
                }
                // Without a DAT tech tree there is nothing to research.
                if w.has_tech_tree() {
                    for (i, &t) in TECHS.iter().enumerate() {
                        m[RESEARCH_BASE + i] =
                            self.lesson.allows_research(t) && (t as usize) < w.techs().len() && w.research_blocker(self.player, me, t as usize).is_none();
                    }
                }
            }
            k if k.is_mobile() && !k.is_artifact() && !k.is_wildlife() => {
                let vil = e.kind == UnitKind::Villager;
                m[Verb::Keep as usize] = why == Why::Reask;
                self.step_mask(w, e.pos, &mut m);
                for (j, s) in slots.iter().enumerate().skip(1) {
                    let ok = match s.owner {
                        1 => self.lesson.allows_attack(),
                        2 => {
                            if vil {
                                self.lesson.allows_gather(s.kind) && (!s.kind.is_wildlife() || s.live || s.carcass)
                            } else {
                                self.lesson.allows_attack() && s.live
                            }
                        }
                        // Own: a foundation or a damaged building to work on, a farm to tend.
                        _ => vil && s.kind.is_building() && (!s.completed || s.damaged || s.kind == UnitKind::Farm),
                    };
                    m[N_VERBS + j] = ok;
                }
                m[Verb::Click as usize] = m[N_VERBS + 1..N_VERBS + K].iter().any(|&x| x);
                if vil {
                    self.refresh_build_masks(w);
                    for i in 0..BUILD_KINDS.len() {
                        let off = N_VERBS + K + (i + 1) * CELLS;
                        m[off..off + CELLS].copy_from_slice(&self.build_masks[i]);
                        // Less what this side's orders of this frame will pay (two villagers
                        // asked in the same frame must not both spend the same wood).
                        m[BUILD_BASE + i] = self.build_masks[i].iter().any(|&x| x)
                            && self.spendable(w).can_afford(w.unit_cost(self.player, BUILD_KINDS[i]));
                    }
                    m[Verb::Elephant as usize] = self.elephant_option(me).is_some();
                    m[HOUSE] = self.house_allowed(w);
                    m[BG_SCRIPT] = self.bg_allowed(w);
                    m[LION] = self.lion_option(me).is_some();
                    m[WOOD] = self.belief.own_entity(me).is_some_and(|e| e.kind == UnitKind::Villager) && self.home_tree(w, me).is_some();
                    m[SCOUT] = self.scout.is_none() && self.belief.unexplored_fraction() > 0.0;
                    if GAZELLE_ON.load(std::sync::atomic::Ordering::Relaxed) {
                        let (room, herd) = self.gazelle_option();
                        m[GAZELLE] = room.is_some() || herd.is_some();
                    }
                }
            }
            UnitKind::Artifact => {
                m[Verb::Keep as usize] = why == Why::Reask;
                self.step_mask(w, e.pos, &mut m);
            }
            _ => return None,
        }
        // What the lesson leaves out (the berries lesson: no building but a Granary, no unit).
        for (i, &k) in BUILD_KINDS.iter().enumerate() {
            if !self.lesson.allows_build(k) {
                m[BUILD_BASE + i] = false;
                let off = N_VERBS + K + (i + 1) * CELLS;
                m[off..off + CELLS].iter_mut().for_each(|x| *x = false);
            }
        }
        for (i, &u) in TRAIN_KINDS.iter().enumerate() {
            if !self.lesson.allows_train(u) {
                m[TRAIN_BASE + i] = false;
            }
        }
        let choices = m[..N_VERBS].iter().filter(|&&x| x).count();
        (choices > 1).then_some(m)
    }

    /// Opens the next question, if any.
    fn next_question(&mut self, w: &World) -> bool {
        while let Some((id, why)) = self.queue.pop_front() {
            self.asked.insert(id, w.tick);
            let Some(e) = self.belief.own_entity(id) else { continue };
            if self.hunting(id) {
                continue;
            }
            let at = e.pos;
            let slots = self.slots(id, at);
            if let Some(m) = self.mask(w, id, why, &slots) {
                self.why_hist[why as usize] += 1;
                self.q = Some((id, why, slots, m));
                return true;
            }
            self.why_hist[3] += 1;
        }
        false
    }

    fn obs(&self, w: &World, o: &mut [f32]) {
        o.iter_mut().for_each(|x| *x = 0.0);
        let Some((me, why, slots, _)) = &self.q else { return };
        let b = &self.belief;
        let r = b.resources_stock;
        let mine = b.own_entity(*me);
        let at = mine.map_or(Vec2::ZERO, |e| e.pos);
        let count = |k: UnitKind| b.own_entities().iter().filter(|e| e.kind == k && e.is_alive()).count() as f32;
        let p = w.player(self.player);
        let kind = mine.map(|e| e.kind);
        let sc = [
            r.food / 500.0,
            r.wood / 500.0,
            r.gold / 500.0,
            r.stone / 500.0,
            p.pop as f32 / 50.0,
            p.pop_cap as f32 / 50.0,
            (p.pop >= p.pop_cap) as u8 as f32,
            w.tick as f32 / TIME_SCALE as f32,
            count(UnitKind::Villager) / 30.0,
            count(UnitKind::Clubman) / 30.0,
            count(UnitKind::House) / 10.0,
            count(UnitKind::Barracks) / 3.0,
            count(UnitKind::StoragePit) / 3.0,
            count(UnitKind::Granary) / 3.0,
            b.enemy_units().iter().filter(|e| !e.is_dying && e.hp > 0.0).count() as f32 / 30.0,
            b.enemy_buildings().iter().filter(|e| !e.is_dying && e.hp > 0.0).count() as f32 / 10.0,
            (kind == Some(UnitKind::Villager)) as u8 as f32,
            (kind == Some(UnitKind::Clubman)) as u8 as f32,
            (kind == Some(UnitKind::TownCenter)) as u8 as f32,
            (kind == Some(UnitKind::Barracks)) as u8 as f32,
            mine.map_or(0.0, |e| e.hp / e.max_hp.max(1.0)),
            mine.map_or(0.0, |e| e.carry_amount / 20.0),
            (*why == Why::Reask) as u8 as f32,
            b.unexplored_fraction(),
        ];
        o[..sc.len()].copy_from_slice(&sc);
        o[sc.len() + (p.age as usize).min(3)] = 1.0;
        // 1 once done; while researching (the Tool Age at the TC, say) the part done so far.
        for (i, &t) in TECHS.iter().enumerate() {
            let t = t as usize;
            o[sc.len() + 4 + i] = match w.tech_state(self.player, t) {
                aoe_core::tech::tech_state::DONE => 1.0,
                aoe_core::tech::tech_state::RESEARCHING => {
                    let total = w.techs().get(t).map_or(1.0, |d| d.research_time as f32).max(1.0);
                    (w.tech_progress(self.player, t) / total).clamp(0.0, 0.99)
                }
                _ => 0.0,
            };
        }
        let enemy = side_player(1 - (self.player.0 as usize - 1));
        let (nw_me, nw_en) = (networth(w, self.player), networth(w, enemy));
        let army = w.entities.iter().filter(|e| e.owner == enemy && e.kind == UnitKind::Clubman && !e.is_dying()).count();
        o[S..S + 4].copy_from_slice(&[nw_me / 2000.0, nw_en / 2000.0, (nw_me - nw_en) / 2000.0, army as f32 / 30.0]);
        let len = self.lesson.ticks();
        if len > 0 {
            o[S + 4] = 1.0;
            o[S + 5] = len.saturating_sub(w.tick) as f32 / len as f32;
        } else {
            // A capped full game: the time left before the draw, for the critic.
            let cap = CAP.load(std::sync::atomic::Ordering::Relaxed);
            if cap > 0 {
                o[S + 5] = cap.saturating_sub(w.tick) as f32 / cap as f32;
            }
        }
        let li = self.lesson.index();
        if li < EXTRA_P {
            o[S + P_BASE + li] = 1.0;
        }
        let home_pos = self
            .own_drops()
            .into_iter()
            .min_by(|a, b| a.distance(at).total_cmp(&b.distance(at)))
            .or_else(|| b.own_buildings().min_by(|a, b| a.pos.distance(at).total_cmp(&b.pos.distance(at))).map(|e| e.pos))
            .unwrap_or(at);
        let (mw, mh) = (w.map.width as f32, w.map.height as f32);
        for (j, s) in slots.iter().enumerate() {
            let row = &mut o[S + P + j * F..S + P + (j + 1) * F];
            let mut carry_kind = None;
            let mut carry_hunt = false;
            let (pos, hp, res, carry, idle, seen, vis) = match s.owner {
                0 => match b.own_entity(s.id) {
                    Some(e) => {
                        carry_kind = e.carry_type.filter(|_| e.carry_amount > 0.0);
                        carry_hunt = e.carry_from_hunt;
                        (e.pos, e.hp / e.max_hp.max(1.0), 0.0, e.carry_amount / 20.0, (matches!(e.state, EntityState::Idle) || e.searching) as u8 as f32, 0.0, 1.0)
                    }
                    None => continue,
                },
                _ => match b.object(s.id) {
                    Some(e) => (
                        e.pos,
                        if e.max_hp > 0.0 { e.hp / e.max_hp } else { 0.0 },
                        e.resource_left / 400.0,
                        0.0,
                        0.0,
                        ((b.tick.saturating_sub(e.last_seen_tick)) as f32 / 900.0).min(1.0),
                        e.visible_now as u8 as f32,
                    ),
                    None => continue,
                },
            };
            let d = pos - at;
            row[F_VALID] = 1.0;
            row[1] = d.x / 16.0;
            row[2] = d.y / 16.0;
            row[3] = d.length() / 32.0;
            row[4] = pos.x / mw;
            row[5] = pos.y / mh;
            row[6 + s.owner as usize] = 1.0;
            row[9] = hp;
            row[10] = s.completed as u8 as f32;
            row[11] = res;
            row[12] = carry;
            row[13] = (j == 0) as u8 as f32;
            row[14] = idle;
            row[15] = seen;
            row[16] = vis;
            row[17 + UnitKind::ALL.iter().position(|&k| k == s.kind).unwrap_or(0)] = 1.0;
            row[F_BASE - 1] = s.carcass as u8 as f32;
            let dh = pos - home_pos;
            row[F_BASE] = dh.x / 16.0;
            row[F_BASE + 1] = dh.y / 16.0;
            row[F_BASE + 2] = dh.length() / 32.0;
            // What it carries (switching to another kind throws the load away); hunted meat
            // apart from other food (they go to different drop sites).
            match carry_kind {
                Some(aoe_core::ResourceType::Food) if carry_hunt => row[F_BASE + 7] = 1.0,
                Some(k) => row[F_BASE + 3 + k as usize] = 1.0,
                None => {}
            }
        }
        // Grid: see `GC`.
        let g0 = S + P + K * F;
        let cell = |p: Vec2| world_to_cell(w.map.width, w.map.height, p);
        let mut put = |ch: usize, p: Vec2, v: f32| {
            let i = g0 + ch * CELLS + cell(p);
            o[i] = (o[i] + v).min(1.0);
        };
        for e in b.own_entities().iter().filter(|e| e.is_alive()) {
            put(if e.kind.is_building() { 1 } else { 0 }, e.pos, 0.25);
            if e.is_completed {
                match e.kind {
                    UnitKind::Farm => put(5, e.pos, 0.5),
                    UnitKind::Granary => put(11, e.pos, 1.0),
                    UnitKind::StoragePit => put(12, e.pos, 1.0),
                    UnitKind::TownCenter => {
                        put(11, e.pos, 1.0);
                        put(12, e.pos, 1.0);
                    }
                    _ => {}
                }
            }
        }
        for e in b.enemy_units().iter().filter(|e| !e.is_dying && e.hp > 0.0) {
            put(2, e.pos, 0.25);
        }
        for e in b.enemy_buildings().iter().filter(|e| !e.is_dying && e.hp > 0.0) {
            put(3, e.pos, 0.5);
        }
        for e in b.trees().iter().filter(|e| e.is_live_resource()) {
            put(4, e.pos, 0.05);
        }
        for e in b.resources().iter().filter(|e| e.is_live_resource()) {
            match e.kind {
                UnitKind::BerryBush => put(5, e.pos, 0.2),
                UnitKind::GoldMine => put(8, e.pos, 0.25),
                UnitKind::StoneMine => put(9, e.pos, 0.25),
                _ => {}
            }
        }
        for e in b.wildlife().iter().filter(|e| e.is_live_wildlife() || (e.is_carcass && e.is_live_resource())) {
            put(10, e.pos, 0.25);
        }
        put(7, at, 1.0);
        let (wi, hi) = (b.width, b.height);
        for c in 0..CELLS {
            let (gx, gy) = (c % G, c / G);
            let (x0, x1, y0, y1) = (gx * wi / G, (gx + 1) * wi / G, gy * hi / G, (gy + 1) * hi / G);
            let n = ((x1 - x0) * (y1 - y0)).max(1);
            let ex = (y0..y1).map(|y| (x0..x1).filter(|&x| b.fog[y * wi + x] != FogState::Unexplored).count()).sum::<usize>();
            o[g0 + 6 * CELLS + c] = ex as f32 / n as f32;
        }
    }

    /// The script-free answer used when the episode is over for this side but its units still
    /// stand (never: the game ends for both at once) — kept for symmetry with tests.
    fn answer(&mut self, w: &World, a: UnitAction) {
        let Some((me, _, slots, _)) = self.q.take() else { return };
        self.steps += 1;
        // A script took the unit while its question was out (a hunt's team, a lion fight):
        // the script has it, the policy's answer is dropped.
        if self.hunting(me) {
            self.script_dropped += 1;
            return;
        }
        if let Some(c) = self.berry_order(me, a.verb) {
            if let Command::Gather { target, .. } = &c {
                self.berry_sent.push((me, *target));
                self.berry_crew.push(me);
                self.berry_order_at.insert(me, w.tick);
                if self.berry_patch.is_none() {
                    self.berry_patch = self.belief.live_resources(UnitKind::BerryBush).find(|b| b.id == *target).map(|b| b.pos);
                }
            }
            if IMITATE.load(std::sync::atomic::Ordering::Relaxed) {
                self.imitate_orders(w, std::slice::from_ref(&c));
            }
            self.cmds.push((self.player, c));
            return;
        }
        self.verb_hist[a.verb] += 1;
        let pl = self.player;
        let at = |c: usize| cell_center(w.map.width, w.map.height, c);
        let cmd = if a.verb == WOOD {
            self.home_tree(w, me).map(|target| {
                self.wood_given.retain(|g| g.0 != me && w.tick < g.2 + WOOD_WALK);
                self.wood_given.push((me, target, w.tick));
                let c = Command::Gather { units: vec![me], target };
                if IMITATE.load(std::sync::atomic::Ordering::Relaxed) {
                    self.imitate_orders(w, std::slice::from_ref(&c));
                }
                c
            })
        } else if a.verb == LION {
            if let Some(l) = self.lion_option(me) {
                let at = self.belief.own_entity(me).map_or(Vec2::ZERO, |e| e.pos);
                let mut near: Vec<(EntityId, f32)> = self
                    .belief
                    .own_villagers()
                    .filter(|v| v.is_alive() && v.id != me && !self.hunting(v.id) && !matches!(v.state, EntityState::Build(_)))
                    .map(|v| (v.id, v.pos.distance(at)))
                    .filter(|x| x.1 <= LION_NEAR)
                    .collect();
                near.sort_by(|a, b| a.1.total_cmp(&b.1));
                let team: Vec<EntityId> = std::iter::once(me).chain(near.iter().take(LION_HELP).map(|x| x.0)).collect();
                self.queue.retain(|q| !team.contains(&q.0));
                self.lion = Some(LionFight { lion: l, team, since: w.tick, seen: w.tick, last_order: 0 });
            }
            None
        } else if a.verb == BG_SCRIPT {
            if self.bg_allowed(w) && !self.bg2_waits() {
                self.queue.retain(|q| q.0 != me);
                self.bg_job = Some(HouseJob { v: me, since: w.tick, built_at: None, last_order: 0 });
            }
            None
        } else if a.verb == SCOUT {
            let home = self.belief.own_buildings().find(|b| b.kind == UnitKind::TownCenter).map_or(Vec2::ZERO, |b| b.pos);
            if self.scout.is_none() {
                self.queue.retain(|q| q.0 != me);
                self.scout = Some((crate::skills::scout::Scout::new(me, home), w.tick));
            }
            None
        } else if a.verb == HOUSE {
            if self.house_allowed(w) && !self.houses_full(w) {
                self.house_job = Some(HouseJob { v: me, since: w.tick, built_at: None, last_order: 0 });
            }
            None
        } else if a.verb == GAZELLE {
            self.hunt_gazelles(w, me);
            None
        } else if a.verb >= STEP_BASE {
            let (dx, dy, _) = STEPS[a.verb - STEP_BASE];
            let from = self.belief.own_entity(me).map_or(Vec2::ZERO, |e| e.pos);
            self.stepped.insert(me);
            // A walk stops `STOP_SHORT` before its goal: aim that much past the next tile.
            let d = Vec2::new(dx as f32, dy as f32);
            Some(Command::Move { units: vec![me], target: from + d + d.normalize() * STOP_SHORT })
        } else if a.verb >= RESEARCH_BASE {
            Some(Command::Research { building: me, tech: TECHS[a.verb - RESEARCH_BASE] })
        } else if a.verb >= TRAIN_BASE {
            Some(Command::Train { building: me, kind: TRAIN_KINDS[a.verb - TRAIN_BASE] })
        } else if a.verb >= BUILD_BASE {
            let kind = BUILD_KINDS[a.verb - BUILD_BASE];
            let from = self.belief.own_entity(me).map_or(Vec2::ZERO, |e| e.pos);
            let reach = cell_reach(w.map.width, w.map.height);
            // The cell's mask may be up to BUILD_MASK_EVERY frames old: re-check placement.
            self.build_masks_at = None;
            if kind == UnitKind::Barracks && HOOK_BB_TOOL.load(std::sync::atomic::Ordering::Relaxed) && w.player(pl).age == aoe_core::Age::Stone {
                None
            } else if kind == UnitKind::Granary && self.bg2_waits() {
                // "BG2 after BS": no second Granary before a Storage Pit.
                None
            } else if kind == UnitKind::House && self.houses_full(w) {
                // "force 3 BE first two age": no more houses before the Bronze Age.
                None
            } else if kind == UnitKind::House && HOOK_SMART_BE.load(std::sync::atomic::Ordering::Relaxed) {
                // Never nearer the TC than a farm and a lane: no such spot, called off.
                self.smart_be_spot(w, me).map(|tile| {
                    let c = Command::Build { builders: vec![me], kind, tile };
                    if IMITATE.load(std::sync::atomic::Ordering::Relaxed) {
                        self.imitate_orders(w, std::slice::from_ref(&c));
                    }
                    c
                })
            } else if kind == UnitKind::Granary && HOOK_BG.load(std::sync::atomic::Ordering::Relaxed) {
                // The hook: by the berries whatever cell was picked, the spot imitated; called
                // off when no berry patch lacks a Granary.
                self.berry_spot(w, me).map(|tile| {
                    let c = Command::Build { builders: vec![me], kind, tile };
                    if IMITATE.load(std::sync::atomic::Ordering::Relaxed) {
                        self.imitate_orders(w, std::slice::from_ref(&c));
                    }
                    c
                })
            } else if kind == UnitKind::StoragePit && self.first_bs_hook() {
                // The hook (the action stays allowed; the script steps in as it is carried
                // out): no Granary yet, the build is called off (the villager keeps its job);
                // else by the forest, whatever cell was picked, the spot imitated.
                let granary = self.belief.own_buildings().any(|b| b.kind == UnitKind::Granary);
                match self.forest_spot_cached(w).filter(|_| granary) {
                    None => None,
                    Some(tile) => {
                        let c = Command::Build { builders: vec![me], kind, tile };
                        if IMITATE.load(std::sync::atomic::Ordering::Relaxed) {
                            self.imitate_orders(w, std::slice::from_ref(&c));
                        }
                        Some(c)
                    }
                }
            } else {
                spot_for_building(w, &self.belief, kind, at(a.cell), reach, from, true).map(|tile| Command::Build { builders: vec![me], kind, tile })
            }
        } else {
            self.core_answer(w, me, &slots, a)
        };
        if let Some(c) = cmd {
            self.cmds.push((pl, c));
        }
    }

    fn core_answer(&mut self, w: &World, me: EntityId, slots: &[Slot], a: UnitAction) -> Option<Command> {
        let at = |c: usize| cell_center(w.map.width, w.map.height, c);
        let verb = [Verb::Hold, Verb::Move, Verb::Click, Verb::Elephant, Verb::Keep][a.verb];
        match verb {
            Verb::Hold => {
                let is_bld = self.belief.own_entity(me).is_some_and(|e| e.kind.is_building());
                (!is_bld).then(|| Command::Stop { units: vec![me] })
            }
            Verb::Keep => None,
            Verb::Move => Some(Command::Move { units: vec![me], target: at(a.cell) }),
            Verb::Click => slots.get(a.slot).map(|s| match s.owner {
                0 if s.kind == UnitKind::Farm && s.completed && !s.damaged => Command::Gather { units: vec![me], target: s.id },
                0 => Command::RepairOrBuild { builders: vec![me], target: s.id },
                1 => Command::AttackUnit { units: vec![me], target: s.id },
                _ => {
                    let vil = self.belief.own_entity(me).is_some_and(|e| e.kind == UnitKind::Villager);
                    if vil { Command::Gather { units: vec![me], target: s.id } } else { Command::AttackUnit { units: vec![me], target: s.id } }
                }
            }),
            Verb::Elephant => {
                if let Some((el, team)) = self.elephant_option(me)
                    && let Some(h) = crate::skills::elephant::ElephantHunt::new(w, &self.belief, el, &team, crate::skills::elephant::Way::Lure)
                {
                    // The team leaves the questions until the hunt lets each go.
                    self.queue.retain(|q| !team.contains(&q.0));
                    self.el_taken.push(el);
                    self.el.push(h);
                }
                None
            }
        }
    }

    fn phi(&self, w: &World) -> f32 {
        // A lesson pays its outcome as it comes in, plus its shaping on the way (the total
        // is the final score: `take_reward` pays `result - phi` at the end). The full game:
        // the resources brought home, less the enemy's (kept, not paid back).
        if let Some(sc) = self.lesson.score(w, self.player, &self.track) {
            return sc + self.lesson.shaping(&self.track);
        }
        let enemy = side_player(1 - (self.player.0 as usize - 1));
        let k = f32::from_bits(GATHER_SHAPE.load(std::sync::atomic::Ordering::Relaxed));
        let explored = explore_reward(self.explored.map_or(0.0, |(start, now)| now - start));
        let kd = f32::from_bits(DROP_SHAPE.load(std::sync::atomic::Ordering::Relaxed));
        let kb = k * f32::from_bits(BUILD_COST.load(std::sync::atomic::Ordering::Relaxed));
        let mine = k * self.eco[0] / 100.0 + kd * self.trips[0] / 1000.0 - kb * self.built[0] / 100.0 + vil_reward(self.vils[0], w.player(self.player).age) + age_reward(w, self.player) + explored;
        // Fighting: value destroyed less value lost (zero-sum whatever `GATHER_VS_ENEMY`).
        let kill = f32::from_bits(KILL_SHAPE.load(std::sync::atomic::Ordering::Relaxed));
        let fight = kill * (self.lost[1] - self.lost[0]) / 100.0;
        let theirs = if GATHER_VS_ENEMY.load(std::sync::atomic::Ordering::Relaxed) { k * self.eco[1] / 100.0 + kd * self.trips[1] / 1000.0 - kb * self.built[1] / 100.0 + vil_reward(self.vils[1], w.player(enemy).age) + age_reward(w, enemy) } else { 0.0 };
        mine - theirs + fight
    }

    /// Reward since the last call; the end part once the game is over. A lesson's shaping is
    /// paid back at the end (its total is its score); the full game's economy reward is kept.
    fn take_reward(&mut self, w: &World) -> Option<f32> {
        let phi = self.phi(w);
        let first = self.last.is_none();
        let mut r = phi - self.last.unwrap_or(phi);
        self.last = Some(phi);
        if let Some(res) = self.result {
            r += if self.lesson == Lesson::Full { res * f32::from_bits(WIN_WEIGHT.load(std::sync::atomic::Ordering::Relaxed)) } else { res - phi };
            return Some(r);
        }
        (!first).then_some(r)
    }
}

/// Who plays side 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opponent {
    /// The policy (self-play): both sides are trajectories.
    Policy,
    /// The engine's `ScriptedAi`.
    Bot,
}

pub struct Game {
    pub w: World,
    pub seed: u64,
    pub sides: Vec<Side>,
    bot: Option<ScriptedAi>,
    pub cur: usize,
    pub done: bool,
    pub lesson: Lesson,
    /// Seconds spent in: questions, world step, beliefs, gazelle hunts, events, obs, answers.
    pub prof: [f64; 7],
    stream: Option<(Arc<StreamHub>, usize, u64)>,
    log: Vec<String>,
    /// The game so far, for `aoe-client --watch` (streamed games only).
    rec: Option<aoe_core::Replay>,
    /// A person's game played back (`demo_samples`): its orders move the world, the sides'
    /// answers are only read.
    demo: Option<Demo>,
    /// Full games: the players' units and buildings alive at the last count (owner, value),
    /// and the value each player has lost (by player id).
    alive: HashMap<EntityId, (u8, f32)>,
    lost: [f32; 3],
    /// Cost of the buildings each player placed after the start (`BUILD_COST`).
    built: [f32; 3],
    /// Full games, by player id: resources brought home at the last count, and those
    /// gathered per age (`eco_phase`) and resource.
    eco_last: [[f32; 4]; 3],
    eco_by: [[[f32; 4]; 3]; 3],
    /// The same for short trips.
    trip_last: [[f32; 4]; 3],
    trip_by: [[[f32; 4]; 3]; 3],
}

/// A demonstration played back: the replay, the first command not played yet, the first
/// tick the world differed from the recording.
struct Demo {
    rep: aoe_core::Replay,
    next: usize,
    diverged: Option<u64>,
}

/// What a person's game teaches: the policy's questions on the way, the answer the person
/// gave each (by what they ordered next), the return from there.
#[derive(Default)]
pub struct DemoSet {
    pub obs: Vec<f32>,
    pub mask: Vec<bool>,
    pub act: Vec<UnitAction>,
    pub ret: Vec<f32>,
    /// Questions per answer kind (taken, or left out and why).
    pub kinds: std::collections::BTreeMap<&'static str, usize>,
    pub diverged: Option<u64>,
    pub result: f32,
}

/// Every demonstration (`*.json`) in `dir`, read back (`demo_samples`) and put together;
/// a line per file of what was taken.
pub fn load_demos(dir: &str, dat: Option<&aoe_assets::DatFile>) -> DemoSet {
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).filter(|f| f.extension().is_some_and(|x| x == "json")).collect())
        .unwrap_or_default();
    files.sort();
    let sets: Vec<(String, Result<DemoSet, String>)> = files
        .par_iter()
        .map(|f| {
            let name = f.file_name().unwrap().to_string_lossy().to_string();
            let set = std::fs::read_to_string(f)
                .map_err(|e| e.to_string())
                .and_then(|t| serde_json::from_str::<aoe_core::Replay>(&t).map_err(|e| e.to_string()))
                .and_then(|r| demo_samples(&r, dat));
            (name, set)
        })
        .collect();
    let mut all = DemoSet::default();
    for (name, set) in sets {
        match set {
            Ok(s) => {
                let kinds: Vec<String> = s.kinds.iter().map(|(k, n)| format!("{k} {n}")).collect();
                let lech = s.diverged.map_or(String::new(), |t| format!(" · LỆCH từ phút {:.1} (engine đã đổi: chỉ lấy phần trước)", t as f32 / 1800.0));
                println!("  {name}: {} mẫu, điểm {:.2}{lech} | {}", s.act.len(), s.result, kinds.join(", "));
                for (k, n) in s.kinds {
                    *all.kinds.entry(k).or_insert(0) += n;
                }
                all.obs.extend(s.obs);
                all.mask.extend(s.mask);
                all.act.extend(s.act);
                all.ret.extend(s.ret);
            }
            Err(e) => println!("  {name}: {e}"),
        }
    }
    all
}

/// The units and buildings command `c` is about.
fn demo_named(c: &Command) -> Vec<EntityId> {
    match c {
        Command::Move { units, .. }
        | Command::AttackMove { units, .. }
        | Command::AttackUnit { units, .. }
        | Command::Gather { units, .. }
        | Command::DropOff { units, .. }
        | Command::Stop { units }
        | Command::Heal { units, .. }
        | Command::AttackGround { units, .. } => units.clone(),
        Command::Build { builders, .. } | Command::RepairOrBuild { builders, .. } | Command::BuildWall { builders, .. } => builders.clone(),
        Command::Train { building, .. } | Command::Research { building, .. } | Command::Untrain { building, .. } | Command::SetRally { building, .. } => vec![*building],
        Command::AdvanceAge { town_center } => vec![*town_center],
        _ => Vec::new(),
    }
}

/// A re-asked unit's answer is the order the person gave it within this many frames.
const DEMO_REASK_WINDOW: u64 = 90;

/// Plays back a person's game of a lesson (`aoe-client --play`, P1 the person) and reads
/// from it what the policy should have answered at each of its questions: a walk becomes
/// one-tile steps toward where the unit was sent, a right-click on a listed target a click
/// on its slot, a build its verb and cell, a busy unit given nothing new keeps at its work.
/// Questions the person did not answer (an idle unit left idle) and answers the lesson
/// forbids are left out.
pub fn demo_samples(rep: &aoe_core::Replay, dat: Option<&aoe_assets::DatFile>) -> Result<DemoSet, String> {
    let lesson = Lesson::parse(&rep.lesson).ok_or_else(|| format!("no lesson {:?}", rep.lesson))?;
    let mut w = World::new(rep.config.clone(), dat);
    if let Some(s) = &rep.setup {
        w.apply_setup(s);
    }
    let mut g = Game::demo(w, lesson, rep.clone());
    let mut out = DemoSet::default();
    let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
    let mut phis = Vec::new();
    let hold = UnitAction { verb: Verb::Hold as usize, slot: 0, cell: 0 };
    while !g.done {
        // The world no longer as recorded (the engine changed since): what came before stays.
        if g.demo.as_ref().is_some_and(|d| d.diverged.is_some()) {
            break;
        }
        g.obs(&mut o, &mut m);
        let (a, kind) = g.demo_label(&m);
        *out.kinds.entry(kind).or_insert(0) += 1;
        match a {
            Some(a) => {
                out.obs.extend_from_slice(&o);
                out.mask.extend_from_slice(&m);
                out.act.push(a);
                phis.push(g.sides[0].phi(&g.w));
                g.act(a);
            }
            None => g.act(hold),
        }
    }
    out.result = g.sides[0].result.unwrap_or_else(|| g.sides[0].phi(&g.w));
    out.ret = phis.iter().map(|p| out.result - p).collect();
    out.diverged = g.demo.as_ref().and_then(|d| d.diverged);
    Ok(out)
}

/// What a unit of side 1 is doing, for the live page.
fn job_label(w: &World, e: &Entity) -> &'static str {
    let res = |k: Option<UnitKind>| match k {
        Some(UnitKind::Tree) => "wood",
        Some(UnitKind::BerryBush) => "berries",
        Some(UnitKind::Gazelle) => "gazelle",
        Some(UnitKind::Elephant) => "elephant",
        Some(UnitKind::GoldMine | UnitKind::StoneMine) => "scout",
        _ => "free",
    };
    match &e.state {
        EntityState::AttackUnit(t) => match w.entity(*t) {
            Some(x) if x.owner.is_gaia() && e.kind == UnitKind::Villager => res(Some(x.kind)),
            _ => "attack",
        },
        _ if e.kind != UnitKind::Villager => "club",
        EntityState::Gather { kind, .. } => res(Some(*kind)),
        EntityState::ReturnResource { res_kind, .. } => res(*res_kind),
        EntityState::Build(_) => "build",
        EntityState::Move(_) | EntityState::AttackMove(_) => "move",
        _ => "free",
    }
}

/// The legal move (or step) most toward `to` from `at`, under mask `m`.
fn step_toward(w: &World, at: Vec2, m: &[bool], to: Vec2) -> Option<UnitAction> {
    if m[Verb::Move as usize] && !(0..STEPS.len()).any(|i| m[STEP_BASE + i]) {
        return Some(UnitAction { verb: Verb::Move as usize, slot: 0, cell: world_to_cell(w.map.width, w.map.height, to) });
    }
    let dir = to - at;
    if dir.length() < 0.7 {
        return None;
    }
    let dir = dir.normalize();
    (0..STEPS.len())
        .filter(|&i| m[STEP_BASE + i])
        .map(|i| (i, Vec2::new(STEPS[i].0 as f32, STEPS[i].1 as f32).normalize().dot(dir)))
        .filter(|&(_, d)| d > 0.0)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| UnitAction { verb: STEP_BASE + i, slot: 0, cell: 0 })
}

/// Whether `a` is allowed under mask `m` (its verb, and its slot or cell).
fn action_legal(m: &[bool], a: &UnitAction) -> bool {
    m[a.verb]
        && (a.verb != Verb::Move as usize || m[N_VERBS + K + a.cell])
        && (a.verb != Verb::Click as usize || m[N_VERBS + a.slot])
        && (!(BUILD_BASE..TRAIN_BASE).contains(&a.verb) || m[N_VERBS + K + (1 + a.verb - BUILD_BASE) * CELLS + a.cell])
}

/// `a` when legal under `m`, else nothing and why.
fn checked(a: Option<UnitAction>, kind: &'static str, m: &[bool]) -> (Option<UnitAction>, &'static str) {
    match a {
        Some(a) if action_legal(m, &a) => (Some(a), kind),
        Some(_) => (None, "bỏ: lệnh bị cấm"),
        None if kind.starts_with("bỏ") => (None, kind),
        None => (None, "bỏ: không bước được"),
    }
}

/// The policy's action nearest the order `c` given to a unit at `at` (asked with `slots`,
/// mask `m`): a person's (`demo_label`) or a script's (`Side::imitate_orders`).
fn command_action(w: &World, player: PlayerId, at: Vec2, slots: &[Slot], m: &[bool], c: &Command) -> (Option<UnitAction>, &'static str) {
    let step_to = |to: Vec2| step_toward(w, at, m, to);
    let verb = |v: usize| UnitAction { verb: v, slot: 0, cell: 0 };
    match c {
        Command::Move { target, .. } | Command::AttackMove { target, .. } => (step_to(*target), "bước"),
        Command::Gather { target, .. } | Command::AttackUnit { target, .. } | Command::RepairOrBuild { target, .. } => {
            match slots.iter().position(|s| s.id == *target) {
                Some(j) if m[N_VERBS + j] => (Some(UnitAction { verb: Verb::Click as usize, slot: j, cell: 0 }), "click"),
                // Not in the list (too far): walk toward it.
                None => (w.entity(*target).and_then(|t| step_to(t.pos)), "bước tới đích"),
                Some(_) => (None, "bỏ: lệnh bị cấm"),
            }
        }
        Command::Build { kind, tile, .. } => match BUILD_KINDS.iter().position(|k| k == kind) {
            Some(i) => {
                let at = Vec2::new(tile.0 as f32 + 1.0, tile.1 as f32 + 1.0);
                (Some(UnitAction { verb: BUILD_BASE + i, slot: 0, cell: world_to_cell(w.map.width, w.map.height, at) }), "xây")
            }
            None => (None, "bỏ: lệnh khác"),
        },
        Command::Train { kind, .. } => (TRAIN_KINDS.iter().position(|k| k == kind).map(|i| verb(TRAIN_BASE + i)), "ra quân"),
        Command::Research { tech, .. } => (TECHS.iter().position(|t| t == tech).map(|i| verb(RESEARCH_BASE + i)), "nghiên cứu"),
        Command::AdvanceAge { .. } => {
            let tech = match w.player(player).age {
                aoe_core::Age::Stone => 101,
                aoe_core::Age::Tool => 102,
                _ => 103,
            };
            (Some(research_verb(tech)).map(verb), "lên đời")
        }
        Command::Stop { .. } => (Some(verb(Verb::Hold as usize)), "dừng"),
        _ => (None, "bỏ: lệnh khác"),
    }
}

impl Game {
    pub fn new(w: World, seed: u64, opp: Opponent) -> Self {
        Self::with_lesson(w, seed, opp, Lesson::Full)
    }

    /// A game of `lesson`, whose start `w` already is (`Lesson::setup`).
    pub fn with_lesson(w: World, seed: u64, opp: Opponent, lesson: Lesson) -> Self {
        let n = if opp == Opponent::Policy { SIDES } else { 1 };
        let sides = (0..n)
            .map(|s| {
                let mut side = as_player(side_player(s), || Side::new(&w, s));
                side.lesson = lesson;
                side
            })
            .collect();
        let bot = (opp == Opponent::Bot).then(|| ScriptedAi::new(side_player(1)));
        let mut g = Game { w, seed, sides, bot, cur: 0, done: false, lesson, prof: [0.0; 7], stream: None, log: Vec::new(), rec: None, demo: None, alive: HashMap::new(), lost: [0.0; 3], built: [0.0; 3], eco_last: [[0.0; 4]; 3], eco_by: [[[0.0; 4]; 3]; 3], trip_last: [[0.0; 4]; 3], trip_by: [[[0.0; 4]; 3]; 3] };
        g.rec = Some(aoe_core::Replay::new(0, g.w.config.clone()));
        g.run();
        g
    }

    /// A person's game of `lesson` played back from `rep` (P1 asked, nothing ordered).
    fn demo(w: World, lesson: Lesson, rep: aoe_core::Replay) -> Self {
        let mut side = as_player(side_player(0), || Side::new(&w, 0));
        side.lesson = lesson;
        side.demo_walk = Some(HashMap::new());
        let demo = Some(Demo { rep, next: 0, diverged: None });
        let mut g = Game { w, seed: 0, sides: vec![side], bot: None, cur: 0, done: false, lesson, prof: [0.0; 7], stream: None, log: Vec::new(), rec: None, demo, alive: HashMap::new(), lost: [0.0; 3], built: [0.0; 3], eco_last: [[0.0; 4]; 3], eco_by: [[[0.0; 4]; 3]; 3], trip_last: [[0.0; 4]; 3], trip_by: [[[0.0; 4]; 3]; 3] };
        g.run();
        g
    }

    /// The person's answer to P1's open question (`demo_samples`), and what kind it is.
    fn demo_label(&self, m: &[bool]) -> (Option<UnitAction>, &'static str) {
        let (side, w) = (&self.sides[0], &self.w);
        let (Some((me, why, slots, _)), Some(d)) = (&side.q, &self.demo) else { return (None, "bỏ: không câu hỏi") };
        let me = *me;
        let Some(e) = w.entity(me) else { return (None, "bỏ: không câu hỏi") };
        let window = match why {
            Why::Idle => IDLE_AGAIN,
            Why::Reask => DEMO_REASK_WINDOW,
            Why::Prod => PROD_AGAIN,
        };
        let involves = |c: &Command| demo_named(c).contains(&me);
        let next = d.rep.cmds[d.next..].iter().take_while(|c| c.0 <= w.tick + window).find(|c| c.1 == side.player && involves(&c.2)).map(|c| &c.2);
        let step_to = |to: Vec2| step_toward(w, e.pos, m, to);
        let verb = |v: usize| UnitAction { verb: v, slot: 0, cell: 0 };
        let (a, kind) = match next {
            None => match (why, &e.state) {
                // A long walk the person gave goes on: the next step of it.
                (Why::Reask | Why::Idle, EntityState::Move(goal) | EntityState::AttackMove(goal)) => (step_to(*goal), "bước (đang đi)"),
                (Why::Reask, _) => (Some(verb(Verb::Keep as usize)), "giữ việc"),
                _ => (None, "bỏ: rảnh, không lệnh"),
            },
            Some(c) => command_action(w, side.player, e.pos, slots, m, c),
        };
        checked(a, kind, m)
    }

    /// Records that the world was edited before the first tick (a lesson's setup, from
    /// `World::setup_since`), so the replay starts where the game did.
    pub fn set_setup(&mut self, s: aoe_core::WorldSetup) {
        if let Some(r) = &mut self.rec {
            r.setup = Some(s);
        }
    }

    /// Units and buildings of the players gone since the last count (dead, destroyed, or
    /// converted): their value is added to their owner's losses, and the sides told.
    fn count_losses(&mut self) {
        let mut now = HashMap::with_capacity(self.alive.len() + 8);
        // The first count is the start: what stands then was not built.
        let started = !self.alive.is_empty();
        for e in &self.w.entities {
            let o = e.owner.0;
            if !(o == 1 || o == 2) || e.is_dying() || e.hp <= 0.0 || e.is_carcass {
                continue;
            }
            let v = match self.alive.get(&e.id) {
                Some(&(po, v)) if po == o => v,
                _ => {
                    if started && e.kind.is_building() && !self.alive.contains_key(&e.id) {
                        let c = self.w.unit_cost(e.owner, e.kind);
                        self.built[o as usize] += c.food + c.wood + c.gold + c.stone;
                    }
                    loss_value(&self.w, e.owner, e.kind)
                }
            };
            now.insert(e.id, (o, v));
        }
        for (id, (o, v)) in &self.alive {
            if now.get(id).is_none_or(|&(no, _)| no != *o) {
                self.lost[*o as usize] += v;
            }
        }
        self.alive = now;
        for side in &mut self.sides {
            let me = side.player.0 as usize;
            side.lost = [self.lost[me], self.lost[3 - me]];
            side.built = [self.built[me], self.built[3 - me]];
        }
    }

    /// Resources brought home since the last count, put to the age each player gathers for.
    fn count_gathering(&mut self) {
        for o in 1..=2usize {
            let p = side_player(o - 1);
            let g = self.w.player(p).stats.gathered;
            let now = [g.food, g.wood, g.gold, g.stone];
            let ph = eco_phase(&self.w, p);
            for r in 0..4 {
                self.eco_by[o][ph][r] += (now[r] - self.eco_last[o][r]).max(0.0);
            }
            self.eco_last[o] = now;
            let t = self.w.player(p).stats.short_trips;
            let now = [t.food, t.wood, t.gold, t.stone];
            for r in 0..4 {
                self.trip_by[o][ph][r] += (now[r] - self.trip_last[o][r]).max(0.0);
            }
            self.trip_last[o] = now;
        }
        let v = [0.0, eco_value(&self.eco_by[1]), eco_value(&self.eco_by[2])];
        let t = [0.0, trips_value(&self.trip_by[1]), trips_value(&self.trip_by[2])];
        let mut vils = [0u32; 3];
        for e in &self.w.entities {
            if e.kind == UnitKind::Villager && (e.owner.0 == 1 || e.owner.0 == 2) && !e.is_dying() && e.hp > 0.0 {
                vils[e.owner.0 as usize] += 1;
            }
        }
        for side in &mut self.sides {
            let me = side.player.0 as usize;
            side.vils = [vils[me], vils[3 - me]];
            side.eco = [v[me], v[3 - me]];
            side.trips = [t[me], t[3 - me]];
        }
    }

    /// The game recorded so far (config, setup, commands), for the game client.
    pub fn replay(&self) -> Option<&aoe_core::Replay> {
        self.rec.as_ref()
    }

    /// Streams this game (P1's view) as env `env` of the live page.
    pub fn attach_stream(&mut self, hub: Arc<StreamHub>, env: usize, game_id: u64) {
        hub.push_meta(env, game_id, self.seed, 0, None, &self.w);
        if let Some(r) = &mut self.rec {
            r.game_id = game_id;
        }
        self.stream = Some((hub, env, game_id));
        self.push_frame(true);
    }

    fn push_frame(&mut self, fog: bool) {
        let Some((hub, env, id)) = &self.stream else { return };
        if !hub.has_clients() {
            return;
        }
        let w = &self.w;
        let job = |e: &Entity| job_label(w, e);
        let info = FrameInfo { job: &job, log: &self.log, tool: None, clicked: None };
        hub.push_frame_with(*env, *id, w, &info, None, fog);
        self.log.clear();
    }

    /// Runs until a side has a question or the game is over.
    fn run(&mut self) {
        loop {
            let t = Instant::now();
            for s in 0..self.sides.len() {
                let side = &mut self.sides[s];
                let w = &self.w;
                if as_player(side.player, || side.next_question(w)) {
                    self.cur = s;
                    self.prof[0] += t.elapsed().as_secs_f64();
                    return;
                }
            }
            self.prof[0] += t.elapsed().as_secs_f64();
            let mut now: Cmds = Vec::new();
            for side in &mut self.sides {
                now.append(&mut side.cmds);
            }
            if let Some(b) = &mut self.bot {
                now.extend(b.decide(&self.w));
            }
            let t = Instant::now();
            if let Some(d) = &mut self.demo {
                // A person's game: their orders, not the sides'.
                if let Err(t) = d.rep.step(&mut self.w, &mut d.next) {
                    d.diverged.get_or_insert(t);
                }
                // A unit or building the person orders now is asked first (a busy one would
                // not be asked, and the order would teach nothing).
                let (now, p) = (self.w.tick, self.sides[0].player);
                let named: Vec<EntityId> = d.rep.cmds[d.next..].iter().take_while(|c| c.0 == now).filter(|c| c.1 == p).flat_map(|c| demo_named(&c.2)).collect();
                for id in named {
                    let why = if self.w.entity(id).is_some_and(|e| e.kind.is_building()) { Why::Prod } else { Why::Reask };
                    self.sides[0].push(id, why);
                }
            } else {
                if let Some(r) = &mut self.rec {
                    r.record(&self.w, &now);
                }
                self.w.step(&now);
                if let Some(r) = &mut self.rec {
                    r.after_step(&self.w);
                }
            }
            self.prof[1] += t.elapsed().as_secs_f64();
            for side in &mut self.sides {
                let w = &mut self.w;
                let prof = &mut self.prof;
                as_player(side.player, || {
                    let t = Instant::now();
                    side.belief.update(w);
                    let t1 = Instant::now();
                    side.step_scripts(w);
                    side.step_force_houses(w);
                    side.step_house(w);
                    side.step_bg(w);
                    side.step_force_bs(w);
                    side.step_lion(w);
                    side.step_berry(w);
                    let t2 = Instant::now();
                    side.steps_done(w);
                    if w.tick % EVENT_EVERY == 0 {
                        side.events(w);
                    }
                    prof[2] += (t1 - t).as_secs_f64();
                    prof[3] += (t2 - t1).as_secs_f64();
                    prof[4] += t2.elapsed().as_secs_f64();
                });
            }
            let lesson_len = self.lesson.ticks();
            if lesson_len == 0 && self.w.winner.is_none() && self.w.tick % 30 == 0 {
                let (a, b) = (side_player(0), side_player(1));
                match (hopeless(&self.w, a), hopeless(&self.w, b)) {
                    (true, false) => self.w.winner = Some(b),
                    (false, true) => self.w.winner = Some(a),
                    (true, true) => self.w.winner = Some(PlayerId(0)),
                    _ => {}
                }
            }
            if lesson_len > 0 {
                for side in &mut self.sides {
                    self.lesson.track(&self.w, side.player, &mut side.track);
                }
            } else {
                if self.w.tick % 30 == 0 {
                    for side in &mut self.sides {
                        if side.tool_at.is_none() && self.w.player(side.player).age >= aoe_core::Age::Tool {
                            side.tool_at = Some(self.w.tick);
                        }
                        let pct = 100.0 * (1.0 - side.belief.unexplored_fraction());
                        side.explored = Some((side.explored.map_or(pct, |e| e.0), pct));
                    }
                }
                if self.w.tick % 15 == 0 || self.w.winner.is_some() {
                    self.count_losses();
                    self.count_gathering();
                }
                if self.w.tick == 10 * 60 * 30 {
                    for side in &mut self.sides {
                        let vils = self.w.entities.iter().filter(|e| e.owner == side.player && e.kind == UnitKind::Villager && !e.is_dying() && e.hp > 0.0).count();
                        side.eco10 = Some((gathered(&self.w, side.player), vils as f32));
                    }
                }
            }
            let demo_over = self.demo.as_ref().is_some_and(|d| self.w.tick >= d.rep.ticks);
            let over = demo_over || if lesson_len > 0 {
                self.w.tick >= lesson_len || self.lesson.finished(&self.w, self.sides.iter().map(|s| &s.track))
            } else {
                self.w.winner.is_some() || capped(self.w.tick)
            };
            if self.stream.is_some() && (self.w.tick % 30 == 0 || over) {
                if over && lesson_len > 0 {
                    let sc: Vec<String> =
                        self.sides.iter().filter_map(|s| self.lesson.score(&self.w, s.player, &s.track)).map(|x| format!("{x:.2}")).collect();
                    self.log.push(format!("hết bài {}: điểm {}", self.lesson.name(), sc.join(" / ")));
                } else if over {
                    let t = self.w.tick / 30;
                    self.log.push(match self.w.winner {
                        Some(p) if p.0 == 0 => format!("{}:{:02} hòa (cả hai hết đường)", t / 60, t % 60),
                        Some(p) => format!("{}:{:02} phe {} thắng", t / 60, t % 60, p.0),
                        None => format!("{}:{:02} hòa (hết giờ)", t / 60, t % 60),
                    });
                }
                self.push_frame(over || self.w.tick % 150 == 0);
                // The game so far, every 2 game seconds, for `aoe-client --watch` (live).
                if !over
                    && self.w.tick % 60 == 0
                    && let (Some(r), Some((hub, env, _))) = (&self.rec, &self.stream)
                {
                    hub.push_live(*env, r);
                }
            }
            if over && let (Some(r), Some((hub, env, _))) = (&self.rec, &self.stream) {
                let mut r = r.clone();
                r.note = match self.w.winner {
                    _ if lesson_len > 0 => format!("bài {}", self.lesson.name()),
                    Some(p) if p.0 == 0 => "hòa (cả hai hết đường)".to_string(),
                    Some(p) => format!("phe {} thắng", p.0),
                    None => "hòa (hết giờ)".to_string(),
                };
                hub.push_replay(*env, &r);
                hub.push_live(*env, &r);
            }
            if over {
                for side in &mut self.sides {
                    if let Some(sc) = self.lesson.score(&self.w, side.player, &side.track) {
                        side.result = Some(sc);
                        side.q = None;
                        continue;
                    }
                    side.result = Some(match self.w.winner {
                        Some(p) if p == side.player => win_reward(self.w.tick),
                        Some(p) if p.0 == 0 => 0.0,
                        Some(_) => -1.0,
                        None => 0.0,
                    });
                    side.q = None;
                }
                self.done = true;
                return;
            }
        }
    }

    pub fn obs(&mut self, o: &mut [f32], m: &mut [bool]) {
        let t = Instant::now();
        let side = &self.sides[self.cur];
        side.obs(&self.w, o);
        m.copy_from_slice(&side.q.as_ref().unwrap().3);
        self.prof[5] += t.elapsed().as_secs_f64();
    }

    pub fn act(&mut self, a: UnitAction) {
        let t = Instant::now();
        let side = &mut self.sides[self.cur];
        let w = &self.w;
        as_player(side.player, || side.answer(w, a));
        self.prof[6] += t.elapsed().as_secs_f64();
        self.run();
    }

    pub fn ask_reward(&mut self) -> Option<f32> {
        let s = self.cur;
        self.sides[s].take_reward(&self.w)
    }

    pub fn end_reward(&mut self, s: usize) -> f32 {
        self.sides[s].take_reward(&self.w).unwrap_or(0.0)
    }

    pub fn episode(&self, s: usize) -> Episode {
        let r = self.sides[s].result.unwrap_or(0.0);
        Episode { ret: r, len: (self.w.tick / 30) as u32, success: r > 0.0 }
    }
}

/// A policy side's full game, for [`AsyncFightEnv::full_report`].
struct FullGame {
    bot: bool,
    result: f32,
    /// Resources brought home and villagers alive at 10 minutes.
    eco10: Option<(f32, f32)>,
    /// When it reached the Tool Age (frame).
    tool_at: Option<u64>,
    /// Value lost: `[own, the enemy's]`.
    lost: [f32; 2],
}

/// The last full games: wins against the bot (self-play wins and losses always balance), the
/// economy at 10 minutes (of the sides whose game got that far), the Tool Age.
pub struct FullReport {
    pub bot_games: usize,
    pub bot_wins: usize,
    pub gathered10: f32,
    pub vils10: f32,
    /// Share of sides that reached the Tool Age, and its mean minute among them.
    pub tool_share: f32,
    pub tool_min: f32,
    /// Mean value per game of enemy units and buildings destroyed, and of own lost.
    pub killed: f32,
    pub lost: f32,
}

/// Timing from [`AsyncFightEnv::collect`].
#[derive(Debug, Clone, Copy, Default)]
pub struct CollectStats {
    pub sim_wait_s: f64,
    pub infer_s: f64,
    pub infer_calls: usize,
    pub infer_items: usize,
}

enum Msg {
    Ask { env: usize, side: usize, obs: Vec<f32>, mask: Vec<bool>, rew: Option<f32>, lesson: Lesson },
    End { env: usize, side: usize, rew: f32, ep: Episode, verbs: [u32; N_VERBS], lesson: Lesson, bot: bool, eco10: Option<(f32, f32)>, tool_at: Option<u64>, lost: [f32; 2] },
    /// Scripts' orders as the policy's actions (`IMITATE`).
    Shown(Vec<Shown>),
}

/// The trainer keeps at most this many of the scripts' orders between updates (the newest).
const SHOWN_KEEP: usize = 2048;

struct Open {
    lesson: Lesson,
    obs: Vec<f32>,
    mask: Vec<bool>,
    act: UnitAction,
    logp: f32,
    val: f32,
}

#[derive(Default)]
struct Traj {
    obs: Vec<f32>,
    mask: Vec<bool>,
    act: Vec<UnitAction>,
    logp: Vec<f32>,
    val: Vec<f32>,
    rew: Vec<f32>,
    done: Vec<bool>,
    group: Vec<u16>,
}

impl Traj {
    fn push(&mut self, o: Open, rew: f32, done: bool) {
        self.group.push(o.lesson.index() as u16);
        self.obs.extend(o.obs);
        self.mask.extend(o.mask);
        self.act.push(o.act);
        self.logp.push(o.logp);
        self.val.push(o.val);
        self.rew.push(rew);
        self.done.push(done);
    }
}

struct Ask {
    env: usize,
    side: usize,
    lesson: Lesson,
    obs: Vec<f32>,
    mask: Vec<bool>,
}

/// Envs on their own threads, questions micro-batched onto the policy; one trajectory per
/// (env, side) ("slot" `env * SIDES + side`).
pub struct AsyncFightEnv {
    n_envs: usize,
    tx: Vec<mpsc::Sender<Option<UnitAction>>>,
    rx: mpsc::Receiver<Msg>,
    held: Vec<Ask>,
    open: Vec<Option<Open>>,
    workers: Vec<JoinHandle<()>>,
    /// Verb counts of the episodes finished since the last `take_verbs`.
    verbs: [u64; N_VERBS],
    /// Which lesson each new game plays, and how each lesson goes.
    pub curriculum: Arc<std::sync::Mutex<Curriculum>>,
    /// Each policy side of the last full games: `(against the bot, result, resources brought
    /// home and villagers at 10 minutes)`. Self-play wins and losses always balance.
    full_games: VecDeque<FullGame>,
    /// Scripts' orders as the policy's actions since the last `take_shown`.
    shown: VecDeque<Shown>,
}

impl AsyncFightEnv {
    /// Each game plays the bot as side 2 with probability `bot_frac`, else the policy plays both.
    pub fn new(n_envs: usize, seeds: Vec<u64>, bot_frac: f32, seed: u64, dat: Option<aoe_assets::DatFile>, stream: Option<Arc<StreamHub>>) -> Self {
        let mut on = [false; N_LESSONS];
        on[Lesson::Full.index()] = true;
        Self::with_curriculum(n_envs, seeds, bot_frac, seed, dat, stream, Curriculum::new(on, 1.0))
    }

    /// Games drawn from `curriculum` (the bot only ever plays full games).
    pub fn with_curriculum(
        n_envs: usize,
        seeds: Vec<u64>,
        bot_frac: f32,
        seed: u64,
        dat: Option<aoe_assets::DatFile>,
        stream: Option<Arc<StreamHub>>,
        curriculum: Curriculum,
    ) -> Self {
        let curriculum = Arc::new(std::sync::Mutex::new(curriculum));
        let mut uniq = seeds.clone();
        uniq.sort_unstable();
        uniq.dedup();
        let templates: Arc<HashMap<u64, World>> = Arc::new(uniq.into_par_iter().map(|s| (s, start(s, dat.as_ref()))).collect());
        let seeds = Arc::new(seeds);
        let (req_tx, rx) = mpsc::channel::<Msg>();
        let mut tx = Vec::new();
        let mut workers = Vec::new();
        for env in 0..n_envs {
            let (ctx, crx) = mpsc::channel::<Option<UnitAction>>();
            tx.push(ctx);
            let req = req_tx.clone();
            let templates = Arc::clone(&templates);
            let seeds = Arc::clone(&seeds);
            let cur = Arc::clone(&curriculum);
            let wseed = seed.wrapping_add((env as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let hub = (env < crate::stream::STREAM_ENVS).then(|| stream.clone()).flatten();
            workers.push(std::thread::spawn(move || {
                let mut rng = Rng::new(wseed);
                let mut game_id = 0u64;
                let mut new_game = |rng: &mut Rng| {
                    let s = seeds[rng.below(seeds.len())];
                    let lesson = cur.lock().unwrap().start_game(rng);
                    let opp = if lesson == Lesson::Full && rng.f32() < bot_frac { Opponent::Bot } else { Opponent::Policy };
                    let mut w = templates[&s].clone();
                    lesson.setup(&mut w, rng);
                    // Watched envs: the replay carries the lesson's edits (`aoe-client --watch`).
                    let setup = (hub.is_some() && lesson != Lesson::Full).then(|| w.setup_since(&templates[&s]));
                    let mut g = Game::with_lesson(w, s, opp, lesson);
                    if let Some(st) = setup {
                        g.set_setup(st);
                    }
                    if let Some(h) = &hub {
                        game_id += 1;
                        g.attach_stream(Arc::clone(h), env, game_id);
                    }
                    g
                };
                let mut g = new_game(&mut rng);
                loop {
                    for side in &mut g.sides {
                        if !side.shown.is_empty() && req.send(Msg::Shown(std::mem::take(&mut side.shown))).is_err() {
                            return;
                        }
                    }
                    if g.done {
                        for s in 0..g.sides.len() {
                            let rew = g.end_reward(s);
                            let msg = Msg::End { env, side: s, rew, ep: g.episode(s), verbs: g.sides[s].verb_hist, lesson: g.lesson, bot: g.bot.is_some(), eco10: g.sides[s].eco10, tool_at: g.sides[s].tool_at, lost: g.sides[s].lost };
                            if req.send(msg).is_err() {
                                return;
                            }
                        }
                        cur.lock().unwrap().finish_game(g.lesson);
                        g = new_game(&mut rng);
                        continue;
                    }
                    let rew = g.ask_reward();
                    let (mut obs, mut mask) = (vec![0.0; OBS], vec![false; MASK]);
                    g.obs(&mut obs, &mut mask);
                    if req.send(Msg::Ask { env, side: g.cur, obs, mask, rew, lesson: g.lesson }).is_err() {
                        return;
                    }
                    match crx.recv() {
                        Ok(Some(a)) => g.act(a),
                        _ => return,
                    }
                }
            }));
        }
        let mut me = Self {
            n_envs,
            tx,
            rx,
            held: Vec::new(),
            open: (0..n_envs * SIDES).map(|_| None).collect(),
            workers,
            verbs: [0; N_VERBS],
            curriculum,
            full_games: VecDeque::new(),
            shown: VecDeque::new(),
        };
        while me.held.len() < n_envs {
            if let Msg::Ask { env, side, obs, mask, lesson, .. } = me.rx.recv().expect("fight worker failed at startup") {
                me.held.push(Ask { env, side, lesson, obs, mask });
            }
        }
        me
    }

    /// The scripts' orders as the policy's actions gathered since the last call.
    pub fn take_shown(&mut self) -> Vec<Shown> {
        self.shown.drain(..).collect()
    }

    pub fn take_verbs(&mut self) -> [u64; N_VERBS] {
        std::mem::replace(&mut self.verbs, [0; N_VERBS])
    }

    /// Over the last full games (each policy side).
    pub fn full_report(&self) -> FullReport {
        let bot: Vec<_> = self.full_games.iter().filter(|g| g.bot).collect();
        let eco: Vec<(f32, f32)> = self.full_games.iter().filter_map(|g| g.eco10).collect();
        let n = eco.len().max(1) as f32;
        let tool: Vec<u64> = self.full_games.iter().filter_map(|g| g.tool_at).collect();
        FullReport {
            bot_games: bot.len(),
            bot_wins: bot.iter().filter(|g| g.result > 0.5).count(),
            gathered10: eco.iter().map(|e| e.0).sum::<f32>() / n,
            vils10: eco.iter().map(|e| e.1).sum::<f32>() / n,
            tool_share: tool.len() as f32 / self.full_games.len().max(1) as f32,
            tool_min: tool.iter().sum::<u64>() as f32 / tool.len().max(1) as f32 / 1800.0,
            killed: self.full_games.iter().map(|g| g.lost[1]).sum::<f32>() / self.full_games.len().max(1) as f32,
            lost: self.full_games.iter().map(|g| g.lost[0]).sum::<f32>() / self.full_games.len().max(1) as f32,
        }
    }

    fn handle(&mut self, msg: Msg, buf: &mut [Traj], n: &mut usize, eps: &mut Vec<Episode>) -> Option<Ask> {
        match msg {
            Msg::Ask { env, side, obs, mask, rew, lesson } => {
                if let Some(o) = self.open[env * SIDES + side].take() {
                    buf[env * SIDES + side].push(o, rew.unwrap_or(0.0), false);
                    *n += 1;
                }
                Some(Ask { env, side, lesson, obs, mask })
            }
            Msg::End { env, side, rew, ep, verbs, lesson, bot, eco10, tool_at, lost } => {
                if let Some(o) = self.open[env * SIDES + side].take() {
                    buf[env * SIDES + side].push(o, rew, true);
                    *n += 1;
                }
                for (a, b) in self.verbs.iter_mut().zip(verbs) {
                    *a += b as u64;
                }
                self.curriculum.lock().unwrap().record(lesson, ep.ret);
                if lesson == Lesson::Full {
                    self.full_games.push_back(FullGame { bot, result: ep.ret, eco10, tool_at, lost });
                    if self.full_games.len() > 100 {
                        self.full_games.pop_front();
                    }
                    eps.push(ep);
                }
                None
            }
            Msg::Shown(v) => {
                self.shown.extend(v);
                while self.shown.len() > SHOWN_KEEP {
                    self.shown.pop_front();
                }
                None
            }
        }
    }

    /// At least `target` finished steps; every env is left waiting on a held question.
    pub fn collect(&mut self, ppo: &mut EntityPpo, target: usize, min_batch: usize, wait_us: u64, eps: &mut Vec<Episode>) -> (EntityRollout, CollectStats) {
        let min_batch = min_batch.clamp(1, self.n_envs);
        let wait = Duration::from_micros(wait_us);
        let mut st = CollectStats::default();
        let slots = self.n_envs * SIDES;
        let mut buf: Vec<Traj> = (0..slots).map(|_| Traj::default()).collect();
        let mut n = 0usize;
        let mut in_flight = 0usize;
        let mut ready = std::mem::take(&mut self.held);
        while n < target {
            if !ready.is_empty() {
                let obs: Vec<f32> = ready.iter().flat_map(|q| q.obs.iter().copied()).collect();
                let mask: Vec<bool> = ready.iter().flat_map(|q| q.mask.iter().copied()).collect();
                let t = Instant::now();
                let (acts, logp, val, _) = ppo.act_probs(&obs, &mask, false);
                st.infer_s += t.elapsed().as_secs_f64();
                st.infer_calls += 1;
                st.infer_items += ready.len();
                for (k, q) in ready.drain(..).enumerate() {
                    self.tx[q.env].send(Some(acts[k])).expect("fight worker exited");
                    self.open[q.env * SIDES + q.side] = Some(Open { lesson: q.lesson, obs: q.obs, mask: q.mask, act: acts[k], logp: logp[k], val: val[k] });
                    in_flight += 1;
                }
            }
            let t = Instant::now();
            let mut first = true;
            loop {
                let msg = if first {
                    first = false;
                    self.rx.recv().expect("fight worker exited")
                } else if n < target && ready.len() < min_batch && in_flight > 0 && t.elapsed() < wait {
                    match self.rx.recv_timeout(wait.saturating_sub(t.elapsed())) {
                        Ok(m) => m,
                        Err(mpsc::RecvTimeoutError::Timeout) => break,
                        Err(e) => panic!("fight worker: {e}"),
                    }
                } else {
                    match self.rx.try_recv() {
                        Ok(m) => m,
                        Err(_) => break,
                    }
                };
                if let Some(q) = self.handle(msg, &mut buf, &mut n, eps) {
                    in_flight -= 1;
                    if n < target { ready.push(q) } else { self.held.push(q) }
                }
            }
            st.sim_wait_s += t.elapsed().as_secs_f64();
        }
        self.held.append(&mut ready);
        while in_flight > 0 {
            let msg = self.rx.recv().expect("fight worker exited during drain");
            if let Some(q) = self.handle(msg, &mut buf, &mut n, eps) {
                in_flight -= 1;
                self.held.push(q);
            }
        }
        let mut last_val = vec![0.0f32; slots];
        for (s, o) in self.open.iter().enumerate() {
            if let Some(o) = o {
                last_val[s] = o.val;
            }
        }
        if !self.held.is_empty() {
            let obs: Vec<f32> = self.held.iter().flat_map(|q| q.obs.iter().copied()).collect();
            let mask: Vec<bool> = self.held.iter().flat_map(|q| q.mask.iter().copied()).collect();
            let v = ppo.values(&obs, &mask);
            for (q, v) in self.held.iter().zip(v) {
                last_val[q.env * SIDES + q.side] = v;
            }
        }
        let mut r = EntityRollout {
            n_envs: slots,
            env_lens: buf.iter().map(|b| b.rew.len()).collect(),
            obs: Vec::new(),
            mask: Vec::new(),
            act: Vec::new(),
            logp: Vec::new(),
            val: Vec::new(),
            rew: Vec::new(),
            done: Vec::new(),
            last_val,
            group: Vec::new(),
        };
        for b in buf {
            r.obs.extend(b.obs);
            r.mask.extend(b.mask);
            r.act.extend(b.act);
            r.logp.extend(b.logp);
            r.val.extend(b.val);
            r.rew.extend(b.rew);
            r.done.extend(b.done);
            r.group.extend(b.group);
        }
        (r, st)
    }
}

impl Drop for AsyncFightEnv {
    fn drop(&mut self) {
        for t in self.tx.drain(..) {
            let _ = t.send(None);
        }
        for h in self.workers.drain(..) {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_policy_plays_a_game_with_valid_masks() {
        let mut g = Game::new(start(3, None), 3, Opponent::Policy);
        let mut rng = Rng::new(1);
        let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
        let mut asks = [0u32; SIDES];
        let mut sum = [0.0f32; SIDES];
        while !g.done && g.w.tick < 30 * 60 * 4 {
            if let Some(r) = g.ask_reward() {
                sum[g.cur] += r;
            }
            g.obs(&mut o, &mut m);
            assert!(o.iter().all(|x| x.is_finite()));
            assert!(o[S + P + F_VALID] == 1.0, "slot 0 is the asked unit");
            let verbs: Vec<usize> = (0..N_VERBS).filter(|&v| m[v]).collect();
            assert!(verbs.len() > 1);
            let verb = verbs[rng.below(verbs.len())];
            let pick = |off: usize, n: usize, rng: &mut Rng| {
                let ok: Vec<usize> = (0..n).filter(|&i| m[off + i]).collect();
                ok[rng.below(ok.len())]
            };
            let h = heads();
            let slot = if h.pointer[verb] { pick(N_VERBS, K, &mut rng) } else { 0 };
            let cell = h.cell[verb].map_or(0, |s| pick(N_VERBS + K + s * CELLS, CELLS, &mut rng));
            asks[g.cur] += 1;
            g.act(UnitAction { verb, slot, cell });
        }
        eprintln!("4 min: questions {asks:?}, shaping {sum:?}");
        assert!(asks.iter().all(|&a| a > 20), "{asks:?}");
    }

    fn test_dat() -> Option<aoe_assets::DatFile> {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
        path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap())
    }

    /// With the DAT: a side that is rich builds a Granary and a Storage Pit, advances to the
    /// Tool Age and researches there; paying for research leaves networth unchanged.
    #[test]
    fn a_rich_side_ages_up_and_researches() {
        let Some(dat) = test_dat() else { return };
        let mut w = start(5, Some(&dat));
        // Only the asked side is rich: a rich bot razes it before the Tool Age on a Large map.
        let r = &mut w.player_mut(side_player(0)).resources;
        (r.food, r.wood, r.gold, r.stone) = (3000.0, 3000.0, 3000.0, 3000.0);
        let mut g = Game::new(w, 5, Opponent::Bot);
        let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
        let ages = research_verb(101);
        let tool_techs = [research_verb(46), research_verb(63), research_verb(40)];
        let mut researched = 0;
        while g.w.tick < 30 * 60 * 12 && !g.done {
            g.obs(&mut o, &mut m);
            let have = |k: UnitKind| g.sides[0].belief.own_buildings().any(|e| e.kind == k);
            // The legal cell nearest the town center (a Large map: the first one may be far).
            let tc = g.sides[0].belief.own_buildings().find(|e| e.kind == UnitKind::TownCenter).map_or(Vec2::ZERO, |e| e.pos);
            let (mw, mh) = (g.w.map.width, g.w.map.height);
            let first_cell = |v: usize, m: &[bool]| {
                let off = N_VERBS + K + (1 + v - BUILD_BASE) * CELLS;
                (0..CELLS).filter(|&c| m[off + c]).min_by(|&a, &b| {
                    cell_center(mw, mh, a).distance(tc).total_cmp(&cell_center(mw, mh, b).distance(tc))
                }).unwrap_or(0)
            };
            let a = if m[ages] {
                UnitAction { verb: ages, ..Default::default() }
            } else if let Some(&v) = tool_techs.iter().find(|&&v| m[v]) {
                researched += 1;
                let before = networth(&g.w, side_player(0));
                let act = UnitAction { verb: v, ..Default::default() };
                g.act(act);
                let after = networth(&g.w, side_player(0));
                // The step that started the research also moved other units: allow carried food.
                assert!((after - before).abs() < 40.0, "research changed networth {before} -> {after}");
                continue;
            } else if let Some(k) = [UnitKind::Granary, UnitKind::StoragePit].into_iter().find(|&k| !have(k) && m[build_verb(k)]) {
                UnitAction { verb: build_verb(k), slot: 0, cell: first_cell(build_verb(k), &m) }
            } else if m[Verb::Keep as usize] {
                UnitAction { verb: Verb::Keep as usize, ..Default::default() }
            } else {
                UnitAction { verb: Verb::Hold as usize, ..Default::default() }
            };
            g.act(a);
        }
        let st = |t: usize| g.w.tech_state(side_player(0), t);
        eprintln!("tick {} age {:?} techs 101:{} 46:{} 63:{} 40:{}", g.w.tick, g.w.player(side_player(0)).age, st(101), st(46), st(63), st(40));
        let sc = &g.w.player(side_player(0)).score;
        let groups: Vec<i32> = (0..5).map(|k| sc.group(k)).collect();
        eprintln!("score {} by group {groups:?}", sc.total);
        // 2 points per tech done (the bot researches too, so "most techs" is not a given).
        let done = g.w.tech[side_player(0).0 as usize].attribute(21) as i32; // the DAT's tech count
        assert!(done >= 3, "techs counted {done}");
        assert_eq!(sc.id(17), 2 * done, "technology score");
        assert_eq!(st(101), aoe_core::tech::tech_state::DONE, "no Tool Age");
        assert!(researched >= 2, "researched {researched} Tool Age techs");
    }

    #[test]
    fn a_side_with_only_buildings_and_no_food_is_hopeless() {
        let mut w = start(4, None);
        let p = side_player(0);
        assert!(!hopeless(&w, p));
        for e in w.entities.iter_mut().filter(|e| e.owner == p && !e.kind.is_building()) {
            e.state = aoe_core::world::EntityState::Dying;
        }
        assert!(!hopeless(&w, p), "food for a villager is still there");
        w.players[p.0 as usize].resources.food = 20.0;
        assert!(hopeless(&w, p));
    }

    #[test]
    fn a_fast_win_pays_more() {
        let min = |m: u64| m * 60 * 30;
        assert!((win_reward(0) - 1.5).abs() < 1e-6);
        assert!((win_reward(min(30)) - 1.25).abs() < 1e-6);
        assert!((win_reward(min(60)) - 1.0).abs() < 1e-6);
        assert!((win_reward(min(90)) - 1.0).abs() < 1e-6);
    }

    /// In the Granary lesson, the cell holding the berry patch is open to a Granary, and
    /// picking it puts the Granary right next to the bushes.
    #[test]
    fn the_berry_cell_puts_a_granary_next_to_the_bushes() {
        let dat = test_dat();
        let mut w = start(2, dat.as_ref());
        crate::envs::lessons::Lesson::Granary.setup(&mut w, &mut Rng::new(2));
        let mut g = Game::with_lesson(w, 2, Opponent::Policy, crate::envs::lessons::Lesson::Granary);
        let p = side_player(g.cur);
        let tc = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).unwrap().pos;
        let bushes: Vec<Vec2> = g.w.entities.iter().filter(|e| e.kind == UnitKind::BerryBush && e.pos.distance(tc) < 20.0).map(|e| e.pos).collect();
        let c = bushes.iter().fold(Vec2::ZERO, |a, b| a + *b) / bushes.len() as f32;
        let cell = world_to_cell(g.w.map.width, g.w.map.height, c);
        let verb = build_verb(UnitKind::Granary);
        let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
        g.obs(&mut o, &mut m);
        assert!(m[verb], "a Granary can be built");
        let off = N_VERBS + K + (1 + verb - BUILD_BASE) * CELLS;
        let open: Vec<usize> = (0..CELLS).filter(|&i| m[off + i]).collect();
        let d = |i: usize| cell_center(g.w.map.width, g.w.map.height, i).distance(c);
        println!("berry cell {cell} open {}, open cells near the patch: {:?}", m[off + cell], open.iter().filter(|&&i| d(i) < 10.0).map(|&i| (i, d(i))).collect::<Vec<_>>());
        assert!(m[off + cell], "the berry cell is open");
        g.act(UnitAction { verb, slot: 0, cell });
        // The other questions answered `Hold` until the foundation shows.
        let pos = (0..200).find_map(|_| {
            let found = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::Granary).map(|e| e.pos);
            if found.is_none() && !g.done {
                g.obs(&mut o, &mut m);
                g.act(UnitAction { verb: Verb::Hold as usize, slot: 0, cell: 0 });
            }
            found
        });
        let pos = pos.expect("a Granary placed");
        let near = bushes.iter().map(|b| b.distance(pos)).fold(f32::MAX, f32::min);
        assert!(near <= 3.0, "Granary at {pos}, {near:.1} tiles from the nearest bush");
    }

    /// In the easy age lesson, once the two buildings stand the TC is asked and may research
    /// the Tool Age.
    #[test]
    fn the_tc_is_offered_the_tool_age_once_two_buildings_stand() {
        let dat = test_dat();
        let Some(dat) = dat.as_ref() else { return };
        let mut w = start(3, Some(dat));
        crate::envs::lessons::Lesson::AgeEasy.setup(&mut w, &mut Rng::new(3));
        for s in 0..SIDES {
            let p = side_player(s);
            let tc = w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).unwrap().pos;
            for (k, d) in [(UnitKind::Granary, 6.0), (UnitKind::StoragePit, -6.0)] {
                let tile = ((tc.x + d) as i32, (tc.y + 5.0) as i32);
                w.spawn_entity(p, k, Vec2::new(tile.0 as f32 + 1.5, tile.1 as f32 + 1.5), 0, 1.0, tile);
            }
        }
        let mut g = Game::with_lesson(w, 3, Opponent::Policy, crate::envs::lessons::Lesson::AgeEasy);
        // Tech 101: the Tool Age.
        let tool = Some(research_verb(101));
        let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
        let mut offered = false;
        for _ in 0..300 {
            if g.done {
                break;
            }
            g.obs(&mut o, &mut m);
            if let Some(v) = tool && m[v] {
                offered = true;
                g.act(UnitAction { verb: v, slot: 0, cell: 0 });
                break;
            }
            g.act(UnitAction { verb: Verb::Hold as usize, slot: 0, cell: 0 });
        }
        assert!(offered, "the Tool Age is offered to the TC");
        // While it is researched, its scalar shows the part done.
        let slot = 24 + 4 + TECHS.iter().position(|&t| t == 101).unwrap();
        let mut seen = 0.0f32;
        for _ in 0..300 {
            if g.done {
                break;
            }
            g.obs(&mut o, &mut m);
            if o[slot] > 0.0 && o[slot] < 1.0 {
                seen = o[slot];
                break;
            }
            g.act(UnitAction { verb: Verb::Hold as usize, slot: 0, cell: 0 });
        }
        assert!(seen > 0.0 && seen < 1.0, "the Tool Age under way shows its progress");
    }

    /// A villager told to step the same way each time it is asked walks on, a tile a step.
    #[test]
    fn a_villager_walks_a_tile_at_a_time() {
        let mut w = start(4, None);
        crate::envs::lessons::Lesson::Scout.setup(&mut w, &mut Rng::new(4));
        let p1 = side_player(0);
        let vil = w.entities.iter().find(|e| e.owner == p1 && e.kind == UnitKind::Villager).unwrap().id;
        let at = w.entity(vil).unwrap().pos;
        let mut g = Game::with_lesson(w, 4, Opponent::Policy, crate::envs::lessons::Lesson::Scout);
        let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
        let mut asked = 0;
        while !g.done && g.w.tick < 30 * 20 {
            g.obs(&mut o, &mut m);
            let me = g.sides[g.cur].q.as_ref().map(|q| q.0);
            let a = if me == Some(vil) {
                asked += 1;
                let i = (0..STEPS.len()).map(|k| (k + 3) % STEPS.len()).find(|&k| m[STEP_BASE + k]).unwrap();
                UnitAction { verb: STEP_BASE + i, slot: 0, cell: 0 }
            } else {
                UnitAction { verb: Verb::Hold as usize, slot: 0, cell: 0 }
            };
            g.act(a);
        }
        let now = g.w.entity(vil).unwrap().pos;
        assert!(now.distance(at) > 8.0, "villager at {now} (from {at}) after {asked} steps");
    }

    /// A person's berries game (a long walk, then a right-click on a bush) is read back as
    /// steps toward where the villager was sent and a click on the bush's slot, every one
    /// allowed by its question's mask.
    #[test]
    fn a_demonstration_reads_as_steps_and_clicks() {
        let base = start(5, None);
        let mut w = base.clone();
        let lesson = crate::envs::lessons::Lesson::Berries;
        lesson.setup(&mut w, &mut Rng::new(5));
        let p1 = side_player(0);
        let tc = w.entities.iter().find(|e| e.owner == p1 && e.kind == UnitKind::TownCenter).unwrap().pos;
        let vils: Vec<EntityId> = w.entities.iter().filter(|e| e.owner == p1 && e.kind == UnitKind::Villager).map(|e| e.id).collect();
        let bush = w.entities.iter().filter(|e| e.kind == UnitKind::BerryBush).min_by(|a, b| a.pos.distance(tc).total_cmp(&b.pos.distance(tc))).unwrap();
        let (bush, bush_at) = (bush.id, bush.pos);
        let mut r = aoe_core::Replay::new(0, w.config.clone());
        r.setup = Some(w.setup_since(&base));
        r.lesson = lesson.tag().to_string();
        while w.tick < 60 * 30 {
            let cmds: Vec<(PlayerId, Command)> = match w.tick {
                // The first villager walks out the other way, the others to the bushes (not
                // seen from the TC), then they pick the one they see.
                5 => vec![
                    (p1, Command::Move { units: vec![vils[0]], target: tc + (tc - bush_at).normalize() * 10.0 }),
                    (p1, Command::Move { units: vils[1..].to_vec(), target: bush_at + (tc - bush_at).normalize() * 2.0 }),
                ],
                700 => vec![(p1, Command::Gather { units: vils[1..].to_vec(), target: bush })],
                _ => Vec::new(),
            };
            r.record(&w, &cmds);
            w.step(&cmds);
            r.after_step(&w);
        }
        let d = demo_samples(&r, None).unwrap();
        assert_eq!(d.diverged, None);
        eprintln!("{:?}", d.kinds);
        assert!(d.act.iter().any(|a| a.verb == Verb::Click as usize), "a click");
        assert!(d.act.iter().any(|a| a.verb >= STEP_BASE), "a step");
        for (i, a) in d.act.iter().enumerate() {
            let m = &d.mask[i * MASK..(i + 1) * MASK];
            assert!(m[a.verb], "{} not allowed", verb_name(a.verb));
            if a.verb == Verb::Click as usize {
                assert!(m[N_VERBS + a.slot]);
            }
        }
        assert_eq!(d.ret.len(), d.act.len());
    }

    #[test]
    fn a_taken_artifact_is_asked_and_walks() {
        let mut w = start(4, None);
        let p1 = side_player(0);
        let at = w.entities.iter().find(|e| e.owner == p1 && e.kind == UnitKind::TownCenter).unwrap().pos + Vec2::new(3.0, 3.0);
        let art = w.spawn_entity(p1, UnitKind::Artifact, at, 0, 1.0, (0, 0));
        let mut g = Game::new(w, 4, Opponent::Bot);
        let goal = (at + Vec2::new(15.0, 0.0)).min(Vec2::splat(g.w.map.width as f32 - 2.0));
        let cell = world_to_cell(g.w.map.width, g.w.map.height, goal);
        let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
        let mut asked = 0;
        while g.w.tick < 30 * 60 {
            g.obs(&mut o, &mut m);
            let me = g.sides[g.cur].q.as_ref().map(|q| q.0);
            let a = if me == Some(art) {
                asked += 1;
                assert!(m[Verb::Move as usize] && !m[Verb::Click as usize] && !m[STEP_BASE..N_VERBS].iter().any(|&x| x));
                UnitAction { verb: Verb::Move as usize, slot: 0, cell }
            } else {
                UnitAction { verb: Verb::Hold as usize, slot: 0, cell: 0 }
            };
            g.act(a);
        }
        let now = g.w.entity(art).unwrap().pos;
        assert!(asked >= 1, "artifact asked {asked} times");
        assert!(now.distance(at) > 3.0, "artifact still at {now} (from {at})");
    }

    #[test]
    fn a_fight_replays_without_diverging() {
        let mut g = Game::new(start(4, None), 4, Opponent::Bot);
        let mut rng = Rng::new(3);
        let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
        while !g.done && g.w.tick < 30 * 60 * 3 {
            g.obs(&mut o, &mut m);
            let verbs: Vec<usize> = (0..N_VERBS).filter(|&v| m[v]).collect();
            let verb = verbs[rng.below(verbs.len())];
            let h = heads();
            let pick = |off: usize, n: usize, rng: &mut Rng| {
                let ok: Vec<usize> = (0..n).filter(|&i| m[off + i]).collect();
                ok[rng.below(ok.len())]
            };
            let slot = if h.pointer[verb] { pick(N_VERBS, K, &mut rng) } else { 0 };
            let cell = h.cell[verb].map_or(0, |s| pick(N_VERBS + K + s * CELLS, CELLS, &mut rng));
            g.act(UnitAction { verb, slot, cell });
        }
        let rep = g.rec.clone().unwrap();
        assert!(rep.digests.len() >= 10 && !rep.cmds.is_empty());
        let mut w = World::new(rep.config.clone(), None);
        let mut p = aoe_core::replay::Player::new(&rep);
        while !p.finished(&w) {
            p.step(&mut w).unwrap_or_else(|t| panic!("replay diverged at tick {t}"));
        }
        assert_eq!(w.state_digest(), g.w.state_digest());
    }

    /// A lesson's replay (its setup, then the commands) plays the same game again.
    #[test]
    fn a_lesson_replays_without_diverging() {
        let dat = test_dat();
        for &lesson in crate::envs::lessons::LESSONS.iter().filter(|&&l| l != Lesson::Full) {
            let base = start(5, dat.as_ref());
            let mut w = base.clone();
            lesson.setup(&mut w, &mut Rng::new(7));
            let setup = w.setup_since(&base);
            let mut g = Game::with_lesson(w, 5, Opponent::Policy, lesson);
            g.set_setup(setup);
            let mut rng = Rng::new(3);
            let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
            while !g.done && g.w.tick < 30 * 60 {
                g.obs(&mut o, &mut m);
                let verbs: Vec<usize> = (0..N_VERBS).filter(|&v| m[v]).collect();
                let verb = verbs[rng.below(verbs.len())];
                let h = heads();
                let pick = |off: usize, n: usize, rng: &mut Rng| {
                    let ok: Vec<usize> = (0..n).filter(|&i| m[off + i]).collect();
                    ok[rng.below(ok.len())]
                };
                let slot = if h.pointer[verb] { pick(N_VERBS, K, &mut rng) } else { 0 };
                let cell = h.cell[verb].map_or(0, |s| pick(N_VERBS + K + s * CELLS, CELLS, &mut rng));
                g.act(UnitAction { verb, slot, cell });
            }
            let rep = g.replay().unwrap().clone();
            let mut w = World::new(rep.config.clone(), dat.as_ref());
            w.apply_setup(rep.setup.as_ref().unwrap());
            let mut p = aoe_core::replay::Player::new(&rep);
            while !p.finished(&w) {
                p.step(&mut w).unwrap_or_else(|t| panic!("{lesson:?}: replay diverged at tick {t}"));
            }
            assert_eq!(w.state_digest(), g.w.state_digest(), "{lesson:?}");
        }
    }

    #[test]
    fn async_fight_env_collects_both_sides() {
        use crate::ppo::PpoConfig;
        use burn::tensor::Device;
        let cfg = PpoConfig { hidden: 16, epochs: 1, minibatch: 32, seed: 2, ..Default::default() };
        let mut ppo = EntityPpo::new(cfg, DIMS, heads(), Device::flex());
        let mut env = AsyncFightEnv::new(2, vec![1, 2], 0.0, 5, None, None);
        let mut eps = Vec::new();
        // Per slot over all rollouts: which side answers first in one rollout is timing.
        let mut lens = [0usize; 2 * SIDES];
        for _ in 0..3 {
            let (r, _) = env.collect(&mut ppo, 60, 2, 1000, &mut eps);
            assert_eq!(r.env_lens.len(), 2 * SIDES);
            assert_eq!(r.env_lens.iter().sum::<usize>(), r.rew.len());
            r.env_lens.iter().enumerate().for_each(|(i, &l)| lens[i] += l);
            assert_eq!(r.obs.len(), r.rew.len() * OBS);
            let st = ppo.update(&r);
            assert!(st.policy_loss.is_finite() && st.value_loss.is_finite());
        }
        assert!(lens.iter().all(|&l| l > 0), "{lens:?}");
    }

    #[test]
    fn slots_keeps_gazelles_in_dense_forest_and_encodes_home_offset() {
        let mut w = start(3, None);
        Lesson::Hunt.setup(&mut w, &mut Rng::new(7));
        let p = PlayerId(1);
        let tc = crate::envs::lessons::home(&w, p).unwrap();
        let vil = w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::Villager).unwrap();
        let (vid, vpos) = (vil.id, vil.pos);
        let gz_ids: Vec<(EntityId, Vec2)> = w.entities.iter().filter(|e| e.kind == UnitKind::Gazelle && e.pos.distance(tc) < 40.0).map(|e| (e.id, e.pos)).collect();
        assert!(!gz_ids.is_empty());
        // Spawn 80 trees right around the villager, closer than any gazelle.
        for i in 0..80 {
            let pos = vpos + Vec2::new((i % 9) as f32 * 0.4 - 1.6, (i / 9) as f32 * 0.4 - 1.6);
            w.spawn_entity(PlayerId::GAIA, UnitKind::Tree, pos, 0, 1.0, (pos.x as i32, pos.y as i32));
        }
        w.add_static_sight(aoe_core::fog::SightArea::Rect {
            player: p.0,
            x1: (vpos.x as i32 - 8).max(0),
            y1: (vpos.y as i32 - 8).max(0),
            x2: (vpos.x as i32 + 8).min(w.map.width as i32 - 1),
            y2: (vpos.y as i32 + 8).min(w.map.height as i32 - 1),
        });
        w.step(&[]);
        let mut side = as_player(p, || {
            let mut s = Side::new(&w, 0);
            s.lesson = Lesson::Hunt;
            s.belief.update(&w);
            s
        });
        let slots = side.slots(vid, vpos);
        let tree_slots = slots.iter().filter(|s| s.kind == UnitKind::Tree).count();
        assert!(tree_slots <= 8, "trees capped at 8, got {tree_slots}");
        for &(gid, _) in &gz_ids {
            assert!(slots.iter().any(|s| s.id == gid), "gazelle {gid:?} crowded out of slots");
        }
        side.push(vid, Why::Idle);
        assert!(as_player(p, || side.next_question(&w)));
        let mut o = vec![0.0; OBS];
        side.obs(&w, &mut o);
        assert_eq!(o[S + P_BASE + Lesson::Hunt.index()], 1.0);
        let slots_q = &side.q.as_ref().unwrap().2;
        let (gj, (_, gpos)) = (slots_q.iter().position(|s| s.id == gz_ids[0].0).unwrap(), gz_ids[0]);
        let row = &o[S + P + gj * F..S + P + (gj + 1) * F];
        let expected = gpos - tc;
        assert!((row[F_BASE] - expected.x / 16.0).abs() < 1e-4);
        assert!((row[F_BASE + 1] - expected.y / 16.0).abs() < 1e-4);
        assert!((row[F_BASE + 2] - expected.length() / 32.0).abs() < 1e-4);
    }

    /// The full game's economy reward is kept: the rewards add up to the result plus the
    /// gathering lead gained, zero-sum between the sides.
    #[test]
    fn full_game_rewards_sum_to_result_plus_gathering_lead() {
        let mut g = Game::new(start(4, None), 4, Opponent::Policy);
        let mut total_r = [0.0f32; 2];
        let mut phi0 = [None; 2];
        for step in 0..40 {
            if g.done {
                break;
            }
            let s = g.cur;
            if let Some(r) = g.ask_reward() {
                total_r[s] += r;
            } else if phi0[s].is_none() {
                phi0[s] = g.sides[s].last;
            }
            if step == 10 {
                g.w.player_mut(side_player(0)).stats.gathered.food += 300.0;
                g.count_gathering();
            }
            if step == 20 {
                g.w.player_mut(side_player(0)).age = aoe_core::Age::Tool;
            }
            g.act(UnitAction { verb: Verb::Hold as usize, slot: 0, cell: 0 });
        }
        assert!(!g.done);
        g.w.winner = Some(side_player(0));
        for side in &mut g.sides {
            side.result = Some(if side.player == side_player(0) { win_reward(g.w.tick) } else { -1.0 });
        }
        g.done = true;
        g.count_gathering();
        let phi_t: Vec<f32> = g.sides.iter().map(|sd| sd.phi(&g.w)).collect();
        // Less the exploration (own only, not zero-sum): 300 food (0.15) and the Tool Age
        // (1.0), less the enemy's nothing.
        let lead: Vec<f32> = g.sides.iter().zip(&phi_t).map(|(sd, p)| p - explore_reward(sd.explored.map_or(0.0, |(a, b)| b - a))).collect();
        assert!((lead[0] - 1.15).abs() < 1e-3 && (lead[0] + lead[1]).abs() < 1e-4, "zero-sum lead {lead:?}");
        for s in 0..g.sides.len() {
            total_r[s] += g.end_reward(s);
            let expected = g.sides[s].result.unwrap() + phi_t[s] - phi0[s].unwrap();
            assert!((total_r[s] - expected).abs() < 1e-4, "side {s}: {} vs {expected}", total_r[s]);
        }
    }

    /// Gathering weighed by age: Stone Age wood counts in full up to its cap, gold not at
    /// all; once the Tool Age research starts, Tool Age weights.
    #[test]
    fn gathering_is_weighed_by_age() {
        let mut g = Game::new(start(4, None), 4, Opponent::Policy);
        let p = side_player(0);
        let ew = *ECO_WEIGHTS.read().unwrap();
        {
            let st = &mut g.w.player_mut(p).stats.gathered;
            st.food += 100.0;
            st.wood += ew.wood_cap[0] + 100.0;
            st.gold += 100.0;
        }
        g.count_gathering();
        let stone = 100.0 * ew.w[0][0] + ew.w[0][1] * ew.wood_cap[0] + ew.over * 100.0;
        assert!((g.sides[0].eco[0] - stone).abs() < 1e-3, "{:?}", g.sides[0].eco);
        assert_eq!(g.sides[1].eco, [0.0, g.sides[0].eco[0]]);
        g.w.player_mut(p).researching_age = Some(aoe_core::Age::Tool);
        g.w.player_mut(p).stats.gathered.wood += 100.0;
        g.w.player_mut(p).stats.gathered.gold += 100.0;
        g.count_gathering();
        let tool = 100.0 * ew.w[1][1] + 100.0 * ew.w[1][2];
        assert!((g.sides[0].eco[0] - stone - tool).abs() < 1e-3, "{:?}", g.sides[0].eco);
    }

    /// A Storage Pit placed is counted at its cost, once; what stood at the start not.
    #[test]
    fn buildings_placed_cost_their_value() {
        let mut g = Game::new(start(3, None), 3, Opponent::Policy);
        g.count_losses();
        assert_eq!(g.sides[0].built, [0.0, 0.0]);
        let p = side_player(0);
        let tc = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).unwrap().pos;
        g.w.spawn_entity(p, UnitKind::StoragePit, tc + Vec2::new(6.0, 0.0), 0, 1.0, (0, 0));
        g.count_losses();
        let cost = g.w.unit_cost(p, UnitKind::StoragePit);
        assert_eq!(g.sides[0].built[0], cost.wood + cost.food + cost.gold + cost.stone);
        assert_eq!(g.sides[1].built, [0.0, g.sides[0].built[0]]);
        g.count_losses();
        assert_eq!(g.sides[0].built[0], cost.wood + cost.food + cost.gold + cost.stone, "counted once");
    }

    #[test]
    fn verbs_are_found_by_name() {
        let b = |k: UnitKind| BUILD_BASE + BUILD_KINDS.iter().position(|&x| x == k).unwrap();
        assert_eq!(verb_by_name("build House"), Some(b(UnitKind::House)));
        assert_eq!(verb_by_name("house"), Some(b(UnitKind::House)));
        assert_eq!(verb_by_name("BS"), Some(b(UnitKind::StoragePit)));
        assert_eq!(verb_by_name("bg"), Some(b(UnitKind::Granary)));
        assert_eq!(verb_by_name("BG script"), Some(BG_SCRIPT));
        assert_eq!(verb_by_name("build granary"), Some(b(UnitKind::Granary)));
        assert_eq!(verb_by_name("BF"), Some(b(UnitKind::Farm)));
        assert_eq!(verb_by_name("Tool Age"), Some(RESEARCH_BASE + TECHS.iter().position(|&t| t == 101).unwrap()));
        assert_eq!(verb_by_name("train villager"), Some(TRAIN_BASE));
        assert_eq!(verb_by_name("fly"), None);
    }

    /// A villager of P2 killed: P1 gains its value times `KILL_SHAPE`, P2 loses as much.
    #[test]
    fn killing_pays_the_value_destroyed_zero_sum() {
        let mut g = Game::new(start(4, None), 4, Opponent::Policy);
        g.count_losses();
        let phi0: Vec<f32> = g.sides.iter().map(|sd| sd.phi(&g.w)).collect();
        let (p2, k) = (side_player(1), f32::from_bits(KILL_SHAPE.load(std::sync::atomic::Ordering::Relaxed)));
        let v = g.w.entities.iter().position(|e| e.owner == p2 && e.kind == UnitKind::Villager).unwrap();
        let value = loss_value(&g.w, p2, UnitKind::Villager);
        assert!(value > 0.0);
        g.w.entities[v].hp = 0.0;
        g.w.entities[v].state = EntityState::Dying;
        g.count_losses();
        assert_eq!(g.sides[0].lost, [0.0, value]);
        assert_eq!(g.sides[1].lost, [value, 0.0]);
        let d: Vec<f32> = g.sides.iter().zip(&phi0).map(|(sd, p)| sd.phi(&g.w) - p).collect();
        assert!((d[0] - k * value / 100.0).abs() < 1e-5 && (d[0] + d[1]).abs() < 1e-5, "{d:?}");
        // Counted once.
        g.count_losses();
        assert_eq!(g.sides[0].lost, [0.0, value]);
    }

    #[test]
    fn military_click_mask_excludes_resources_and_allows_live_wildlife() {
        let mut cfg = aoe_core::GameConfig::default();
        cfg.map_size = MapSize::Tiny;
        let mut w = World::new(cfg, None);
        let p = side_player(0);
        w.retain_entities(|e| !e.owner.is_gaia());
        let tc = w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).unwrap().pos;
        let vil = w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::Villager).unwrap().id;
        let club_pos = tc + Vec2::new(2.0, 0.0);
        let club = w.spawn_entity(p, UnitKind::Clubman, club_pos, 0, 1.0, (club_pos.x as i32, club_pos.y as i32));
        for (i, k) in [
            UnitKind::Tree,
            UnitKind::BerryBush,
            UnitKind::GoldMine,
            UnitKind::StoneMine,
            UnitKind::Gazelle,
            UnitKind::Lion,
        ]
        .into_iter()
        .enumerate()
        {
            let gp = tc + Vec2::new(2.0 + (i as f32) * 0.6, 2.0);
            w.spawn_entity(PlayerId::GAIA, k, gp, 0, 1.0, (gp.x as i32, gp.y as i32));
        }
        w.add_static_sight(aoe_core::fog::SightArea::Rect {
            player: p.0,
            x1: (tc.x as i32 - 8).max(0),
            y1: (tc.y as i32 - 8).max(0),
            x2: (tc.x as i32 + 8).min(w.map.width as i32 - 1),
            y2: (tc.y as i32 + 8).min(w.map.height as i32 - 1),
        });
        w.step(&[]);

        let mut side = as_player(p, || {
            let mut s = Side::new(&w, 0);
            s.belief.update(&w);
            s
        });
        assert!(side.belief.trees().iter().all(|t| !t.is_live_wildlife()));
        assert!(side.belief.resources().iter().all(|r| !r.is_live_wildlife()));
        assert!(side.belief.wildlife().iter().any(|a| a.kind == UnitKind::Gazelle && a.is_live_wildlife()));
        assert!(side.belief.wildlife().iter().any(|a| a.kind == UnitKind::Lion && a.is_live_wildlife()));

        let c_slots = side.slots(club, club_pos);
        let c_mask = as_player(p, || side.mask(&w, club, Why::Idle, &c_slots)).unwrap();
        for res_k in [UnitKind::Tree, UnitKind::BerryBush, UnitKind::GoldMine, UnitKind::StoneMine] {
            let j = c_slots.iter().position(|s| s.kind == res_k).expect("resource in slots");
            assert!(!c_mask[N_VERBS + j], "Clubman must not click {res_k:?}");
        }
        for wild_k in [UnitKind::Gazelle, UnitKind::Lion] {
            let j = c_slots.iter().position(|s| s.kind == wild_k).expect("wildlife in slots");
            assert!(c_mask[N_VERBS + j], "Clubman should still click live {wild_k:?}");
        }

        let v_slots = side.slots(vil, tc);
        let v_mask = as_player(p, || side.mask(&w, vil, Why::Idle, &v_slots)).unwrap();
        for k in [
            UnitKind::Tree,
            UnitKind::BerryBush,
            UnitKind::GoldMine,
            UnitKind::StoneMine,
            UnitKind::Gazelle,
            UnitKind::Lion,
        ] {
            let j = v_slots.iter().position(|s| s.kind == k).expect("gaia object in vil slots");
            assert!(v_mask[N_VERBS + j], "Villager should click {k:?}");
        }
    }
}

#[cfg(test)]
mod bench {
    use super::*;
    /// A fixed, symmetric policy: train villagers, gather the nearest resource, else keep/hold.
    #[test]
    #[ignore]
    fn sides_are_symmetric() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        for seed in 3..7 {
            let mut g = Game::new(start(seed, Some(&dat)), seed, Opponent::Policy);
            let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
            while !g.done && g.w.tick < 30 * 60 * 6 {
                g.obs(&mut o, &mut m);
                let gaia = |j: usize| o[S + P + j * F + 8] > 0.5;
                let a = if m[train_verb(UnitKind::Villager)] {
                    UnitAction { verb: train_verb(UnitKind::Villager), ..Default::default() }
                } else if m[Verb::Keep as usize] {
                    UnitAction { verb: Verb::Keep as usize, ..Default::default() }
                } else if let Some(j) = (1..K).find(|&j| m[N_VERBS + j] && gaia(j) && o[S + P + j * F + 17 + 9] > 0.5) {
                    UnitAction { verb: Verb::Click as usize, slot: j, cell: 0 }
                } else {
                    UnitAction { verb: Verb::Hold as usize, ..Default::default() }
                };
                g.act(a);
            }
            let vil = |s: usize| g.sides[s].belief.own_villagers().count();
            let got = |s: usize| g.sides[s].belief.gathered.wood;
            eprintln!("seed {seed}: villagers {} / {}, wood gathered {:.0} / {:.0}, why {:?}", vil(0), vil(1), got(0), got(1), g.sides.iter().map(|s| s.why_hist).collect::<Vec<_>>());
        }
    }

    #[test]
    #[ignore]
    fn env_profile() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        let mut g = Game::new(start(5, Some(&dat)), 5, Opponent::Policy);
        let mut rng = Rng::new(1);
        let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
        let mut n = 0;
        let t0 = Instant::now();
        while !g.done && g.w.tick < 30 * 60 * 8 {
            g.obs(&mut o, &mut m);
            let verbs: Vec<usize> = (0..N_VERBS).filter(|&v| m[v]).collect();
            let verb = verbs[rng.below(verbs.len())];
            let h = heads();
            let pick = |off: usize, k: usize, rng: &mut Rng| {
                let ok: Vec<usize> = (0..k).filter(|&i| m[off + i]).collect();
                ok[rng.below(ok.len())]
            };
            let slot = if h.pointer[verb] { pick(N_VERBS, K, &mut rng) } else { 0 };
            let cell = h.cell[verb].map_or(0, |s| pick(N_VERBS + K + s * CELLS, CELLS, &mut rng));
            n += 1;
            g.act(UnitAction { verb, slot, cell });
        }
        eprintln!("why per side {:?}", g.sides.iter().map(|s| s.why_hist).collect::<Vec<_>>());
        eprintln!("questions per side {:?}, villagers {:?}", g.sides.iter().map(|s| s.steps).collect::<Vec<_>>(), g.sides.iter().map(|s| s.belief.own_villagers().count()).collect::<Vec<_>>());
        eprintln!("8 game-min: {n} questions in {:.2}s; [question, step, belief, gazelle, events, obs, answer] = {:?}", t0.elapsed().as_secs_f64(), g.prof.map(|x| (x * 100.0).round() / 100.0));
    }

    #[test]
    #[ignore]
    fn infer_speed() {
        use crate::ppo::PpoConfig;
        use burn::tensor::Device;
        for dev in [Device::flex()] {
            let mut ppo = EntityPpo::new(PpoConfig { hidden: 128, ..Default::default() }, DIMS, heads(), dev);
            for b in [1usize, 4, 16, 64, 256] {
                let obs = vec![0.1f32; b * OBS];
                let mask = vec![true; b * MASK];
                ppo.act_probs(&obs, &mask, false);
                let t = std::time::Instant::now();
                for _ in 0..5 {
                    ppo.act_probs(&obs, &mask, false);
                }
                eprintln!("b={b}: {:.1} ms/call", t.elapsed().as_secs_f64() * 200.0);
            }
        }
    }
}

#[cfg(test)]
mod builders_left_alone {
    use super::*;
    /// A villager building is never asked again for no reason (only once done, or when hit).
    #[test]
    fn builders_are_not_asked_again_while_building() {
        let mut g = Game::new(start(5, None), 5, Opponent::Policy);
        let mut rng = Rng::new(3);
        let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
        let (mut asked_building, mut built) = (0, 0);
        while !g.done && g.w.tick < 30 * 60 * 6 {
            g.ask_reward();
            g.obs(&mut o, &mut m);
            let s = g.cur;
            let (id, why) = { let q = g.sides[s].q.as_ref().unwrap(); (q.0, q.1) };
            if why == Why::Reask && g.sides[s].belief.own_entity(id).is_some_and(|e| matches!(e.state, EntityState::Build(_))) && g.w.entity(id).is_some_and(|e| e.hp >= e.max_hp) {
                asked_building += 1;
            }
            // Build a House whenever one may be built, else keep at work, else at random.
            let h = BUILD_BASE + BUILD_KINDS.iter().position(|&k| k == UnitKind::House).unwrap();
            let a = if m[h] {
                built += 1;
                let off = N_VERBS + K + (1 + h - BUILD_BASE) * CELLS;
                UnitAction { verb: h, slot: 0, cell: (0..CELLS).find(|&c| m[off + c]).unwrap() }
            } else if m[Verb::Keep as usize] {
                UnitAction { verb: Verb::Keep as usize, ..Default::default() }
            } else {
                let v: Vec<usize> = (0..N_VERBS).filter(|&v| m[v] && !heads().pointer[v] && heads().cell[v].is_none()).collect();
                UnitAction { verb: v[rng.below(v.len())], ..Default::default() }
            };
            g.act(a);
        }
        assert!(built > 0);
        assert_eq!(asked_building, 0);
    }
}

#[cfg(test)]
mod elephant_verb {
    use super::*;
    /// A villager handed the elephant hunt: the script takes it and its 4 nearest, brings the
    /// meat home with no one killed, and none of them is asked while it hunts.
    #[test]
    #[ignore] // needs ~/AOE1/data2/empires.dat
    fn hunt_elephant_brings_meat_home() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        let mut done = 0;
        IMITATE.store(true, std::sync::atomic::Ordering::Relaxed);
        let mut model = std::env::var("MODEL").ok().map(|path| {
            let mut ppo = EntityPpo::new(crate::ppo::PpoConfig { hidden: 128, ..Default::default() }, DIMS, heads(), burn::tensor::Device::flex());
            load_model(&mut ppo, &path);
            ppo
        });
        let seeds: Vec<u64> = if let Ok(x) = std::env::var("ELE_SEED") { vec![x.parse().unwrap()] } else if std::env::var("ELE_SCAN").is_ok() { (1..=24).collect() } else { vec![3, 4, 5, 6] };
        for seed in seeds {
            let mut g = Game::new(start(seed, Some(&dat)), seed, Opponent::Policy);
            let p = side_player(0);
            let tc = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).unwrap().pos;
            let mut still: HashMap<EntityId, (Vec2, u64, bool)> = HashMap::new();
            let Some((el, at)) = g.w.entities.iter().filter(|e| e.kind == UnitKind::Elephant && e.hp > 0.0).map(|e| (e.id, e.pos)).filter(|e| e.1.distance(tc) < 28.0).min_by(|a, b| a.1.distance(tc).total_cmp(&b.1.distance(tc))) else { continue };
            for k in 0..2 {
                g.w.spawn_entity(p, UnitKind::Villager, tc + Vec2::new(3.0 + k as f32, 3.0), 0, 1.0, (0, 0));
            }
            let scout = aoe_core::fog::SightArea::Circle { player: p.0, x: at.x as i32, y: at.y as i32, r: 5 };
            g.w.fog.explore(scout);
            g.sides[0].belief.update(&g.w);
            g.w.fog.unexplore(scout);
            let food0 = g.w.player(p).stats.gathered.food;
            let vils: Vec<EntityId> = g.w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).map(|e| e.id).collect();
            let (mut handed, mut asked_hunter) = (false, 0);
            let mut kinds: HashMap<usize, usize> = HashMap::new();
            let mut trace_at = 0;
            let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
            while g.w.tick < 30 * 300 {
                g.ask_reward();
                g.obs(&mut o, &mut m);
                let s = g.cur;
                let id = g.sides[s].q.as_ref().unwrap().0;
                if s == 0 && g.sides[0].el.iter().any(|h| h.units().contains(&id)) {
                    asked_hunter += 1;
                }
                let freed_lurer = s == 0 && handed && g.sides[0].el.iter().all(|h| h.lurer == id) && g.w.entity(el).is_none_or(|e| e.hp <= 0.0 || e.is_carcass);
                let a = if s == 0 && !handed && m[Verb::Elephant as usize] {
                    handed = true;
                    UnitAction { verb: Verb::Elephant as usize, ..Default::default() }
                } else if let Some(p) = model.as_mut().filter(|_| s == 0) {
                    let a = p.act_probs(&o, &m, false).0[0];
                    if (std::env::var("ELE_TRACE").is_ok() || (std::env::var("ELE_SCAN").is_ok() && g.sides[0].el.iter().any(|h| h.lurer == id))) && (freed_lurer || g.sides[0].q.as_ref().is_some_and(|q| q.1 == Why::Idle)) {
                        let e = g.w.entity(id).unwrap();
                        eprintln!("  asked {id:?} ({:?}, {:?}) at t {:.0}: {}", g.sides[0].q.as_ref().unwrap().1, e.state, g.w.tick as f32 / 30.0, verb_name(a.verb));
                    }
                    a
                } else if m[Verb::Keep as usize] {
                    UnitAction { verb: Verb::Keep as usize, ..Default::default() }
                } else {
                    UnitAction { verb: Verb::Hold as usize, ..Default::default() }
                };
                g.act(a);
                if std::env::var("ELE_TRACE").is_ok() && handed && g.w.tick >= trace_at && g.w.entity(el).is_none_or(|e| e.hp <= 0.0 || e.is_carcass) {
                    let st: Vec<String> = vils
                        .iter()
                        .filter_map(|v| g.w.entity(*v))
                        .map(|u| {
                            let st = match &u.state {
                                EntityState::Gather { .. } if u.gather_phase == aoe_core::GatherPhase::Searching => "SEARCHING".to_string(),
                                EntityState::Gather { .. } => "gather".to_string(),
                                EntityState::ReturnResource { .. } => "return".to_string(),
                                EntityState::Idle => "IDLE".to_string(),
                                x => format!("{x:?}").chars().take(20).collect(),
                            };
                            format!("{}{} {st} c{:.0} d{:.1}", u.id.0, if g.sides[0].hunting(u.id) { "*" } else { "" }, u.carry_amount, g.w.entity(el).map_or(0.0, |e| e.pos.distance(u.pos)))
                        })
                        .collect();
                    eprintln!("t {:.0}: {}", g.w.tick as f32 / 30.0, st.join(" | "));
                    trace_at = g.w.tick + 150;
                }
                if std::env::var("BUILD_TRACE").is_ok() && g.w.tick >= trace_at {
                    for u in g.w.entities.iter().filter(|u| u.owner == p && u.kind == UnitKind::Villager) {
                        if let EntityState::Build(b) = u.state && let Some(bd) = g.w.entity(b) {
                            let c = g.w.entity(el).map_or(Vec2::ZERO, |e| e.pos);
                            eprintln!("    t {:.0}: {:?} builds {:?} {:?} at {:.1},{:.1} (carcass {:.1} away), it at {:.1},{:.1} gap {:.1} vel {:.2} path {} working {} goal {:?}", g.w.tick as f32 / 30.0, u.id, bd.kind, b, bd.pos.x, bd.pos.y, bd.pos.distance(c), u.pos.x, u.pos.y, u.pos.distance(bd.pos), u.vel.length(), u.path.len(), u.build_working, u.path.back());
                        }
                    }
                    trace_at = g.w.tick + 30;
                }
                if std::env::var("ELE_SCAN").is_ok() && let Some(c) = g.w.entity(el).filter(|e| (e.is_carcass || e.hp <= 0.0) && e.resource_left > 0.0).map(|e| e.pos) {
                    for u in g.w.entities.iter().filter(|u| u.owner == p && u.kind == UnitKind::Villager && u.hp > 0.0 && u.pos.distance(c) < 6.0) {
                        let working = matches!(u.state, EntityState::Gather { .. }) && u.gather_phase == aoe_core::GatherPhase::Working;
                        let e = still.entry(u.id).or_insert((u.pos, g.w.tick, false));
                        if working || u.pos.distance(e.0) > 0.5 {
                            *e = (u.pos, g.w.tick, false);
                        } else if g.w.tick > e.1 + 300 && !e.2 {
                            e.2 = true;
                            println!("  seed {seed} t {:.0}: {:?} stands {:.0}s at {:.1} from the carcass: hunting {}, lurer {}, {:?} phase {:?} carry {:.0}, meat left {:.0}", g.w.tick as f32 / 30.0, u.id, (g.w.tick - e.1) as f32 / 30.0, u.pos.distance(c), g.sides[0].hunting(u.id), g.sides[0].el.iter().any(|h| h.lurer == u.id), u.state, u.gather_phase, u.carry_amount, g.w.entity(el).map_or(0.0, |e| e.resource_left));
                        }
                    }
                }
                for x in g.sides[0].shown.drain(..) {
                    assert!(action_legal(&x.mask, &x.act), "illegal sample {:?}", x.act);
                    assert_eq!(x.obs.len(), OBS);
                    *kinds.entry(x.act.verb).or_insert(0) += 1;
                }
                if handed && g.sides[0].el.is_empty() && g.w.entity(el).is_none_or(|e| e.resource_left <= 0.0) {
                    break;
                }
            }
            let meat = g.w.player(p).stats.gathered.food - food0;
            let dead = vils.iter().filter(|v| g.w.entity(**v).is_none_or(|e| e.is_dying() || e.hp <= 0.0)).count();
            let named: Vec<String> = kinds.iter().map(|(v, n)| format!("{} {n}", verb_name(*v))).collect();
            println!("seed {seed}: elephant {:.0} tiles from home, handed {handed}, meat {meat:.0}, dead {dead}, hunters asked {asked_hunter}, {:.0} s; script orders as actions: {named:?}", at.distance(tc), g.w.tick as f32 / 30.0);
            assert!(kinds.values().sum::<usize>() >= 5, "no script orders sampled");
            if std::env::var("ELE_SCAN").is_ok() {
                continue;
            }
            assert!(handed, "the verb was never legal");
            assert_eq!(dead, 0);
            assert_eq!(asked_hunter, 0);
            if meat >= 150.0 {
                done += 1;
            }
        }
        assert!(done >= 1, "no hunt brought meat home");
    }
}

#[cfg(test)]
mod gazelle_verb {
    use super::*;
    /// A villager handed the gazelle hunt: the push script brings meat home, the hunter is not
    /// asked while it hunts, and its orders come out as legal actions to imitate.
    #[test]
    #[ignore] // needs ~/AOE1/data2/empires.dat
    fn hunt_gazelle_brings_meat_home() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        IMITATE.store(true, std::sync::atomic::Ordering::Relaxed);
        GAZELLE_ON.store(true, std::sync::atomic::Ordering::Relaxed);
        let mut done = 0;
        let seeds: Vec<u64> = std::env::var("GZ_SEEDS").map_or(vec![3, 4, 5, 6], |v| v.split(',').filter_map(|x| x.parse().ok()).collect());
        for seed in seeds {
            let mut g = Game::new(start(seed, Some(&dat)), seed, Opponent::Policy);
            let p = side_player(0);
            let tc = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).unwrap().pos;
            let Some(at) = g.w.entities.iter().filter(|e| e.kind == UnitKind::Gazelle && e.hp > 0.0).map(|e| e.pos).filter(|a| a.distance(tc) < 28.0).min_by(|a, b| a.distance(tc).total_cmp(&b.distance(tc))) else { continue };
            let scout = aoe_core::fog::SightArea::Circle { player: p.0, x: at.x as i32, y: at.y as i32, r: 6 };
            g.w.fog.explore(scout);
            g.sides[0].belief.update(&g.w);
            g.w.fog.unexplore(scout);
            let food0 = g.w.player(p).stats.gathered.food;
            let shots0 = crate::envs::hunt_group::shot_stats();
            let vils: Vec<EntityId> = g.w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).map(|e| e.id).collect();
            let (mut handed, mut asked_hunter) = (false, 0);
            let mut kinds: HashMap<usize, usize> = HashMap::new();
            let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
            // Where each gazelle died: tiles from the nearest drop site's edge.
            let mut died: Vec<f32> = Vec::new();
            let mut alive: HashSet<EntityId> = g.w.entities.iter().filter(|e| e.kind == UnitKind::Gazelle && e.hp > 0.0).map(|e| e.id).collect();
            let edge = |w: &World, q: Vec2| {
                w.entities
                    .iter()
                    .filter(|e| e.owner == p && matches!(e.kind, UnitKind::TownCenter | UnitKind::StoragePit) && e.is_completed())
                    .map(|e| {
                        let (fw, fh) = e.kind.footprint();
                        ((q - e.pos).abs() - Vec2::new(fw as f32, fh as f32) * 0.5).max(Vec2::ZERO).length()
                    })
                    .fold(f32::MAX, f32::min)
            };
            let mut hit: HashMap<EntityId, (f32, f32)> = HashMap::new();
            let trace = std::env::var("GZ_TRACE").is_ok();
            while g.w.tick < 30 * 240 {
                if trace && g.w.tick % 30 == 0 {
                    for gz in &g.sides[0].gz {
                        for &h in &gz.hunters() {
                            if let Some(u) = g.w.entity(h) {
                                let tgt = match &u.state { EntityState::Gather { target, .. } | EntityState::AttackUnit(target) => g.w.entity(*target).map(|t| (t.hp, edge(&g.w, t.pos))), _ => None };
                                println!("  t{:>3} hunter edge {:.1} state {:?} target {:?}", g.w.tick / 30, edge(&g.w, u.pos), std::mem::discriminant(&u.state), tgt);
                            }
                        }
                    }
                }
                for e in g.w.entities.iter().filter(|e| alive.contains(&e.id) && e.hp < e.max_hp && e.hp > 0.0) {
                    hit.entry(e.id).or_insert((edge(&g.w, e.pos), g.w.tick as f32 / 30.0));
                }
                alive.retain(|id| match g.w.entity(*id) {
                    Some(e) if e.hp > 0.0 && !e.is_carcass => true,
                    Some(e) => {
                        died.push(edge(&g.w, e.pos));
                        false
                    }
                    None => false,
                });
                g.ask_reward();
                g.obs(&mut o, &mut m);
                let s = g.cur;
                let id = g.sides[s].q.as_ref().unwrap().0;
                if s == 0 && g.sides[0].hunting(id) {
                    asked_hunter += 1;
                }
                let a = if s == 0 && !handed && m[GAZELLE] {
                    handed = true;
                    UnitAction { verb: GAZELLE, ..Default::default() }
                } else if m[Verb::Keep as usize] {
                    UnitAction { verb: Verb::Keep as usize, ..Default::default() }
                } else {
                    UnitAction { verb: Verb::Hold as usize, ..Default::default() }
                };
                g.act(a);
                for x in g.sides[0].shown.drain(..) {
                    assert!(action_legal(&x.mask, &x.act), "illegal sample {:?}", x.act);
                    *kinds.entry(x.act.verb).or_insert(0) += 1;
                }
            }
            let meat = g.w.player(p).stats.gathered.food - food0;
            let dead = vils.iter().filter(|v| g.w.entity(**v).is_none_or(|e| e.is_dying() || e.hp <= 0.0)).count();
            let named: Vec<String> = kinds.iter().map(|(v, n)| format!("{} {n}", verb_name(*v))).collect();
            let shots = crate::envs::hunt_group::shot_stats();
            println!("seed {seed}: shot since [home, gave up, cornered, no way, other] {:?}", std::array::from_fn::<u64, 5, _>(|k| shots[k] - shots0[k]));
            println!("seed {seed}: first hit (edge, s) {:?}", hit.values().collect::<Vec<_>>());
            println!("seed {seed}: died {:?} tiles from a drop site's edge", died.iter().map(|d| (d * 10.0).round() / 10.0).collect::<Vec<_>>());
            println!("seed {seed}: gazelle {:.0} tiles from home, handed {handed}, food {meat:.0}, dead {dead}, hunters asked {asked_hunter}; script orders as actions: {named:?}", at.distance(tc));
            if std::env::var("ELE_SCAN").is_ok() {
                continue;
            }
            assert!(handed, "the verb was never legal");
            assert_eq!(dead, 0);
            assert_eq!(asked_hunter, 0);
            if meat >= 100.0 && kinds.values().sum::<usize>() >= 3 {
                done += 1;
            }
        }
        assert!(done >= 1, "no hunt brought meat home");
    }
}

#[cfg(test)]
mod speed_probe {
    use super::*;
    /// Where a game's time goes with a saved model (`MODEL`), the hunts tried more.
    #[test]
    #[ignore]
    fn where_time_goes() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        let mut ppo = EntityPpo::new(crate::ppo::PpoConfig { hidden: 128, ..Default::default() }, DIMS, heads(), burn::tensor::Device::flex());
        load_model(&mut ppo, &std::env::var("MODEL").unwrap());
        ppo.eps = 0.05;
        ppo.boost = (0..N_VERBS).map(|v| v == GAZELLE || v == Verb::Elephant as usize).collect();
        ppo.boost_eps = 0.1;
        IMITATE.store(std::env::var("IMIT").is_ok(), std::sync::atomic::Ordering::Relaxed);
        let t0 = Instant::now();
        let mut g = Game::new(start(3, Some(&dat)), 3, Opponent::Policy);
        let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
        let (mut infer, mut asks, mut shown, mut hunts) = (0.0, 0, 0, 0usize);
        while g.w.tick < 30 * 60 * 8 && !g.done {
            g.ask_reward();
            g.obs(&mut o, &mut m);
            let t = Instant::now();
            let a = ppo.act_probs(&o, &m, false).0[0];
            infer += t.elapsed().as_secs_f64();
            asks += 1;
            g.act(a);
            for s in &mut g.sides {
                shown += s.shown.len();
                s.shown.clear();
            }
            hunts = hunts.max(g.sides.iter().map(|s| s.gz.len() + s.el.len()).sum());
        }
        println!("8 game min in {:.1}s: asks {asks}, infer {infer:.1}s, shown {shown}, most hunts at once {hunts}", t0.elapsed().as_secs_f64());
        println!("prof [world, run, belief, scripts, steps/events, obs, act]: {:?}", g.prof.map(|x| (x * 10.0).round() / 10.0));
    }
}

#[cfg(test)]
mod house_verb {
    use super::*;
    /// A villager handed the house script builds a house (cutting the wood first when short),
    /// is not asked meanwhile, and its orders come out as legal actions to imitate.
    #[test]
    #[ignore] // needs ~/AOE1/data2/empires.dat
    fn house_script_builds_a_house() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        IMITATE.store(true, std::sync::atomic::Ordering::Relaxed);
        for wood in [200.0, 0.0] {
            let mut g = Game::new(start(3, Some(&dat)), 3, Opponent::Policy);
            let p = side_player(0);
            g.w.player_mut(p).resources.wood = wood;
            let tc = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).unwrap().pos;
            for k in 0..4 {
                let at = tc + Vec2::new(-6.0, k as f32 - 1.5);
                g.w.spawn_entity(PlayerId::GAIA, UnitKind::Tree, at, 0, 1.0, (at.x as i32, at.y as i32));
            }
            g.sides[0].belief.update(&g.w);
            let houses = |g: &Game| g.w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::House && e.is_completed()).count();
            let h0 = houses(&g);
            let (mut handed, mut asked_worker) = (None, 0);
            let mut kinds: HashMap<usize, usize> = HashMap::new();
            let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
            while g.w.tick < 30 * 150 && houses(&g) == h0 {
                g.ask_reward();
                g.obs(&mut o, &mut m);
                let s = g.cur;
                let id = g.sides[s].q.as_ref().unwrap().0;
                if s == 0 && g.sides[0].house_job.is_some_and(|j| j.v == id) {
                    asked_worker += 1;
                }
                let a = if s == 0 && handed.is_none() && m[HOUSE] {
                    handed = Some(g.w.tick);
                    UnitAction { verb: HOUSE, ..Default::default() }
                } else if m[Verb::Keep as usize] {
                    UnitAction { verb: Verb::Keep as usize, ..Default::default() }
                } else {
                    UnitAction { verb: Verb::Hold as usize, ..Default::default() }
                };
                g.act(a);
                for x in g.sides[0].shown.drain(..) {
                    assert!(action_legal(&x.mask, &x.act), "illegal sample {:?}", x.act);
                    *kinds.entry(x.act.verb).or_insert(0) += 1;
                }
            }
            let named: Vec<String> = kinds.iter().map(|(v, n)| format!("{} {n}", verb_name(*v))).collect();
            println!("wood {wood}: handed at {:?} s, house built at {:.0} s, worker asked {asked_worker}; script orders as actions: {named:?}", handed.map(|t| t / 30), g.w.tick as f32 / 30.0);
            assert!(handed.is_some(), "never allowed");
            assert!(houses(&g) > h0, "no house");
            assert_eq!(asked_worker, 0);
            assert!(kinds.keys().any(|&v| v == BUILD_BASE + BUILD_KINDS.iter().position(|&k| k == UnitKind::House).unwrap()), "the build not imitated");
        }
    }
}


#[cfg(test)]
mod carcass_crowd {
    use super::*;
    /// A sixth villager sent to a carcass four already butcher: what it does.
    #[test]
    #[ignore] // needs ~/AOE1/data2/empires.dat
    fn extra_villager_on_a_crowded_carcass() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        let mut w = start(4, Some(&dat));
        let p = side_player(0);
        let tc = w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).unwrap().pos;
        let at = tc + Vec2::new(5.0, 5.0);
        let el = w.spawn_entity(PlayerId::GAIA, UnitKind::Elephant, at, 0, 1.0, (at.x as i32, at.y as i32));
        if let Some(e) = w.entities.iter_mut().find(|e| e.id == el) {
            e.hp = 0.5;
        }
        let vils: Vec<EntityId> = (0..5).map(|k| w.spawn_entity(p, UnitKind::Villager, at + Vec2::new(-2.0 + k as f32, -2.5), 0, 1.0, (0, 0))).collect();
        w.step(&[(p, Command::Gather { units: vils[..4].to_vec(), target: el })]);
        let mut last = String::new();
        for f in 0..30 * 90 {
            if f == 30 * 6 {
                w.step(&[(p, Command::Gather { units: vec![vils[4]], target: el })]);
                continue;
            }
            w.step(&[]);
            if f >= 30 * 6 && f % 15 == 0 {
                let u = w.entity(vils[4]).unwrap();
                let s = format!("{} {:?} carry {:.0}", match &u.state { EntityState::Idle => "IDLE", EntityState::Gather { .. } => "gather", EntityState::ReturnResource { .. } => "return", _ => "other" }, u.gather_phase, u.carry_amount);
                if u.gather_phase == aoe_core::GatherPhase::MovingToTarget && f < 30 * 45 {
                    println!("    t {:.1} pos {:.2},{:.2} vel {:.2} path {:?} action {:?}", f as f32 / 30.0, u.pos.x, u.pos.y, u.vel.length(), u.path.len(), u.villager_action);
                }
                if s != last {
                    let left = w.entity(el).map_or(0.0, |e| e.resource_left);
                    println!("t {:.1}: 5th {s}, dist {:.1}, meat left {left:.0}", f as f32 / 30.0, w.entity(el).map_or(0.0, |e| e.pos.distance(u.pos)));
                    last = s;
                }
            }
        }
    }
}

#[cfg(test)]
mod replay_probe {
    use super::*;
    /// Plays a saved game (`REPLAY` json) to around `AT` seconds and shows the villagers near
    /// the elephants and what was last ordered to each.
    #[test]
    #[ignore]
    fn who_stands_by_the_elephant() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        let rep: aoe_core::Replay = serde_json::from_str(&std::fs::read_to_string(std::env::var("REPLAY").unwrap()).unwrap()).unwrap();
        let at: f32 = std::env::var("AT").unwrap().parse().unwrap();
        let mut w = World::new(rep.config.clone(), Some(&dat));
        if let Some(s) = &rep.setup {
            w.apply_setup(s);
        }
        let mut next = 0;
        let mut last_order: HashMap<EntityId, (u64, String)> = HashMap::new();
        let (from, to) = (((at - 15.0) * 30.0) as u64, ((at + 10.0) * 30.0) as u64);
        while w.tick < to {
            let mut now = Vec::new();
            while next < rep.cmds.len() && rep.cmds[next].0 <= w.tick {
                let c = &rep.cmds[next];
                for u in demo_named(&c.2) {
                    let s: String = format!("{:?}", c.2).chars().take(90).collect();
                    last_order.insert(u, (c.0, s));
                }
                now.push((c.1, c.2.clone()));
                next += 1;
            }
            w.step(&now);
            if w.tick >= from && w.tick % 60 == 0 {
                let els: Vec<Vec2> = w.entities.iter().filter(|e| e.kind == UnitKind::Elephant).map(|e| e.pos).collect();
                println!("t {:.0}s ({}:{:02})", w.tick as f32 / 30.0, w.tick / 1800, (w.tick / 30) % 60);
                for e in w.entities.iter().filter(|e| e.kind == UnitKind::Elephant && (e.is_carcass || e.hp <= 0.0 || e.resource_left < 300.0)) {
                    println!("  elephant {:?} at {:.1},{:.1} hp {:.0} meat {:.0}", e.id, e.pos.x, e.pos.y, e.hp, e.resource_left);
                }
                for u in w.entities.iter().filter(|u| u.kind == UnitKind::Villager && els.iter().any(|p| p.distance(u.pos) < 7.0)) {
                    let st: String = format!("{:?}", u.state).chars().take(60).collect();
                    let o = last_order.get(&u.id).map(|(t, s)| format!("{:.0}s ago: {s}", (w.tick - t) as f32 / 30.0)).unwrap_or_default();
                    println!("  P{} {:?} {st} {:?} carry {:.0} vel {:.2} | last order {o}", u.owner.0, u.id, u.gather_phase, u.carry_amount, u.vel.length());
                }
            }
        }
    }
}

#[cfg(test)]
mod scout_verb {
    use super::*;
    /// A villager handed the scout script opens the map for `SCOUT_FOR`, is not asked meanwhile,
    /// is asked again after, and its walks come out as legal actions to imitate.
    #[test]
    #[ignore] // needs ~/AOE1/data2/empires.dat
    fn scout_script_explores_then_lets_go() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        IMITATE.store(true, std::sync::atomic::Ordering::Relaxed);
        let mut g = Game::new(start(3, Some(&dat)), 3, Opponent::Policy);
        let un0 = g.sides[0].belief.unexplored_fraction();
        let (mut handed, mut asked_scout, mut asked_after) = (None, 0, None);
        let mut kinds: HashMap<usize, usize> = HashMap::new();
        let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
        while g.w.tick < 30 * 90 {
            g.ask_reward();
            g.obs(&mut o, &mut m);
            let s = g.cur;
            let id = g.sides[s].q.as_ref().unwrap().0;
            if s == 0 && let Some((v, t)) = handed && v == id {
                if g.sides[0].scout.is_some() {
                    asked_scout += 1;
                } else if asked_after.is_none() {
                    asked_after = Some((g.w.tick - t) / 30);
                }
            }
            let a = if s == 0 && handed.is_none() && m[SCOUT] {
                handed = Some((id, g.w.tick));
                UnitAction { verb: SCOUT, ..Default::default() }
            } else if m[Verb::Keep as usize] {
                UnitAction { verb: Verb::Keep as usize, ..Default::default() }
            } else {
                UnitAction { verb: Verb::Hold as usize, ..Default::default() }
            };
            g.act(a);
            for x in g.sides[0].shown.drain(..) {
                assert!(action_legal(&x.mask, &x.act), "illegal sample {:?}", x.act);
                *kinds.entry(x.act.verb).or_insert(0) += 1;
            }
        }
        let un1 = g.sides[0].belief.unexplored_fraction();
        let named: Vec<String> = kinds.iter().map(|(v, n)| format!("{} {n}", verb_name(*v))).collect();
        println!("explored {:.1}% -> {:.1}%, scout asked {asked_scout} while scouting, asked again after {asked_after:?} s; orders as actions: {named:?}", (1.0 - un0) * 100.0, (1.0 - un1) * 100.0);
        assert!(handed.is_some());
        assert_eq!(asked_scout, 0);
        assert!(asked_after.is_some_and(|s| (60..=62).contains(&s)));
        assert!(un0 - un1 > 0.01, "explored too little");
        assert!(kinds.values().sum::<usize>() >= 3);
    }
}

#[cfg(test)]
mod bg_verb {
    use super::*;
    /// A villager handed the granary script builds a Granary by a berry patch, is not asked
    /// meanwhile, and the build comes out as a legal action to imitate.
    #[test]
    #[ignore] // needs ~/AOE1/data2/empires.dat
    fn bg_script_builds_by_the_berries() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        IMITATE.store(true, std::sync::atomic::Ordering::Relaxed);
        let mut built = 0;
        for seed in [3u64, 4, 5] {
            let mut g = Game::new(start(seed, Some(&dat)), seed, Opponent::Policy);
            let p = side_player(0);
            let tc = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).unwrap().pos;
            let Some(bush) = g.w.entities.iter().filter(|e| e.kind == UnitKind::BerryBush).map(|e| e.pos).min_by(|a, b| a.distance(tc).total_cmp(&b.distance(tc))) else { continue };
            let scout = aoe_core::fog::SightArea::Circle { player: p.0, x: bush.x as i32, y: bush.y as i32, r: 8 };
            g.w.fog.explore(scout);
            g.sides[0].belief.update(&g.w);
            let granary = |g: &Game| g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::Granary && e.is_completed()).map(|e| e.pos);
            let (mut handed, mut asked_worker) = (false, 0);
            let mut kinds: HashMap<usize, usize> = HashMap::new();
            let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
            while g.w.tick < 30 * 150 && granary(&g).is_none() {
                g.ask_reward();
                g.obs(&mut o, &mut m);
                let s = g.cur;
                let id = g.sides[s].q.as_ref().unwrap().0;
                if s == 0 && g.sides[0].bg_job.is_some_and(|j| j.v == id) {
                    asked_worker += 1;
                }
                let a = if s == 0 && !handed && m[BG_SCRIPT] {
                    handed = true;
                    UnitAction { verb: BG_SCRIPT, ..Default::default() }
                } else if m[Verb::Keep as usize] {
                    UnitAction { verb: Verb::Keep as usize, ..Default::default() }
                } else {
                    UnitAction { verb: Verb::Hold as usize, ..Default::default() }
                };
                g.act(a);
                for x in g.sides[0].shown.drain(..) {
                    assert!(action_legal(&x.mask, &x.act), "illegal sample {:?}", x.act);
                    *kinds.entry(x.act.verb).or_insert(0) += 1;
                }
            }
            let gp = granary(&g);
            let named: Vec<String> = kinds.iter().map(|(v, n)| format!("{} {n}", verb_name(*v))).collect();
            let near = gp.map(|gp| g.w.entities.iter().filter(|e| e.kind == UnitKind::BerryBush).map(|e| e.pos.distance(gp)).fold(f32::MAX, f32::min));
            println!("seed {seed}: handed {handed}, granary {gp:?} {near:?} tiles from a bush, at {:.0} s, worker asked {asked_worker}; orders as actions: {named:?}", g.w.tick as f32 / 30.0);
            assert!(handed);
            assert_eq!(asked_worker, 0);
            if near.is_some_and(|d| d <= BG_REACH as f32 + 2.5) {
                built += 1;
            }
        }
        assert!(built >= 2, "granaries by the berries: {built}");
    }
}

#[cfg(test)]
mod lion_verb {
    use super::*;
    /// A villager handed the lion fight, with the two others near, kills a lion that came at
    /// them; none is asked meanwhile, all are asked after, the strikes come out as legal actions.
    #[test]
    #[ignore] // needs ~/AOE1/data2/empires.dat
    fn lion_fight_kills_the_lion() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        IMITATE.store(true, std::sync::atomic::Ordering::Relaxed);
        for seed in [3u64, 4] {
            let mut g = Game::new(start(seed, Some(&dat)), seed, Opponent::Policy);
            let p = side_player(0);
            let vils: Vec<EntityId> = g.w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).map(|e| e.id).collect();
            let v0 = g.w.entity(vils[0]).unwrap().pos;
            let at = v0 + Vec2::new(4.0, 0.0);
            let lion = g.w.spawn_entity(PlayerId::GAIA, UnitKind::Lion, at, 0, 1.0, (at.x as i32, at.y as i32));
            let (mut handed, mut asked_team, mut kills) = (false, 0, false);
            let mut kinds: HashMap<usize, usize> = HashMap::new();
            let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
            while g.w.tick < 30 * 90 {
                g.ask_reward();
                g.obs(&mut o, &mut m);
                let s = g.cur;
                let id = g.sides[s].q.as_ref().unwrap().0;
                if s == 0 && g.sides[0].lion.as_ref().is_some_and(|l| l.team.contains(&id)) {
                    asked_team += 1;
                }
                let a = if s == 0 && !handed && m[LION] {
                    handed = true;
                    UnitAction { verb: LION, ..Default::default() }
                } else if m[Verb::Keep as usize] {
                    UnitAction { verb: Verb::Keep as usize, ..Default::default() }
                } else {
                    UnitAction { verb: Verb::Hold as usize, ..Default::default() }
                };
                g.act(a);
                for x in g.sides[0].shown.drain(..) {
                    assert!(action_legal(&x.mask, &x.act), "illegal sample {:?}", x.act);
                    *kinds.entry(x.act.verb).or_insert(0) += 1;
                }
                if g.w.entity(lion).is_none_or(|l| l.hp <= 0.0 || l.is_carcass) {
                    kills = true;
                    if g.sides[0].lion.is_none() {
                        break;
                    }
                }
            }
            let dead = vils.iter().filter(|v| g.w.entity(**v).is_none_or(|e| e.is_dying() || e.hp <= 0.0)).count();
            let hp: Vec<f32> = vils.iter().filter_map(|v| g.w.entity(*v)).map(|e| e.hp).collect();
            let named: Vec<String> = kinds.iter().map(|(v, n)| format!("{} {n}", verb_name(*v))).collect();
            println!("seed {seed}: handed {handed}, lion down {kills} at {:.0} s, villagers dead {dead} hp {hp:?}, team asked {asked_team}; orders as actions: {named:?}", g.w.tick as f32 / 30.0);
            assert!(handed && kills);
            assert_eq!(asked_team, 0);
            assert_eq!(dead, 0);
            assert!(kinds.values().sum::<usize>() >= 1);
        }
    }
}

#[cfg(test)]
mod first_bs_hook {
    use super::*;
    /// The first Storage Pit: not before a Granary; then put by the forest whatever cell the
    /// policy picked, and that spot imitated.
    #[test]
    #[ignore] // needs ~/AOE1/data2/empires.dat
    fn first_bs_goes_by_the_forest_after_a_granary() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        IMITATE.store(true, std::sync::atomic::Ordering::Relaxed);
        HOOK_FIRST_BS.store(true, std::sync::atomic::Ordering::Relaxed);
        let sp = BUILD_BASE + BUILD_KINDS.iter().position(|&k| k == UnitKind::StoragePit).unwrap();
        let mut g = Game::new(start(3, Some(&dat)), 3, Opponent::Policy);
        let p = side_player(0);
        let tc = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).unwrap().pos;
        let scout = aoe_core::fog::SightArea::Circle { player: p.0, x: tc.x as i32, y: tc.y as i32, r: 22 };
        g.w.fog.explore(scout);
        g.w.player_mut(p).resources.wood = 1000.0;
        g.sides[0].belief.update(&g.w);
        let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
        // Ask a villager: no Granary, no Storage Pit allowed.
        let ask = |g: &mut Game, o: &mut Vec<f32>, m: &mut Vec<bool>| loop {
            g.ask_reward();
            g.obs(o, m);
            if g.cur == 0 && g.w.entity(g.sides[0].q.as_ref().unwrap().0).is_some_and(|e| e.kind == UnitKind::Villager) {
                return;
            }
            g.act(UnitAction { verb: Verb::Hold as usize, ..Default::default() });
        };
        // Before any Granary: allowed, but called off.
        // Plays on through the game loop (the side's orders go out), everyone holding.
        let run = |g: &mut Game, o: &mut Vec<f32>, m: &mut Vec<bool>, ticks: u64| {
            let end = g.w.tick + ticks;
            while g.w.tick < end {
                g.ask_reward();
                g.obs(o, m);
                g.act(UnitAction { verb: Verb::Hold as usize, ..Default::default() });
            }
        };
        ask(&mut g, &mut o, &mut m);
        let off = N_VERBS + K + (1 + sp - BUILD_BASE) * CELLS;
        assert!(m[sp], "the Storage Pit should stay allowed");
        let cell = (0..CELLS).find(|&c| m[off + c]).unwrap();
        g.act(UnitAction { verb: sp, slot: 0, cell });
        run(&mut g, &mut o, &mut m, 30 * 3);
        assert!(!g.w.entities.iter().any(|e| e.owner == p && e.kind == UnitKind::StoragePit), "built before a Granary");
        g.sides[0].shown.clear();
        let at = tc + Vec2::new(-5.0, 4.0);
        g.w.spawn_entity(p, UnitKind::Granary, at, 0, 1.0, (at.x as i32 - 1, at.y as i32 - 1));
        for _ in 0..70 {
            g.w.step(&[]);
        }
        g.sides[0].belief.update(&g.w);
        g.sides[0].build_masks_at = None;
        g.sides[0].forest = None;
        ask(&mut g, &mut o, &mut m);
        // The policy's own cell: the first it may build on, anywhere.
        let cell = (0..CELLS).find(|&c| m[off + c]).unwrap();
        g.act(UnitAction { verb: sp, slot: 0, cell });
        let shown = std::mem::take(&mut g.sides[0].shown);
        run(&mut g, &mut o, &mut m, 30 * 3);
        let bs = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::StoragePit).map(|e| e.pos).expect("no Storage Pit placed");
        let trees = g.w.entities.iter().filter(|e| e.kind == UnitKind::Tree && e.pos.distance(bs) <= FOREST_COUNT).count();
        let picked = cell_center(g.w.map.width, g.w.map.height, cell);
        println!("policy picked {picked:?}; the pit went to {bs:?} with {trees} trees within {FOREST_COUNT} tiles, {:.0} from the TC; imitated {:?}", bs.distance(tc), shown.iter().map(|x| (verb_name(x.act.verb), x.act.cell)).collect::<Vec<_>>());
        assert!(trees >= 5, "not by the forest");
        assert!(shown.iter().any(|x| x.act.verb == sp && action_legal(&x.mask, &x.act)), "the spot not imitated");
    }
}

#[cfg(test)]
mod wood_verb {
    use super::*;
    /// Villagers handed `wood by home` cut trees by the Town Centre, spread over the trees,
    /// each order a legal action to imitate.
    #[test]
    #[ignore] // needs ~/AOE1/data2/empires.dat
    fn wood_by_home_cuts_near_the_tc() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        IMITATE.store(true, std::sync::atomic::Ordering::Relaxed);
        for seed in [3u64, 4] {
            let mut g = Game::new(start(seed, Some(&dat)), seed, Opponent::Policy);
            let p = side_player(0);
            let tc = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).unwrap().pos;
            // The trees round home seen (a scout's walk): the TC's own sight seldom reaches them.
            g.w.fog.explore(aoe_core::fog::SightArea::Circle { player: p.0, x: tc.x as i32, y: tc.y as i32, r: 14 });
            g.sides[0].belief.update(&g.w);
            let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
            let mut given = 0;
            let mut shown = 0;
            while g.w.tick < 30 * 40 {
                g.ask_reward();
                g.obs(&mut o, &mut m);
                let a = if g.cur == 0 && m[WOOD] && given < 3 {
                    given += 1;
                    UnitAction { verb: WOOD, ..Default::default() }
                } else if m[Verb::Keep as usize] {
                    UnitAction { verb: Verb::Keep as usize, ..Default::default() }
                } else {
                    UnitAction { verb: Verb::Hold as usize, ..Default::default() }
                };
                g.act(a);
                for x in g.sides[0].shown.drain(..) {
                    assert!(action_legal(&x.mask, &x.act), "illegal sample {:?}", x.act);
                    shown += 1;
                }
            }
            let trees: Vec<(EntityId, f32)> = g
                .w
                .entities
                .iter()
                .filter(|e| e.owner == p && e.kind == UnitKind::Villager)
                .filter_map(|e| match &e.state {
                    EntityState::Gather { target, kind: UnitKind::Tree, .. } => g.w.entity(*target).map(|t| (*target, t.pos.distance(tc))),
                    EntityState::ReturnResource { res_kind: Some(UnitKind::Tree), .. } => Some((e.id, 0.0)),
                    _ => None,
                })
                .collect();
            println!("seed {seed}: handed {given}, cutting {} (tree, tiles from TC) {trees:?}, imitated {shown}", trees.len());
            assert_eq!(given, 3);
            assert!(trees.len() >= 3);
            assert!(trees.iter().all(|t| t.1 <= WOOD_NEAR + 1.0));
            assert!(shown >= 3);
            let mut ids: Vec<EntityId> = trees.iter().map(|t| t.0).collect();
            ids.sort_unstable();
            ids.dedup();
            assert!(ids.len() >= 2, "all on one tree");
        }
    }
}

#[cfg(test)]
mod bg_hook {
    use super::*;
    /// With the BG hook, a Granary the policy puts anywhere goes by the berries (imitated).
    #[test]
    #[ignore] // needs ~/AOE1/data2/empires.dat
    fn every_granary_goes_by_the_berries() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        IMITATE.store(true, std::sync::atomic::Ordering::Relaxed);
        HOOK_BG.store(true, std::sync::atomic::Ordering::Relaxed);
        let bg = BUILD_BASE + BUILD_KINDS.iter().position(|&k| k == UnitKind::Granary).unwrap();
        for seed in [3u64, 4, 5] {
            let mut g = Game::new(start(seed, Some(&dat)), seed, Opponent::Policy);
            let p = side_player(0);
            let tc = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).unwrap().pos;
            let bush = g.w.entities.iter().filter(|e| e.kind == UnitKind::BerryBush).map(|e| e.pos).min_by(|a, b| a.distance(tc).total_cmp(&b.distance(tc))).unwrap();
            g.w.fog.explore(aoe_core::fog::SightArea::Circle { player: p.0, x: tc.x as i32, y: tc.y as i32, r: 12 });
            g.w.fog.explore(aoe_core::fog::SightArea::Circle { player: p.0, x: bush.x as i32, y: bush.y as i32, r: 8 });
            g.w.player_mut(p).resources.wood = 1000.0;
            g.sides[0].belief.update(&g.w);
            let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
            let off = N_VERBS + K + (1 + bg - BUILD_BASE) * CELLS;
            let mut shown = Vec::new();
            let mut picked = None;
            while g.w.tick < 30 * 10 {
                g.ask_reward();
                g.obs(&mut o, &mut m);
                let a = if g.cur == 0 && picked.is_none() && m[bg] && g.w.entity(g.sides[0].q.as_ref().unwrap().0).is_some_and(|e| e.kind == UnitKind::Villager) {
                    // The policy's own cell: the farthest from the bush it may build on.
                    let c = (0..CELLS).filter(|&c| m[off + c]).max_by(|&a, &b| cell_center(g.w.map.width, g.w.map.height, a).distance(bush).total_cmp(&cell_center(g.w.map.width, g.w.map.height, b).distance(bush))).unwrap();
                    picked = Some(cell_center(g.w.map.width, g.w.map.height, c));
                    UnitAction { verb: bg, slot: 0, cell: c }
                } else {
                    UnitAction { verb: Verb::Hold as usize, ..Default::default() }
                };
                g.act(a);
                shown.extend(g.sides[0].shown.drain(..));
            }
            let gp = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::Granary).map(|e| e.pos).expect("no Granary");
            let near = g.w.entities.iter().filter(|e| e.kind == UnitKind::BerryBush).map(|e| e.pos.distance(gp)).fold(f32::MAX, f32::min);
            println!("seed {seed}: picked {picked:?}, granary at {gp:?}, {near:.1} tiles from a bush; imitated {:?}", shown.iter().map(|x| verb_name(x.act.verb)).collect::<Vec<_>>());
            assert!(near <= BG_REACH as f32 + 2.5);
            assert!(shown.iter().any(|x| x.act.verb == bg && action_legal(&x.mask, &x.act)));
        }
    }
}

#[cfg(test)]
mod script_owns {
    use super::*;
    /// A unit a script took while its question was out: the policy's answer gives no order;
    /// another unit's answer still does.
    #[test]
    #[ignore] // needs ~/AOE1/data2/empires.dat
    fn answers_for_script_units_are_dropped() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        let mut g = Game::new(start(3, Some(&dat)), 3, Opponent::Policy);
        let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
        let mut checked = [false; 2];
        while g.w.tick < 30 * 20 && !(checked[0] && checked[1]) {
            g.ask_reward();
            g.obs(&mut o, &mut m);
            let id = g.sides[g.cur].q.as_ref().unwrap().0;
            let vil = g.cur == 0 && g.w.entity(id).is_some_and(|e| e.kind == UnitKind::Villager);
            let mv = (0..CELLS).find(|&c| m[N_VERBS + K + c]).filter(|_| vil && m[Verb::Move as usize]);
            let Some(cell) = mv else {
                g.act(UnitAction { verb: Verb::Hold as usize, ..Default::default() });
                continue;
            };
            let take = !checked[0];
            if take {
                // The scout script takes it now, its question still out.
                let home = g.w.entities.iter().find(|e| e.owner == side_player(0) && e.kind == UnitKind::TownCenter).unwrap().pos;
                g.sides[0].scout = Some((crate::skills::scout::Scout::new(id, home), g.w.tick));
            }
            let n0 = g.sides[0].cmds.len();
            let w = &g.w;
            g.sides[0].answer(w, UnitAction { verb: Verb::Move as usize, slot: 0, cell });
            let ordered = g.sides[0].cmds[n0..].iter().any(|c| matches!(&c.1, Command::Move { units, .. } if units.contains(&id)));
            if take {
                assert!(!ordered, "the policy moved a unit the scout script has");
                assert_eq!(g.sides[0].script_dropped, 1);
                g.sides[0].scout = None;
                checked[0] = true;
            } else {
                assert!(ordered, "a free unit's move was dropped");
                checked[1] = true;
            }
            g.act(UnitAction { verb: Verb::Hold as usize, ..Default::default() });
        }
        assert!(checked[0] && checked[1]);
    }
}

#[cfg(test)]
mod bb_tool_age {
    use super::*;
    /// "BB tool age": a Barracks picked in the Stone Age gives no order; from the Tool Age it does.
    #[test]
    #[ignore] // needs ~/AOE1/data2/empires.dat
    fn no_barracks_in_the_stone_age() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        HOOK_BB_TOOL.store(true, std::sync::atomic::Ordering::Relaxed);
        let bb = BUILD_BASE + BUILD_KINDS.iter().position(|&k| k == UnitKind::Barracks).unwrap();
        let off = N_VERBS + K + (1 + bb - BUILD_BASE) * CELLS;
        let mut g = Game::new(start(3, Some(&dat)), 3, Opponent::Policy);
        let p = side_player(0);
        let tc = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).unwrap().pos;
        g.w.fog.explore(aoe_core::fog::SightArea::Circle { player: p.0, x: tc.x as i32, y: tc.y as i32, r: 14 });
        g.w.player_mut(p).resources.wood = 1000.0;
        g.sides[0].belief.update(&g.w);
        let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
        let mut seen = Vec::new();
        for age in [aoe_core::Age::Stone, aoe_core::Age::Tool] {
            g.w.player_mut(p).age = age;
            g.sides[0].build_masks_at = None;
            loop {
                g.ask_reward();
                g.obs(&mut o, &mut m);
                let id = g.sides[g.cur].q.as_ref().unwrap().0;
                if g.cur == 0 && m[bb] && g.w.entity(id).is_some_and(|e| e.kind == UnitKind::Villager) {
                    let cell = (0..CELLS).find(|&c| m[off + c]).unwrap();
                    let n0 = g.sides[0].cmds.len();
                    let w = &g.w;
                    g.sides[0].answer(w, UnitAction { verb: bb, slot: 0, cell });
                    seen.push(g.sides[0].cmds[n0..].iter().any(|c| matches!(&c.1, Command::Build { kind: UnitKind::Barracks, .. })));
                    g.act(UnitAction { verb: Verb::Hold as usize, ..Default::default() });
                    break;
                }
                g.act(UnitAction { verb: Verb::Hold as usize, ..Default::default() });
                assert!(g.w.tick < 30 * 60, "Barracks never allowed");
            }
        }
        println!("Barracks ordered [stone, tool]: {seen:?}");
        assert_eq!(seen, vec![false, true]);
    }
}

#[cfg(test)]
mod first_berry {
    use super::*;
    /// "first berry": the first six villagers asked (the TC training more) go to the berry
    /// patch nearest home whatever the policy picked, spread over its bushes; the seventh
    /// is the policy's; each order is a legal action to imitate.
    #[test]
    #[ignore] // needs ~/AOE1/data2/empires.dat
    fn six_villagers_go_to_the_berries() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        IMITATE.store(true, std::sync::atomic::Ordering::Relaxed);
        HOOK_FIRST_BERRY.store(true, std::sync::atomic::Ordering::Relaxed);
        let mut g = Game::new(start(3, Some(&dat)), 3, Opponent::Policy);
        let p = side_player(0);
        let tc = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).unwrap().pos;
        let bush = g.w.entities.iter().filter(|e| e.kind == UnitKind::BerryBush).map(|e| e.pos).min_by(|a, b| a.distance(tc).total_cmp(&b.distance(tc))).unwrap();
        g.w.fog.explore(aoe_core::fog::SightArea::Circle { player: p.0, x: bush.x as i32, y: bush.y as i32, r: 8 });
        g.w.player_mut(p).resources.food = 1000.0;
        for k in 0..2 {
            let at = tc + Vec2::new(-6.0 - 3.0 * k as f32, -6.0);
            g.w.spawn_entity(p, UnitKind::House, at, 0, 1.0, (at.x as i32 - 1, at.y as i32 - 1));
        }
        g.sides[0].belief.update(&g.w);
        let tv = TRAIN_BASE + TRAIN_KINDS.iter().position(|&k| k == UnitKind::Villager).unwrap();
        let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
        let mut shown = 0;
        let mut crew_asked = 0;
        while g.w.tick < 30 * 150 {
            g.ask_reward();
            g.obs(&mut o, &mut m);
            if g.cur == 0 && g.sides[0].berry_crew.contains(&g.sides[0].q.as_ref().unwrap().0) {
                crew_asked += 1;
            }
            // The policy: train villagers, the villagers hold.
            let a = if m[tv] {
                UnitAction { verb: tv, ..Default::default() }
            } else {
                UnitAction { verb: Verb::Hold as usize, ..Default::default() }
            };
            g.act(a);
            for x in g.sides[0].shown.drain(..) {
                assert!(action_legal(&x.mask, &x.act), "illegal sample {:?}", x.act);
                shown += 1;
            }
        }
        let foraging: Vec<EntityId> = g
            .w
            .entities
            .iter()
            .filter(|e| e.owner == p && e.kind == UnitKind::Villager)
            .filter_map(|e| match &e.state {
                EntityState::Gather { target, kind: UnitKind::BerryBush, .. } => Some(*target),
                EntityState::ReturnResource { res_kind: Some(UnitKind::BerryBush), .. } => Some(EntityId(0)),
                _ => None,
            })
            .collect();
        let vils = g.w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).count();
        let mut bushes = foraging.clone();
        bushes.sort_unstable();
        bushes.dedup();
        println!("villagers {vils}, sent {}, foraging {} on {} bushes, imitated {shown}", g.sides[0].berry_sent.len(), foraging.len(), bushes.len());
        assert!(vils > FIRST_BERRY, "too few villagers trained to tell");
        assert_eq!(g.sides[0].berry_sent.len(), FIRST_BERRY);
        assert_eq!(foraging.len(), FIRST_BERRY);
        assert!(bushes.len() >= 3);
        assert_eq!(crew_asked, 0, "the crew was asked");
        assert!(shown >= FIRST_BERRY);
        // On till the patch is picked clean: the crew let go.
        let patch = g.sides[0].berry_patch.unwrap();
        while g.w.tick < 30 * 60 * 20 && !g.sides[0].berry_crew.is_empty() {
            g.ask_reward();
            g.obs(&mut o, &mut m);
            if g.cur == 0 && g.sides[0].berry_crew.contains(&g.sides[0].q.as_ref().unwrap().0) {
                crew_asked += 1;
            }
            g.act(UnitAction { verb: Verb::Hold as usize, ..Default::default() });
            g.sides[0].shown.clear();
        }
        let left: f32 = g.w.entities.iter().filter(|e| e.kind == UnitKind::BerryBush && e.pos.distance(patch) <= BERRY_PATCH).map(|e| e.resource_left).sum();
        println!("crew let go at {:.0} s, berries left in the patch {left:.0}, crew asked {crew_asked}", g.w.tick as f32 / 30.0);
        assert!(g.sides[0].berry_crew.is_empty());
        assert!(left <= 0.0);
        assert_eq!(crew_asked, 0);
    }
}

#[cfg(test)]
mod smart_be {
    use super::*;
    /// "smart BE": a House put anywhere by the policy goes 4 tiles from the Town Centre's
    /// edge (a farm and a lane), the spot imitated.
    #[test]
    #[ignore] // needs ~/AOE1/data2/empires.dat
    fn houses_go_a_farm_and_a_lane_from_the_tc() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        IMITATE.store(true, std::sync::atomic::Ordering::Relaxed);
        HOOK_SMART_BE.store(true, std::sync::atomic::Ordering::Relaxed);
        let bb = BUILD_BASE + BUILD_KINDS.iter().position(|&k| k == UnitKind::House).unwrap();
        let off = N_VERBS + K + (1 + bb - BUILD_BASE) * CELLS;
        for seed in [3u64, 4, 5] {
            let mut g = Game::new(start(seed, Some(&dat)), seed, Opponent::Policy);
            let p = side_player(0);
            let tc = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).unwrap().pos;
            g.w.fog.explore(aoe_core::fog::SightArea::Circle { player: p.0, x: tc.x as i32, y: tc.y as i32, r: 16 });
            g.w.player_mut(p).resources.wood = 1000.0;
            g.sides[0].belief.update(&g.w);
            let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
            let mut shown = Vec::new();
            let mut done = false;
            // Storage pits in the near ring: no House spot may come nearer for it.
            for (dx, dy) in [(5.0, 0.0), (-5.0, 0.0), (0.0, 5.0), (0.0, -5.0)] {
                let at = tc + Vec2::new(dx, dy);
                g.w.spawn_entity(p, UnitKind::StoragePit, at, 0, 1.0, (at.x as i32 - 1, at.y as i32 - 1));
            }
            g.sides[0].belief.update(&g.w);
            while g.w.tick < 30 * 10 {
                g.ask_reward();
                g.obs(&mut o, &mut m);
                let id = g.sides[g.cur].q.as_ref().unwrap().0;
                let a = if g.cur == 0 && !done && m[bb] && g.w.entity(id).is_some_and(|e| e.kind == UnitKind::Villager) {
                    done = true;
                    // The farthest cell from the TC it may build on.
                    let c = (0..CELLS).filter(|&c| m[off + c]).max_by(|&a, &b| cell_center(g.w.map.width, g.w.map.height, a).distance(tc).total_cmp(&cell_center(g.w.map.width, g.w.map.height, b).distance(tc))).unwrap();
                    UnitAction { verb: bb, slot: 0, cell: c }
                } else {
                    UnitAction { verb: Verb::Hold as usize, ..Default::default() }
                };
                g.act(a);
                shown.extend(g.sides[0].shown.drain(..));
            }
            let b = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::House && !e.is_completed()).map(|e| e.pos).expect("no House");
            let tl = |q: Vec2| ((q.x - 1.5).round() as i32, (q.y - 1.5).round() as i32);
            let tl2 = |q: Vec2| ((q.x - 1.0).round() as i32, (q.y - 1.0).round() as i32);
            let gap = footprint_gap(tl(tc), (3, 3), tl2(b), (2, 2));
            println!("seed {seed}: TC {tc:?}, House {b:?}, gap {gap} tiles; imitated {:?}", shown.iter().map(|x| verb_name(x.act.verb)).collect::<Vec<_>>());
            assert!((smart_be_gap()..=smart_be_gap() + 2).contains(&gap));
            assert!(shown.iter().any(|x| x.act.verb == bb && action_legal(&x.mask, &x.act)));
        }
    }
}

#[cfg(test)]
mod gazelle_probe {
    use super::*;
    /// Plays a saved game (`REPLAY`) round `AT` seconds: the villagers near live gazelles each
    /// second, and every order given to them.
    #[test]
    #[ignore]
    fn who_stands_by_the_gazelle() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        let rep: aoe_core::Replay = serde_json::from_str(&std::fs::read_to_string(std::env::var("REPLAY").unwrap()).unwrap()).unwrap();
        let at: f32 = std::env::var("AT").unwrap().parse().unwrap();
        let mut w = World::new(rep.config.clone(), Some(&dat));
        if let Some(s) = &rep.setup {
            w.apply_setup(s);
        }
        let mut next = 0;
        let (from, to) = (((at - 20.0) * 30.0) as u64, ((at + 15.0) * 30.0) as u64);
        let mut watch: HashSet<EntityId> = HashSet::new();
        while w.tick < to {
            let mut now = Vec::new();
            while next < rep.cmds.len() && rep.cmds[next].0 <= w.tick {
                let c = &rep.cmds[next];
                if w.tick >= from && demo_named(&c.2).iter().any(|u| watch.contains(u)) {
                    println!("    @{:.1}s P{} order {}", w.tick as f32 / 30.0, c.1 .0, format!("{:?}", c.2).chars().take(120).collect::<String>());
                }
                now.push((c.1, c.2.clone()));
                next += 1;
            }
            w.step(&now);
            if w.tick >= from && w.tick % 30 == 0 {
                let gz: Vec<&Entity> = w.entities.iter().filter(|e| e.kind == UnitKind::Gazelle && e.hp > 0.0 && !e.is_carcass).collect();
                println!("t {:.0}s ({}:{:02})", w.tick as f32 / 30.0, w.tick / 1800, (w.tick / 30) % 60);
                for u in w.entities.iter().filter(|u| u.kind == UnitKind::Villager && gz.iter().any(|g| g.pos.distance(u.pos) < 6.0)) {
                    watch.insert(u.id);
                    let g = gz.iter().min_by(|a, b| a.pos.distance(u.pos).total_cmp(&b.pos.distance(u.pos))).unwrap();
                    let tc = w.entities.iter().filter(|e| e.owner == u.owner && matches!(e.kind, UnitKind::TownCenter | UnitKind::StoragePit) && e.is_completed()).map(|e| e.pos.distance(g.pos)).fold(f32::MAX, f32::min);
                    let st: String = format!("{:?}", u.state).chars().take(70).collect();
                    println!("  P{} {:?} at {:.1},{:.1} {st} | gazelle {:?} at {:.1},{:.1} d {:.1} hp {:.0} home {:.1}", u.owner.0, u.id, u.pos.x, u.pos.y, g.id, g.pos.x, g.pos.y, g.pos.distance(u.pos), g.hp, tc);
                }
            }
        }
    }
}

#[cfg(test)]
mod short_move_probe {
    use super::*;
    /// Does a villager move 0.9 tiles within its own tile, or across a tile edge?
    #[test]
    #[ignore]
    fn short_moves() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        let rep: aoe_core::Replay = serde_json::from_str(&std::fs::read_to_string(std::env::var("REPLAY").unwrap()).unwrap()).unwrap();
        let mut w = World::new(rep.config.clone(), Some(&dat));
        if let Some(s) = &rep.setup {
            w.apply_setup(s);
        }
        let mut next = 0;
        while w.tick < 30 * 575 {
            let mut now = Vec::new();
            while next < rep.cmds.len() && rep.cmds[next].0 <= w.tick {
                now.push((rep.cmds[next].1, rep.cmds[next].2.clone()));
                next += 1;
            }
            w.step(&now);
        }
        let v = EntityId(3761);
        let e = w.entity(v).unwrap();
        println!("at {:?} state {:?} owner {:?}", e.pos, e.state, e.owner);
        for y in 106..=112 {
            let row: String = (94..=101).map(|x| if !w.map.is_walkable(x, y) { '#' } else if w.entities.iter().any(|o| o.id != v && o.pos.x.floor() as i32 == x && o.pos.y.floor() as i32 == y && !o.kind.is_building()) { 'o' } else { '.' }).collect();
            println!("  y{y} {row}");
        }
        for (dx, dy) in [(0.0, 0.89), (0.0, 1.5), (0.6, 0.0), (0.0, -1.0)] {
            let mut w2 = w.clone();
            let p0 = w2.entity(v).unwrap().pos;
            let target = p0 + Vec2::new(dx, dy);
            let owner = w2.entity(v).unwrap().owner;
            w2.step(&[(owner, Command::Move { units: vec![v], target })]);
            for _ in 0..30 {
                w2.step(&[]);
            }
            let e = w2.entity(v).unwrap();
            println!("move to {target:?}: after 1 s at {:?} ({:.2} moved) {:?}", e.pos, e.pos.distance(p0), e.state);
        }
    }
}

#[cfg(test)]
mod idle_probe {
    use super::*;
    /// Plays a saved game (`REPLAY`) round `AT` seconds: idle villagers every 2 s (how long
    /// idle, berries near) and every order given to them.
    #[test]
    #[ignore]
    fn who_stands_idle() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        let rep: aoe_core::Replay = serde_json::from_str(&std::fs::read_to_string(std::env::var("REPLAY").unwrap()).unwrap()).unwrap();
        let at: f32 = std::env::var("AT").unwrap().parse().unwrap();
        let mut w = World::new(rep.config.clone(), Some(&dat));
        if let Some(s) = &rep.setup {
            w.apply_setup(s);
        }
        let mut next = 0;
        let (from, to) = (((at - 40.0) * 30.0) as u64, ((at + 20.0) * 30.0) as u64);
        let mut idle_since: HashMap<EntityId, u64> = HashMap::new();
        let mut last_order: HashMap<EntityId, (u64, String)> = HashMap::new();
        let mut bushes0: Vec<Vec2> = Vec::new();
        while w.tick < to.min(rep.ticks) {
            let mut now = Vec::new();
            while next < rep.cmds.len() && rep.cmds[next].0 <= w.tick {
                let c = &rep.cmds[next];
                for u in demo_named(&c.2) {
                    last_order.insert(u, (c.0, format!("{:?}", c.2).chars().take(100).collect()));
                    if w.tick >= from && idle_since.get(&u).is_some_and(|&t| w.tick - t > 150) {
                        println!("    @{:.1}s order to idle {:?}: {}", w.tick as f32 / 30.0, u, format!("{:?}", c.2).chars().take(100).collect::<String>());
                    }
                }
                now.push((c.1, c.2.clone()));
                next += 1;
            }
            w.step(&now);
            for e in w.entities.iter().filter(|e| e.kind == UnitKind::Villager) {
                if matches!(e.state, EntityState::Idle) || (matches!(e.state, EntityState::Gather { .. }) && e.gather_phase == aoe_core::GatherPhase::Searching) {
                    idle_since.entry(e.id).or_insert(w.tick);
                } else {
                    idle_since.remove(&e.id);
                }
            }
            if w.tick == 30 {
                bushes0 = w.entities.iter().filter(|b| b.kind == UnitKind::BerryBush).map(|b| b.pos).collect();
            }
            if w.tick >= from && w.tick % 60 == 0 {
                println!("t {:.0}s ({}:{:02})", w.tick as f32 / 30.0, w.tick / 1800, (w.tick / 30) % 60);
                for e in w.entities.iter().filter(|e| e.kind == UnitKind::Villager && bushes0.iter().any(|b| b.distance(e.pos) < 5.0)) {
                    let st: String = format!("{:?}", e.state).chars().take(80).collect();
                    let left = match &e.state { EntityState::Gather { target, .. } => w.entity(*target).map_or("gone".to_string(), |t| format!("{:?} left {:.0}", t.kind, t.resource_left)), _ => String::new() };
                    let o = last_order.get(&e.id).map(|(t, s)| format!("{:.0}s ago: {s}", (w.tick - t) as f32 / 30.0)).unwrap_or_default();
                    println!("  near berries P{} {:?} at {:.1},{:.1} {st} phase {:?} [{left}] carry {:.0} vel {:.2} | {o}", e.owner.0, e.id, e.pos.x, e.pos.y, e.gather_phase, e.carry_amount, e.vel.length());
                }
                for (id, t) in idle_since.iter().filter(|(_, t)| w.tick - **t >= 90) {
                    let e = w.entity(*id).unwrap();
                    let bush = w.entities.iter().filter(|b| b.kind == UnitKind::BerryBush && b.resource_left > 0.0).map(|b| b.pos.distance(e.pos)).fold(f32::MAX, f32::min);
                    let o = last_order.get(id).map(|(t, s)| format!("{:.0}s ago: {s}", (w.tick - t) as f32 / 30.0)).unwrap_or_default();
                    println!("  P{} {:?} at {:.1},{:.1} idle {:.0}s state {} carry {:.0} nearest berry {:.1} | last order {o}", e.owner.0, id, e.pos.x, e.pos.y, (w.tick - t) as f32 / 30.0, format!("{:?}", e.state).chars().take(40).collect::<String>(), e.carry_amount, bush);
                }
            }
        }
    }
}

#[cfg(test)]
mod force_bs {
    use super::*;
    /// "force BS": not while the houses are nearly full; with room and the wood, a Storage Pit
    /// goes up by the forest at once, its builder let go after, the order imitated.
    #[test]
    #[ignore] // needs ~/AOE1/data2/empires.dat
    fn a_pit_goes_up_by_the_forest_when_there_is_room() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        IMITATE.store(true, std::sync::atomic::Ordering::Relaxed);
        HOOK_FORCE_BS.store(true, std::sync::atomic::Ordering::Relaxed);
        let mut g = Game::new(start(3, Some(&dat)), 3, Opponent::Policy);
        let p = side_player(0);
        let tc = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).unwrap().pos;
        g.w.fog.explore(aoe_core::fog::SightArea::Circle { player: p.0, x: tc.x as i32, y: tc.y as i32, r: 22 });
        g.w.player_mut(p).resources.wood = 1000.0;
        g.sides[0].belief.update(&g.w);
        let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
        let pit = |g: &Game| g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::StoragePit).map(|e| e.pos);
        let run = |g: &mut Game, o: &mut Vec<f32>, m: &mut Vec<bool>, secs: u64, shown: &mut usize| {
            let end = g.w.tick + secs * 30;
            while g.w.tick < end {
                g.ask_reward();
                g.obs(o, m);
                let a = if m[Verb::Keep as usize] { Verb::Keep } else { Verb::Hold };
                g.act(UnitAction { verb: a as usize, ..Default::default() });
                *shown += g.sides[0].shown.drain(..).filter(|x| action_legal(&x.mask, &x.act)).count();
            }
        };
        let mut shown = 0;
        // The TC houses 4 and 3 live: room for 1, not more than 2.
        run(&mut g, &mut o, &mut m, 5, &mut shown);
        assert!(pit(&g).is_none(), "a pit with the houses nearly full");
        for k in 0..2 {
            let at = tc + Vec2::new(-6.0 - 3.0 * k as f32, -6.0);
            g.w.spawn_entity(p, UnitKind::House, at, 0, 1.0, (at.x as i32 - 1, at.y as i32 - 1));
        }
        run(&mut g, &mut o, &mut m, 60, &mut shown);
        let bs = pit(&g).expect("no Storage Pit");
        let trees = g.w.entities.iter().filter(|e| e.kind == UnitKind::Tree && e.pos.distance(bs) <= FOREST_COUNT).count();
        let done = g.w.entities.iter().any(|e| e.owner == p && e.kind == UnitKind::StoragePit && e.is_completed());
        println!("pit at {bs:?} with {trees} trees near, built {done}, job {:?}, imitated {shown}", g.sides[0].bs_job.map(|j| j.v));
        assert!(trees >= 5);
        assert!(done);
        assert!(g.sides[0].bs_job.is_none(), "the builder kept");
        assert_eq!(g.w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::StoragePit).count(), 1, "more than the first pit forced");
        assert!(shown >= 1);
    }
}

#[cfg(test)]
mod scout_first_bg {
    use super::*;
    /// "scout first BG": the villagers fan out, a berry patch is found, a Granary goes up by it
    /// and the scouts are let go; none is asked while it scouts.
    #[test]
    #[ignore] // needs ~/AOE1/data2/empires.dat
    fn fan_out_find_berries_build_a_granary() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        IMITATE.store(true, std::sync::atomic::Ordering::Relaxed);
        HOOK_SCOUT_BG.store(true, std::sync::atomic::Ordering::Relaxed);
        let mut built = 0;
        for seed in [3u64, 4, 5] {
            let mut g = Game::new(start(seed, Some(&dat)), seed, Opponent::Policy);
            let p = side_player(0);
            let tc = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).unwrap().pos;
            let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
            let (mut shown, mut asked_scout, mut found_at, mut spread) = (0, 0, None, 0.0f32);
            let granary = |g: &Game| g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::Granary).map(|e| (e.pos, e.is_completed()));
            while g.w.tick < 30 * 150 && !granary(&g).is_some_and(|x| x.1) {
                g.ask_reward();
                g.obs(&mut o, &mut m);
                if g.cur == 0 && g.sides[0].sbg.iter().any(|x| x.unit == g.sides[0].q.as_ref().unwrap().0) {
                    asked_scout += 1;
                }
                let a = if m[Verb::Keep as usize] { Verb::Keep } else { Verb::Hold };
                g.act(UnitAction { verb: a as usize, ..Default::default() });
                shown += g.sides[0].shown.drain(..).filter(|x| action_legal(&x.mask, &x.act)).count();
                // How far apart the scouts got (the widest angle between two, seen from the TC).
                let dirs: Vec<f32> = g.sides[0].sbg.iter().filter_map(|x| g.w.entity(x.unit)).filter(|e| e.pos.distance(tc) > 4.0).map(|e| (e.pos - tc).y.atan2((e.pos - tc).x)).collect();
                for a in &dirs {
                    for b in &dirs {
                        let d = (a - b + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
                        spread = spread.max(d.abs());
                    }
                }
                if found_at.is_none() && g.sides[0].sbg_over {
                    found_at = Some(g.w.tick / 30);
                }
            }
            let gr = granary(&g);
            let near = gr.map(|(gp, _)| g.w.entities.iter().filter(|e| e.kind == UnitKind::BerryBush).map(|e| e.pos.distance(gp)).fold(f32::MAX, f32::min));
            println!("seed {seed}: scouts spread {:.0}°, patch found at {found_at:?} s, granary {gr:?} {near:?} tiles from a bush at {} s, scouts asked {asked_scout}, imitated {shown}, still scouting {}", spread.to_degrees(), g.w.tick / 30, g.sides[0].sbg.len());
            assert_eq!(asked_scout, 0);
            assert!(g.sides[0].sbg.is_empty());
            if gr.is_some_and(|x| x.1) && near.is_some_and(|d| d <= BG_REACH as f32 + 2.5) {
                built += 1;
            }
        }
        assert!(built >= 2);
    }
}

#[cfg(test)]
mod force_houses {
    use super::*;
    /// "force 3 BE first two age": with the wood there, three houses go up in the Stone Age (the first two ages), one
    /// at a time, and no more.
    #[test]
    #[ignore] // needs ~/AOE1/data2/empires.dat
    fn three_houses_in_the_stone_age() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        IMITATE.store(true, std::sync::atomic::Ordering::Relaxed);
        HOOK_FORCE_HOUSES.store(true, std::sync::atomic::Ordering::Relaxed);
        let mut g = Game::new(start(3, Some(&dat)), 3, Opponent::Policy);
        let p = side_player(0);
        let tc = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).unwrap().pos;
        g.w.fog.explore(aoe_core::fog::SightArea::Circle { player: p.0, x: tc.x as i32, y: tc.y as i32, r: 14 });
        g.w.player_mut(p).resources.wood = 1000.0;
        g.sides[0].belief.update(&g.w);
        let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
        let (mut shown, mut most_up) = (0, 0);
        let houses = |g: &Game| g.w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::House).map(|e| e.is_completed()).collect::<Vec<_>>();
        while g.w.tick < 30 * 180 {
            g.ask_reward();
            g.obs(&mut o, &mut m);
            // The policy wants houses whenever it may (its own and the house script).
            let bh = BUILD_BASE + BUILD_KINDS.iter().position(|&k| k == UnitKind::House).unwrap();
            let off = N_VERBS + K + (1 + bh - BUILD_BASE) * CELLS;
            let a = if g.cur == 0 && m[bh] && let Some(c) = (0..CELLS).find(|&c| m[off + c]) {
                UnitAction { verb: bh, slot: 0, cell: c }
            } else if g.cur == 0 && m[HOUSE] {
                UnitAction { verb: HOUSE, ..Default::default() }
            } else if m[Verb::Keep as usize] {
                UnitAction { verb: Verb::Keep as usize, ..Default::default() }
            } else {
                UnitAction { verb: Verb::Hold as usize, ..Default::default() }
            };
            g.act(a);
            shown += g.sides[0].shown.drain(..).filter(|x| action_legal(&x.mask, &x.act)).count();
            most_up = most_up.max(houses(&g).iter().filter(|c| !**c).count());
        }
        let h = houses(&g);
        println!("houses {h:?}, at most {most_up} going up at once, job {:?}, imitated {shown}", g.sides[0].house_job.map(|j| j.v));
        assert_eq!(h.len(), FORCE_HOUSES);
        assert!(h.iter().all(|c| *c));
        assert!(most_up >= 1);
        assert!(g.sides[0].house_job.is_none());
        assert!(shown >= 1);
    }
}

#[cfg(test)]
mod bg2_after_bs {
    use super::*;
    /// "BG2 after BS": with one Granary and no Storage Pit a Granary build gives no order;
    /// once a pit stands it does.
    #[test]
    #[ignore] // needs ~/AOE1/data2/empires.dat
    fn no_second_granary_before_a_pit() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
        let dat = aoe_assets::DatFile::load_file(&path).unwrap();
        HOOK_BG2_AFTER_BS.store(true, std::sync::atomic::Ordering::Relaxed);
        let bg = BUILD_BASE + BUILD_KINDS.iter().position(|&k| k == UnitKind::Granary).unwrap();
        let off = N_VERBS + K + (1 + bg - BUILD_BASE) * CELLS;
        let mut g = Game::new(start(3, Some(&dat)), 3, Opponent::Policy);
        let p = side_player(0);
        let tc = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).unwrap().pos;
        g.w.fog.explore(aoe_core::fog::SightArea::Circle { player: p.0, x: tc.x as i32, y: tc.y as i32, r: 16 });
        g.w.player_mut(p).resources.wood = 1000.0;
        let at = tc + Vec2::new(-6.0, 5.0);
        g.w.spawn_entity(p, UnitKind::Granary, at, 0, 1.0, (at.x as i32 - 1, at.y as i32 - 1));
        g.sides[0].belief.update(&g.w);
        let (mut o, mut m) = (vec![0.0; OBS], vec![false; MASK]);
        let mut seen = Vec::new();
        for pit in [false, true] {
            if pit {
                let at = tc + Vec2::new(6.0, -6.0);
                g.w.spawn_entity(p, UnitKind::StoragePit, at, 0, 1.0, (at.x as i32 - 1, at.y as i32 - 1));
                g.sides[0].belief.update(&g.w);
                g.sides[0].build_masks_at = None;
            }
            loop {
                g.ask_reward();
                g.obs(&mut o, &mut m);
                let id = g.sides[g.cur].q.as_ref().unwrap().0;
                if g.cur == 0 && m[bg] && g.w.entity(id).is_some_and(|e| e.kind == UnitKind::Villager) {
                    let cell = (0..CELLS).find(|&c| m[off + c]).unwrap();
                    let n0 = g.sides[0].cmds.len();
                    let w = &g.w;
                    g.sides[0].answer(w, UnitAction { verb: bg, slot: 0, cell });
                    seen.push(g.sides[0].cmds[n0..].iter().any(|c| matches!(&c.1, Command::Build { kind: UnitKind::Granary, .. })));
                    g.act(UnitAction { verb: Verb::Hold as usize, ..Default::default() });
                    break;
                }
                g.act(UnitAction { verb: Verb::Hold as usize, ..Default::default() });
                assert!(g.w.tick < 30 * 60, "Granary never allowed");
            }
        }
        println!("second Granary ordered [no pit, pit]: {seen:?}");
        assert_eq!(seen, vec![false, true]);
    }
}
