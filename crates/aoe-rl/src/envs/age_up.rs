//! RL `LênĐời2`, v2 (spatial CNN + factored verb/cell actions):
//! - RL assigns free villagers (`Wait`, `Wood`, `Berries`, `Gazelle`, `Scout`, `BuildBS`, `BuildBG`)
//!   AND decides when/where on the `16×16` coarse grid to build Storage Pits (`BuildBS`) and
//!   Granaries (`BuildBG`) — including whether a 2nd berry cluster is worth 120 wood.
//! - The lower-level skills handle execution (TC, houses, gazelle pushing, 1+4 elephant luring,
//!   resource drop-off / pathing, clicking the age).
//!
//! Default map is locked to [`MapType::HillCountry`] (zero water); override with `AGE_MAP`.

use crate::rng::Rng;
pub use crate::skills::age::{
    AgeUp, GRID, GRID_C, GRID_CELLS, GRID_OBS, MASK_LEN, N_VERBS, SCALAR_OBS, SpatialAction, Verb, cell_center,
};
use crate::skills::{Belief, Cmds, Ctx, EmitStats, P1, Skill, Status};
use crate::spatial_ppo::{SpatialPpo, SpatialRollout};
use crate::stream::{DecisionInfo, StreamHub};
use crate::vecenv::Episode;
use aoe_core::{CivChoice, CivId, EntityId, MapSize, MapType, World};
use aoe_env::scenario::two_side_config;
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const OBS: usize = SCALAR_OBS + GRID_OBS;
pub const ACT: usize = N_VERBS;

/// A villager left free is asked again after this many frames (2 s).
const ASK_AGAIN: u64 = 60;
/// Periodic build check while all villagers are busy and wood >= 120 (10 s).
const BUILD_ASK_INTERVAL: u64 = 300;
/// Seconds past the script's time an episode may run.
pub const SLACK: f32 = 180.0;
/// Food needed to click Tool Age; a game that never clicks loses `FOOD_GOAL / FOOD_PER_UNIT`
/// minutes on top of its time (food left at the click is not scored: clicking at 500 is best).
pub const FOOD_GOAL: f32 = 500.0;
pub const FOOD_PER_UNIT: f32 = 300.0;
/// Shaping: minutes per resource gathered.
pub const SHAPE: f32 = 1.0 / 400.0;
/// Shaping for the first Granary (minutes, part of Φ so it is paid back at the end): `+BG_SHAPE`
/// within `BG_NEAR` tiles of the nearest known berry bush, 0 at `BG_NEAR + BG_SPAN`,
/// `-BG_SHAPE` at `BG_NEAR + 2 * BG_SPAN` or more; 0 when no bush is known (a Granary still
/// counts towards Tool Age).
pub const BG_SHAPE: f32 = 0.2;
pub const BG_NEAR: f32 = 4.0;
pub const BG_SPAN: f32 = 3.0;
/// Hard cap without a base (30 game minutes, as `bench_age`).
const MAX_FRAMES: u64 = 30 * 60 * 30;

/// The `bench_age` start for map `seed` (default: `HillCountry`, no water).
pub fn start(seed: u64, dat: Option<&aoe_assets::DatFile>) -> World {
    let size = if seed % 2 == 0 { MapSize::Tiny } else { MapSize::Small };
    let mut cfg = two_side_config(size, 1, 1, seed);
    cfg.map_type = match std::env::var("AGE_MAP").as_deref() {
        Ok("highland") => MapType::Highland,
        Ok("mix") => [MapType::HillCountry, MapType::Highland][(seed / 2 % 2) as usize],
        _ => MapType::HillCountry,
    };
    for s in &mut cfg.players {
        s.civ = CivChoice::Fixed(CivId::Shang);
    }
    World::new(cfg, dat)
}

/// One game.
pub struct Game {
    pub w: World,
    pub belief: Belief,
    pub emit_stats: EmitStats,
    pub sk: AgeUp,
    cmds: Cmds,
    pub seed: u64,
    pub n: usize,
    /// Free villagers still to be given a job this frame.
    pending: Vec<EntityId>,
    /// Gatherers that just dropped off, to be asked whether to keep their job.
    reask: Vec<EntityId>,
    /// True while the current question is about `reask[0]`.
    asking_reask: bool,
    /// Last seen carry per gatherer (drop-off = carry goes from > 0 to 0).
    carry_last: HashMap<EntityId, f32>,
    /// True when the pending decision asks only whether/where to place BS/BG (no free villagers).
    build_only: bool,
    last_build_ask: u64,
    prev_afford_120: bool,
    asked: HashMap<EntityId, u64>,
    /// The script's time on this map and `n` (seconds), if known.
    pub base: Option<f32>,
    /// Seconds to Tool Age when done (None: stopped).
    pub tool: Option<f32>,
    /// Food at Tool Age.
    pub food: f32,
    /// Idle villager-frames.
    pub idle: u64,
    /// Steps asked (choices made).
    pub steps: u32,
    pending_mask: [bool; MASK_LEN],
    mask_valid: bool,
    /// Tick and potential at the last step (shaping).
    last_tick: u64,
    last_phi: f32,
    /// Φ term set once when the first own Granary (foundation included) appears.
    bg_term: Option<f32>,
    pub done: bool,
    stream: Option<Arc<StreamHub>>,
    stream_env: usize,
    game_id: u64,
    log_sent: usize,
    last_decision: Option<DecisionInfo>,
    /// Off by default: when set, villager deaths are logged in `deaths` (checked every 10 frames).
    pub track_deaths: bool,
    /// (seconds, job then, wild animal within 4 tiles then) per villager death.
    pub deaths: Vec<(f32, &'static str, Option<aoe_core::UnitKind>)>,
    vil_last: HashMap<EntityId, (glam::Vec2, &'static str)>,
}

impl Game {
    pub fn new(seed: u64, n: usize, base: Option<f32>, dat: Option<&aoe_assets::DatFile>) -> Self {
        Self::from_world(start(seed, dat), seed, n, base)
    }

    pub fn from_world(w: World, seed: u64, n: usize, base: Option<f32>) -> Self {
        let belief = Belief::new(&w, P1);
        let mut sk = AgeUp::new(&belief, n);
        sk.external = true;
        let mut g = Game {
            w,
            belief,
            emit_stats: EmitStats::default(),
            sk,
            cmds: Vec::new(),
            seed,
            n,
            pending: Vec::new(),
            reask: Vec::new(),
            asking_reask: false,
            carry_last: HashMap::new(),
            build_only: false,
            last_build_ask: 0,
            prev_afford_120: false,
            asked: HashMap::new(),
            base,
            tool: None,
            food: 0.0,
            idle: 0,
            steps: 0,
            pending_mask: [false; MASK_LEN],
            mask_valid: false,
            last_tick: 0,
            last_phi: 0.0,
            bg_term: None,
            done: false,
            stream: None,
            stream_env: 0,
            game_id: 0,
            log_sent: 0,
            last_decision: None,
            track_deaths: false,
            deaths: Vec::new(),
            vil_last: HashMap::new(),
        };
        g.run();
        // Step 0 measures only time and ΔΦ after the first question, matching `script_run`.
        g.last_tick = g.w.tick;
        g.last_phi = g.phi();
        g
    }

    /// Streams this game as env `env` of the live page.
    pub fn attach_stream(&mut self, hub: Arc<StreamHub>, env: usize, game_id: u64) {
        self.stream_env = env;
        self.game_id = game_id;
        self.log_sent = 0;
        self.last_decision = None;
        hub.push_meta(env, game_id, self.seed, self.n, self.base, &self.w);
        if hub.has_clients() {
            hub.push_frame(env, game_id, &self.w, &self.sk, 0, None, true);
            self.log_sent = self.sk.log.len();
        }
        self.stream = Some(hub);
    }

    pub fn pending_script_pick(&self) -> Option<SpatialAction> {
        (!self.done && (self.asking_reask || self.build_only || !self.pending.is_empty())).then(|| self.script_pick())
    }

    pub fn set_decision(&mut self, d: DecisionInfo) {
        self.last_decision = Some(d);
    }

    /// Records the policy's chosen decision onto `last_decision` when a stream viewer is attached.
    pub fn record_decision(&mut self, a: SpatialAction, val: f32, verb_probs: &[f32]) {
        if !self.stream.as_ref().is_some_and(|h| h.has_clients()) {
            return;
        }
        let script = self.pending_script_pick().map(|s| s.verb);
        let t = (self.w.tick / 30) as u32;
        let cell = Verb::from_index(a.verb)
            .is_spatial()
            .then(|| cell_center(self.w.map.width, self.w.map.height, a.cell))
            .map(|p| (p.x, p.y));
        let mask = if self.mask_valid { self.pending_mask[..N_VERBS].to_vec() } else { self.cur_mask()[..N_VERBS].to_vec() };
        self.set_decision(DecisionInfo {
            t,
            act: a.verb,
            cell,
            script,
            val,
            probs: verb_probs.to_vec(),
            mask,
        });
    }

    fn cap(&self) -> u64 {
        self.base.map_or(MAX_FRAMES, |b| ((b + SLACK) * 30.0) as u64)
    }

    fn has_decision(m: &[bool]) -> bool {
        let nv = m[..N_VERBS].iter().filter(|&&b| b).count();
        if nv > 1 {
            return true;
        }
        if m[Verb::BuildBS as usize] {
            return m[N_VERBS..N_VERBS + GRID_CELLS].iter().filter(|&&b| b).count() > 1;
        }
        if m[Verb::BuildBG as usize] {
            return m[N_VERBS + GRID_CELLS..MASK_LEN].iter().filter(|&&b| b).count() > 1;
        }
        false
    }

    fn single_auto_action(m: &[bool]) -> Option<SpatialAction> {
        let j = (0..N_VERBS).find(|&k| m[k])?;
        if j == Verb::Wait as usize {
            return None;
        }
        let cell = if j == Verb::BuildBS as usize {
            m[N_VERBS..N_VERBS + GRID_CELLS].iter().position(|&b| b).unwrap_or(0)
        } else if j == Verb::BuildBG as usize {
            m[N_VERBS + GRID_CELLS..MASK_LEN].iter().position(|&b| b).unwrap_or(0)
        } else {
            0
        };
        Some(SpatialAction { verb: j, cell })
    }

    /// The mask of the current question.
    fn cur_mask(&self) -> [bool; MASK_LEN] {
        match self.sk.ask_job.filter(|_| self.asking_reask) {
            Some(job) => self.sk.reask_mask(&self.w, &self.belief, job),
            None => self.sk.full_mask(&self.w, &self.belief, self.build_only),
        }
    }

    /// Queues gatherers whose carry just went from > 0 to 0 (a drop-off).
    fn note_dropoffs(&mut self) {
        let gs = self.sk.gatherers();
        self.carry_last.retain(|v, _| gs.contains(v));
        for v in gs {
            let now = self.w.entity(v).map_or(0.0, |e| e.carry_amount);
            let last = self.carry_last.insert(v, now).unwrap_or(0.0);
            if last > 0.0 && now <= 0.0 && !self.reask.contains(&v) {
                self.reask.push(v);
            }
        }
    }

    /// Runs the world until a decision is needed (free villager, re-ask after a drop-off, or
    /// build check) or the game ends.
    fn run(&mut self) {
        loop {
            self.mask_valid = false;
            self.asking_reask = false;
            self.sk.ask_job = None;
            self.pending.retain(|&v| self.sk.free.contains(&v) && self.w.entity(v).is_some());
            while !self.pending.is_empty() {
                let m = self.sk.full_mask(&self.w, &self.belief, false);
                if Self::has_decision(&m) {
                    self.build_only = false;
                    self.pending_mask = m;
                    self.mask_valid = true;
                    return;
                }
                let v = self.pending.remove(0);
                if let Some(a) = Self::single_auto_action(&m) {
                    self.give(Some(v), a);
                } else {
                    self.asked.insert(v, self.w.tick);
                }
            }
            if self.build_only {
                let m = self.sk.full_mask(&self.w, &self.belief, true);
                if m[Verb::BuildBS as usize] || m[Verb::BuildBG as usize] {
                    self.pending_mask = m;
                    self.mask_valid = true;
                    return;
                }
                self.build_only = false;
            }
            while let Some(&v) = self.reask.first() {
                let job = self.sk.job_of(v);
                if !matches!(job, "wood" | "berries") || self.w.entity(v).is_none() {
                    self.reask.remove(0);
                    continue;
                }
                let m = self.sk.reask_mask(&self.w, &self.belief, job);
                if Self::has_decision(&m) {
                    self.asking_reask = true;
                    self.sk.ask_job = Some(job);
                    self.pending_mask = m;
                    self.mask_valid = true;
                    return;
                }
                self.reask.remove(0);
            }

            let now = std::mem::take(&mut self.cmds);
            self.w.step(&now);
            self.belief.update(&self.w);
            let mut ctx = Ctx::new(&mut self.w, P1, &mut self.cmds, &mut self.emit_stats);
            let st = self.sk.step(&mut ctx, &self.belief);
            if self.bg_term.is_none() {
                self.bg_term = self.first_granary_term();
            }
            if self.w.tick % 10 == 0 {
                self.note_dropoffs();
            }
            // Free villagers (no job, or Wait) are idle.
            self.idle += self.sk.free.len() as u64;
            if self.track_deaths && self.w.tick % 10 == 0 {
                self.check_deaths();
            }
            if let Some(c) = self.sk.clicked_at {
                // The game ends at the click: Tool Age time = click + research time (the TC
                // researches without a break), food = stock at the click.
                let research = self.w.age_advance_cost(P1).map_or(0.0, |(_, s)| s);
                self.tool = Some(c as f32 / 30.0 + research);
                self.food = self.belief.resources_stock.food;
                self.done = true;
            } else if st == Status::Done {
                self.tool = self.sk.tool_at.map(|t| t as f32 / 30.0);
                self.food = self.belief.resources_stock.food;
                self.done = true;
            } else if st == Status::Failed || st == Status::Cancelled || self.w.tick >= self.cap() {
                self.done = true;
            }
            if let Some(hub) = &self.stream
                && hub.has_clients()
                && (self.w.tick % 30 == 0 || self.done)
            {
                // The fog map every 5 game seconds (the page keeps the last one).
                let fog = self.done || self.w.tick % 150 == 0;
                hub.push_frame(self.stream_env, self.game_id, &self.w, &self.sk, self.log_sent, self.last_decision.as_ref(), fog);
                self.log_sent = self.sk.log.len();
            }
            if self.done {
                return;
            }

            let t = self.w.tick;
            let afford_120 = self.sk.available_wood(&self.w, &self.belief) >= 120.0;
            let ready: Vec<EntityId> = self
                .sk
                .free
                .iter()
                .copied()
                .filter(|v| self.asked.get(v).is_none_or(|&a| t >= a + ASK_AGAIN))
                .collect();
            if !ready.is_empty() {
                let m = self.sk.full_mask(&self.w, &self.belief, false);
                if Self::has_decision(&m) {
                    self.pending = ready;
                    self.build_only = false;
                    self.prev_afford_120 = afford_120;
                    self.pending_mask = m;
                    self.mask_valid = true;
                    return;
                } else if let Some(a) = Self::single_auto_action(&m) {
                    // Single non-Wait job allowed: apply one at a time cleanly without asking.
                    self.give(Some(ready[0]), a);
                }
            } else if afford_120 && (!self.prev_afford_120 || t >= self.last_build_ask + BUILD_ASK_INTERVAL) {
                let m = self.sk.full_mask(&self.w, &self.belief, true);
                if m[Verb::BuildBS as usize] || m[Verb::BuildBG as usize] {
                    self.build_only = true;
                    self.last_build_ask = t;
                    self.prev_afford_120 = afford_120;
                    self.pending_mask = m;
                    self.mask_valid = true;
                    return;
                }
            }
            self.prev_afford_120 = afford_120;
        }
    }

    fn check_deaths(&mut self) {
        use aoe_core::UnitKind;
        let alive: HashMap<EntityId, (glam::Vec2, &'static str)> = self
            .w
            .entities
            .iter()
            .filter(|e| e.owner == P1 && e.kind == UnitKind::Villager && !e.is_dying() && e.hp > 0.0)
            .map(|e| {
                let job = self.sk.job_of(e.id);
                let job = match (job, self.sk.elephant_hunt()) {
                    ("elephant", Some(h)) => match (h.lurer == e.id, h.phase_name()) {
                        (true, "throw") => "lurer/throw",
                        (true, "lead") => "lurer/lead",
                        (true, _) => "lurer/hunt",
                        (false, "throw") => "butcher/throw",
                        (false, "lead") => "butcher/lead",
                        (false, _) => "butcher/hunt",
                    },
                    (j, _) => j,
                };
                (e.id, (e.pos, job))
            })
            .collect();
        let t = self.w.tick as f32 / 30.0;
        for (id, &(pos, job)) in &self.vil_last {
            if !alive.contains_key(id) {
                let near = self
                    .w
                    .entities
                    .iter()
                    .filter(|e| matches!(e.kind, UnitKind::Elephant | UnitKind::Lion) && !e.is_carcass && e.pos.distance(pos) < 4.0)
                    .map(|e| e.kind)
                    .next();
                self.deaths.push((t, job, near));
            }
        }
        self.vil_last = alive;
    }

    /// Answer to a re-ask of gatherer `v`: keep its job, or leave it for the chosen one.
    fn give_reask(&mut self, v: EntityId, a: SpatialAction) {
        self.mask_valid = false;
        self.asked.insert(v, self.w.tick);
        let verb = Verb::from_index(a.verb);
        if verb == Verb::Keep {
            return;
        }
        if !verb.is_spatial() {
            self.sk.release_gatherer(v);
        }
        self.sk.apply_action(&self.w, &self.belief, Some(v), a, " (re-ask)");
        // A job that could not start leaves the villager free, never orphaned.
        if self.sk.job_of(v) == "free" && !self.sk.free.contains(&v) {
            self.sk.free.push(v);
        }
    }

    fn give(&mut self, v: Option<EntityId>, a: SpatialAction) {
        self.mask_valid = false;
        if let Some(vid) = v {
            self.asked.insert(vid, self.w.tick);
            if a.verb != Verb::Wait as usize {
                self.sk.free.retain(|&x| x != vid);
            }
        }
        self.sk.apply_action(&self.w, &self.belief, v, a, "");
    }

    /// Φ: resources gathered, in reward units.
    pub fn phi(&self) -> f32 {
        let g = &self.belief.gathered;
        (g.food + g.wood) * SHAPE + self.bg_term.unwrap_or(0.0)
    }

    /// The first own Granary's Φ term (see [`BG_SHAPE`]), once it is placed.
    fn first_granary_term(&self) -> Option<f32> {
        let bg = self.belief.own_buildings().find(|e| e.kind == aoe_core::UnitKind::Granary)?;
        let d = self
            .belief
            .live_resources(aoe_core::UnitKind::BerryBush)
            .map(|b| b.pos.distance(bg.pos))
            .min_by(f32::total_cmp);
        Some(d.map_or(0.0, |d| BG_SHAPE * ((BG_NEAR + BG_SPAN - d) / BG_SPAN).clamp(-1.0, 1.0)))
    }

    pub fn obs(&self, o: &mut [f32], m: &mut [bool]) {
        self.sk.write_obs(&self.w, &self.belief, self.build_only, o);
        if self.mask_valid {
            m.copy_from_slice(&self.pending_mask);
        } else {
            m.copy_from_slice(&self.cur_mask());
        }
    }

    /// The script's action for the current question (`build_only` or pending villager).
    /// The script never moves a gatherer on a re-ask: it keeps its job.
    pub fn script_pick(&self) -> SpatialAction {
        if self.asking_reask {
            return SpatialAction { verb: Verb::Keep as usize, cell: 0 };
        }
        let v = (!self.build_only).then(|| self.pending[0]);
        if self.mask_valid {
            self.sk.script_action(&self.w, &self.belief, v, &self.pending_mask)
        } else {
            let m = self.sk.full_mask(&self.w, &self.belief, self.build_only);
            self.sk.script_action(&self.w, &self.belief, v, &m)
        }
    }

    /// Applies decision `a`, then advances to the next question.
    pub fn act(&mut self, a: SpatialAction) {
        self.mask_valid = false;
        self.steps += 1;
        if self.asking_reask {
            self.asking_reask = false;
            self.sk.ask_job = None;
            let v = self.reask.remove(0);
            self.give_reask(v, a);
        } else if self.build_only {
            self.build_only = false;
            self.last_build_ask = self.w.tick;
            self.give(None, a);
        } else {
            let v = self.pending.remove(0);
            self.give(Some(v), a);
        }
        self.run();
    }

    /// The reward since the last call (the end part included when the game is done).
    pub fn take_reward(&mut self) -> f32 {
        let (t, phi) = (self.w.tick, self.phi());
        let mut r = (phi - self.last_phi) - (t - self.last_tick) as f32 / 30.0 / 60.0;
        self.last_tick = t;
        self.last_phi = phi;
        if self.done {
            r += self.base.unwrap_or(0.0) / 60.0 - phi - self.short();
            // The research after the click is not simulated: charge it here.
            if let Some(tool) = self.tool {
                r -= (tool - t as f32 / 30.0).max(0.0) / 60.0;
            }
            if self.tool.is_none() {
                r -= 1.0;
            }
        }
        r
    }

    /// Penalty (minutes) for a game that never reached Tool Age; none once it clicked.
    pub fn short(&self) -> f32 {
        if self.tool.is_some() { 0.0 } else { FOOD_GOAL / FOOD_PER_UNIT }
    }

    /// A game's score (the sum of its rewards): time vs the script (minutes), less the
    /// no-Tool-Age penalties.
    pub fn score(&self) -> f32 {
        let t = self.tool.unwrap_or(self.w.tick as f32 / 30.0);
        self.base.map_or(0.0, |b| (b - t) / 60.0) - self.short() - if self.tool.is_none() { 1.0 } else { 0.0 }
    }
}

/// The script's result per (map, n): seconds to Tool Age, food then, idle villager-seconds.
pub struct Base {
    pub times: HashMap<(u64, usize), f32>,
    pub food: HashMap<(u64, usize), f32>,
    pub idle: HashMap<(u64, usize), f32>,
}

/// Behaviour-cloning samples: observations, flattened masks, factored `(verb, cell)` targets, and returns.
#[derive(Default, Debug, Clone, PartialEq)]
pub struct Samples {
    pub obs: Vec<f32>,
    pub mask: Vec<bool>,
    pub verb: Vec<usize>,
    pub cell: Vec<usize>,
    pub ret: Vec<f32>,
}

const BC_MAGIC: &[u8; 4] = b"ABC2";

/// Deterministic FNV-1a 64-bit cache key for `(pairs, tag, OBS, MASK_LEN, N_VERBS)`.
pub fn samples_key(pairs: &[(u64, usize)], tag: &str) -> u64 {
    let mut sorted = pairs.to_vec();
    sorted.sort_unstable();
    let mut h: u64 = 0xcbf29ce484222325;
    let mix = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= b as u64;
            *h = h.wrapping_mul(0x100000001b3);
        }
    };
    mix(&mut h, &(OBS as u32).to_le_bytes());
    mix(&mut h, &(MASK_LEN as u32).to_le_bytes());
    mix(&mut h, &(N_VERBS as u32).to_le_bytes());
    mix(&mut h, &(tag.len() as u32).to_le_bytes());
    mix(&mut h, tag.as_bytes());
    mix(&mut h, &(sorted.len() as u32).to_le_bytes());
    for (s, n) in sorted {
        mix(&mut h, &s.to_le_bytes());
        mix(&mut h, &(n as u64).to_le_bytes());
    }
    h
}

impl Samples {
    pub fn save(&self, path: &str, key_hash: u64) -> std::io::Result<()> {
        let count = self.verb.len();
        assert_eq!(self.cell.len(), count);
        assert_eq!(self.obs.len(), count * OBS);
        assert_eq!(self.mask.len(), count * MASK_LEN);
        assert_eq!(self.ret.len(), count);
        let mut buf = Vec::with_capacity(28 + count * (OBS * 4 + MASK_LEN + 4 + 4 + 4));
        buf.extend_from_slice(BC_MAGIC);
        buf.extend_from_slice(&(OBS as u32).to_le_bytes());
        buf.extend_from_slice(&(MASK_LEN as u32).to_le_bytes());
        buf.extend_from_slice(&key_hash.to_le_bytes());
        buf.extend_from_slice(&(count as u32).to_le_bytes());
        for &v in &self.obs {
            buf.extend_from_slice(&v.to_le_bytes());
        }
        for &m in &self.mask {
            buf.push(m as u8);
        }
        for &a in &self.verb {
            buf.extend_from_slice(&(a as u32).to_le_bytes());
        }
        for &c in &self.cell {
            buf.extend_from_slice(&(c as u32).to_le_bytes());
        }
        for &r in &self.ret {
            buf.extend_from_slice(&r.to_le_bytes());
        }
        std::fs::write(path, buf)
    }

    pub fn load(path: &str, key_hash: u64) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        if bytes.len() < 24 || &bytes[0..4] != BC_MAGIC {
            return None;
        }
        let u32_at = |off: usize| u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]);
        let obs_dim = u32_at(4) as usize;
        let mask_dim = u32_at(8) as usize;
        let stored_key = u64::from_le_bytes(bytes[12..20].try_into().ok()?);
        let count = u32_at(20) as usize;
        if obs_dim != OBS || mask_dim != MASK_LEN || stored_key != key_hash {
            return None;
        }
        let expected = 24usize.checked_add(count.checked_mul(OBS * 4 + MASK_LEN + 12)?)?;
        if bytes.len() != expected {
            return None;
        }
        let mut p = 24;
        let mut obs = Vec::with_capacity(count * OBS);
        for chunk in bytes[p..p + count * OBS * 4].chunks_exact(4) {
            obs.push(f32::from_le_bytes(chunk.try_into().unwrap()));
        }
        p += count * OBS * 4;
        let mask: Vec<bool> = bytes[p..p + count * MASK_LEN].iter().map(|&b| b != 0).collect();
        p += count * MASK_LEN;
        let mut verb = Vec::with_capacity(count);
        for chunk in bytes[p..p + count * 4].chunks_exact(4) {
            verb.push(u32::from_le_bytes(chunk.try_into().unwrap()) as usize);
        }
        p += count * 4;
        let mut cell = Vec::with_capacity(count);
        for chunk in bytes[p..p + count * 4].chunks_exact(4) {
            cell.push(u32::from_le_bytes(chunk.try_into().unwrap()) as usize);
        }
        p += count * 4;
        let mut ret = Vec::with_capacity(count);
        for chunk in bytes[p..p + count * 4].chunks_exact(4) {
            ret.push(f32::from_le_bytes(chunk.try_into().unwrap()));
        }
        Some(Samples { obs, mask, verb, cell, ret })
    }
}

impl Base {
    pub fn load(path: &str) -> Self {
        let mut b = Base { times: HashMap::new(), food: HashMap::new(), idle: HashMap::new() };
        if let Ok(s) = std::fs::read_to_string(path) {
            for l in s.lines() {
                let v: Vec<&str> = l.split(',').collect();
                if let [a, n, t, f, i] = v[..]
                    && let (Ok(a), Ok(n), Ok(t), Ok(f), Ok(i)) = (a.parse(), n.parse(), t.parse(), f.parse(), i.parse())
                {
                    b.times.insert((a, n), t);
                    b.food.insert((a, n), f);
                    b.idle.insert((a, n), i);
                }
            }
        }
        b
    }

    pub fn load_or_collect_bc(
        &mut self,
        csv_path: &str,
        bc_path: &str,
        train_pairs: &[(u64, usize)],
        tag: &str,
        dat: Option<&aoe_assets::DatFile>,
    ) -> (Samples, bool) {
        let key = samples_key(train_pairs, tag);
        if train_pairs.iter().all(|p| self.times.contains_key(p))
            && let Some(s) = Samples::load(bc_path, key)
        {
            return (s, true);
        }
        let runs = script_runs(train_pairs, dat);
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(csv_path).unwrap();
        let mut out = Samples::default();
        for (k, r) in runs {
            if !self.times.contains_key(&k) {
                use std::io::Write;
                writeln!(f, "{},{},{},{},{}", k.0, k.1, r.time, r.food, r.idle).unwrap();
                self.times.insert(k, r.time);
                self.food.insert(k, r.food);
                self.idle.insert(k, r.idle);
            }
            out.obs.extend(r.s.obs);
            out.mask.extend(r.s.mask);
            out.verb.extend(r.s.verb);
            out.cell.extend(r.s.cell);
            out.ret.extend(r.s.ret);
        }
        if let Err(e) = out.save(bc_path, key) {
            eprintln!("BC samples not saved to {bc_path}: {e}");
        }
        (out, false)
    }

    pub fn fill(&mut self, path: &str, pairs: &[(u64, usize)], dat: Option<&aoe_assets::DatFile>) -> Samples {
        let todo: Vec<(u64, usize)> = pairs.iter().copied().filter(|p| !self.times.contains_key(p)).collect();
        let runs = script_runs(&todo, dat);
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
        let mut out = Samples::default();
        for (k, r) in runs {
            use std::io::Write;
            writeln!(f, "{},{},{},{},{}", k.0, k.1, r.time, r.food, r.idle).unwrap();
            self.times.insert(k, r.time);
            self.food.insert(k, r.food);
            self.idle.insert(k, r.idle);
            out.obs.extend(r.s.obs);
            out.mask.extend(r.s.mask);
            out.verb.extend(r.s.verb);
            out.cell.extend(r.s.cell);
            out.ret.extend(r.s.ret);
        }
        out
    }
}

pub struct ScriptRun {
    pub time: f32,
    pub food: f32,
    pub idle: f32,
    pub s: Samples,
}

pub fn script_runs(pairs: &[(u64, usize)], dat: Option<&aoe_assets::DatFile>) -> Vec<((u64, usize), ScriptRun)> {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    if pairs.is_empty() {
        return Vec::new();
    }
    let t0 = std::time::Instant::now();
    let done = AtomicUsize::new(0);
    let last = Mutex::new(0.0f64);
    let total = pairs.len();
    println!("script: running {total} games...");
    pairs
        .par_iter()
        .map(|&(seed, n)| {
            let r = script_run(seed, n, dat);
            let k = done.fetch_add(1, Ordering::Relaxed) + 1;
            let secs = t0.elapsed().as_secs_f64();
            let mut l = last.lock().unwrap();
            if k == total || secs - *l >= 30.0 {
                *l = secs;
                let left = secs / k as f64 * (total - k) as f64;
                println!(
                    "script: {k}/{total} games ({:.0}%), {:.1} min, about {:.0} min left",
                    k as f64 * 100.0 / total as f64,
                    secs / 60.0,
                    left / 60.0
                );
            }
            ((seed, n), r)
        })
        .collect()
}

/// One game with the script's picks.
pub fn script_run(seed: u64, n: usize, dat: Option<&aoe_assets::DatFile>) -> ScriptRun {
    let mut g = Game::new(seed, n, None, dat);
    let mut s = Samples::default();
    let mut at = Vec::new();
    let (mut ob, mut mb) = (vec![0.0; OBS], vec![false; MASK_LEN]);
    while !g.done {
        g.obs(&mut ob, &mut mb);
        let k = g.script_pick();
        s.obs.extend_from_slice(&ob);
        s.mask.extend_from_slice(&mb);
        s.verb.push(k.verb);
        s.cell.push(k.cell);
        at.push((g.w.tick, g.phi()));
        g.act(k);
    }
    let time = g.tool.unwrap_or(g.w.tick as f32 / 30.0);
    g.base = Some(time);
    let short = g.short() + if g.tool.is_none() { 1.0 } else { 0.0 };
    s.ret = at.iter().map(|&(t, phi)| t as f32 / 30.0 / 60.0 - phi - short).collect();
    ScriptRun { time, food: g.food, idle: g.idle as f32 / 30.0, s }
}

/// Batched games for spatial PPO: each env plays maps drawn from `seeds` with `n` from `ns`.
pub struct AgeEnv {
    pub games: Vec<Game>,
    seeds: Vec<u64>,
    ns: Vec<usize>,
    pub base: HashMap<(u64, usize), f32>,
    rng: Rng,
    templates: HashMap<u64, World>,
    /// (seed, n, seconds to Tool Age or None, reward) of finished games.
    pub results: Vec<(u64, usize, Option<f32>, f32)>,
    stream: Option<Arc<StreamHub>>,
    next_game_id: u64,
}

impl AgeEnv {
    pub fn new(n_envs: usize, seeds: Vec<u64>, ns: Vec<usize>, base: HashMap<(u64, usize), f32>, seed: u64, dat: Option<aoe_assets::DatFile>) -> Self {
        let mut uniq = seeds.clone();
        uniq.sort_unstable();
        uniq.dedup();
        let templates: HashMap<u64, World> = uniq.into_par_iter().map(|s| (s, start(s, dat.as_ref()))).collect();
        let mut rng = Rng::new(seed);
        let picks: Vec<(u64, usize)> = (0..n_envs).map(|_| (seeds[rng.below(seeds.len())], ns[rng.below(ns.len())])).collect();
        let games = picks
            .par_iter()
            .map(|&(s, n)| Game::from_world(templates[&s].clone(), s, n, base.get(&(s, n)).copied()))
            .collect();
        AgeEnv { games, seeds, ns, base, rng, templates, results: Vec::new(), stream: None, next_game_id: 1 }
    }

    pub fn n_envs(&self) -> usize {
        self.games.len()
    }

    pub fn set_stream(&mut self, hub: Arc<StreamHub>) {
        self.stream = Some(hub.clone());
        if let Some(g0) = self.games.first_mut() {
            let id = self.next_game_id;
            self.next_game_id += 1;
            g0.attach_stream(hub, 0, id);
        }
    }

    pub fn record_env0_decision(&mut self, a: SpatialAction, val: f32, verb_probs: &[f32], _mask: &[bool]) {
        if let Some(g0) = self.games.first_mut() {
            g0.record_decision(a, val, verb_probs);
        }
    }

    pub fn reset_spatial(&mut self, obs: &mut [f32], mask: &mut [bool]) {
        self.games
            .par_iter()
            .zip(obs.par_chunks_mut(OBS))
            .zip(mask.par_chunks_mut(MASK_LEN))
            .for_each(|((g, o), m)| g.obs(o, m));
    }

    pub fn step_spatial(
        &mut self,
        act: &[SpatialAction],
        obs: &mut [f32],
        mask: &mut [bool],
        rew: &mut [f32],
        done: &mut [bool],
    ) -> Vec<Episode> {
        let next: Vec<(u64, usize)> = (0..self.games.len())
            .map(|_| (self.seeds[self.rng.below(self.seeds.len())], self.ns[self.rng.below(self.ns.len())]))
            .collect();
        let (base, templates) = (&self.base, &self.templates);
        let out: Vec<(f32, Option<(Episode, (u64, usize, Option<f32>, f32))>)> = self
            .games
            .par_iter_mut()
            .zip(act.par_iter())
            .zip(next.par_iter())
            .zip(obs.par_chunks_mut(OBS))
            .zip(mask.par_chunks_mut(MASK_LEN))
            .map(|((((g, &a), &(s, n)), o), m)| {
                g.act(a);
                let r = g.take_reward();
                let fin = if !g.done {
                    None
                } else {
                    let total = g.score();
                    let f = (Episode { ret: total, len: g.w.tick as u32 / 30, success: g.tool.is_some() }, (g.seed, g.n, g.tool, total));
                    *g = Game::from_world(templates[&s].clone(), s, n, base.get(&(s, n)).copied());
                    Some(f)
                };
                g.obs(o, m);
                (r, fin)
            })
            .collect();
        let mut eps = Vec::new();
        for (i, (r, o)) in out.into_iter().enumerate() {
            rew[i] = r;
            match o {
                Some((ep, res)) => {
                    done[i] = true;
                    eps.push(ep);
                    self.results.push(res);
                }
                None => done[i] = false,
            }
        }
        if done.first() == Some(&true)
            && let Some(hub) = self.stream.clone()
            && let Some(g0) = self.games.first_mut()
        {
            let id = self.next_game_id;
            self.next_game_id += 1;
            g0.attach_stream(hub, 0, id);
            g0.obs(&mut obs[..OBS], &mut mask[..MASK_LEN]);
        }
        eps
    }
}

/// Per-rollout timing and micro-batch statistics from [`AsyncAgeEnv::collect`].
#[derive(Debug, Clone, Copy, Default)]
pub struct CollectStats {
    pub sim_wait_s: f64,
    pub infer_s: f64,
    pub drain_s: f64,
    pub infer_calls: usize,
    pub infer_items: usize,
    pub max_step_ms: f32,
}

struct WorkerMsg {
    env: usize,
    obs: Vec<f32>,
    mask: Vec<bool>,
    prev: Option<(f32, bool, f32, Option<Episode>)>,
}

enum WorkerCmd {
    Step {
        act: SpatialAction,
        val: f32,
        probs: Option<Vec<f32>>,
    },
    Shutdown,
}

struct PendingStep {
    obs: Vec<f32>,
    mask: Vec<bool>,
    verb: usize,
    cell: usize,
    logp: f32,
    val: f32,
}

#[derive(Default)]
struct EnvTraj {
    obs: Vec<f32>,
    mask: Vec<bool>,
    verb: Vec<usize>,
    cell: Vec<usize>,
    logp: Vec<f32>,
    val: Vec<f32>,
    rew: Vec<f32>,
    done: Vec<bool>,
}

impl EnvTraj {
    fn push(&mut self, p: PendingStep, rew: f32, done: bool) {
        self.obs.extend_from_slice(&p.obs);
        self.mask.extend_from_slice(&p.mask);
        self.verb.push(p.verb);
        self.cell.push(p.cell);
        self.logp.push(p.logp);
        self.val.push(p.val);
        self.rew.push(rew);
        self.done.push(done);
    }
}

/// Asynchronous multi-worker environment pool for [`SpatialPpo`].
///
/// Each env advances independently on its own OS thread without lockstep barrier waiting,
/// while a central loop micro-batches ready observations onto the policy and maintains
/// per-env chronological order for variable-length GAE.
pub struct AsyncAgeEnv {
    n_envs: usize,
    act_tx: Vec<mpsc::Sender<WorkerCmd>>,
    req_rx: mpsc::Receiver<WorkerMsg>,
    held: Vec<Option<(Vec<f32>, Vec<bool>)>>,
    workers: Vec<JoinHandle<()>>,
    stream: Option<Arc<StreamHub>>,
}

impl AsyncAgeEnv {
    pub fn new(
        n_envs: usize,
        seeds: Vec<u64>,
        ns: Vec<usize>,
        base: HashMap<(u64, usize), f32>,
        seed: u64,
        dat: Option<aoe_assets::DatFile>,
        stream: Option<Arc<StreamHub>>,
    ) -> Self {
        assert!(n_envs > 0 && !seeds.is_empty() && !ns.is_empty());
        let mut uniq = seeds.clone();
        uniq.sort_unstable();
        uniq.dedup();
        let templates: Arc<HashMap<u64, World>> = Arc::new(
            uniq.into_par_iter()
                .map(|s| (s, start(s, dat.as_ref())))
                .collect(),
        );
        let seeds = Arc::new(seeds);
        let ns = Arc::new(ns);
        let base = Arc::new(base);
        let (req_tx, req_rx) = mpsc::channel::<WorkerMsg>();
        let mut act_tx = Vec::with_capacity(n_envs);
        let mut workers = Vec::with_capacity(n_envs);

        for env_id in 0..n_envs {
            let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCmd>();
            act_tx.push(cmd_tx);
            let req = req_tx.clone();
            let templates = Arc::clone(&templates);
            let seeds = Arc::clone(&seeds);
            let ns = Arc::clone(&ns);
            let base = Arc::clone(&base);
            let hub = (env_id < crate::stream::STREAM_ENVS).then(|| stream.clone()).flatten();
            let worker_seed = seed.wrapping_add((env_id as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let handle = std::thread::spawn(move || {
                let mut rng = Rng::new(worker_seed);
                let mut game_id = 1u64;
                let pick = |rng: &mut Rng| (seeds[rng.below(seeds.len())], ns[rng.below(ns.len())]);
                let (s0, n0) = pick(&mut rng);
                let mut g = Game::from_world(templates[&s0].clone(), s0, n0, base.get(&(s0, n0)).copied());
                if let Some(h) = &hub {
                    g.attach_stream(Arc::clone(h), env_id, game_id);
                }
                let mut obs = vec![0.0; OBS];
                let mut mask = vec![false; MASK_LEN];
                g.obs(&mut obs, &mut mask);
                if req.send(WorkerMsg { env: env_id, obs, mask, prev: None }).is_err() {
                    return;
                }
                while let Ok(cmd) = cmd_rx.recv() {
                    match cmd {
                        WorkerCmd::Shutdown => break,
                        WorkerCmd::Step { act, val, probs } => {
                            if let Some(p) = probs {
                                g.record_decision(act, val, &p);
                            }
                            let t_step = Instant::now();
                            g.act(act);
                            let rew = g.take_reward();
                            let done = g.done;
                            let ep = if done {
                                let ep = Episode {
                                    ret: g.score(),
                                    len: g.w.tick as u32 / 30,
                                    success: g.tool.is_some(),
                                };
                                let (s, n) = pick(&mut rng);
                                g = Game::from_world(templates[&s].clone(), s, n, base.get(&(s, n)).copied());
                                if let Some(h) = &hub {
                                    game_id += 1;
                                    g.attach_stream(Arc::clone(h), env_id, game_id);
                                }
                                Some(ep)
                            } else {
                                None
                            };
                            let step_ms = t_step.elapsed().as_secs_f32() * 1e3;
                            let mut obs = vec![0.0; OBS];
                            let mut mask = vec![false; MASK_LEN];
                            g.obs(&mut obs, &mut mask);
                            if req
                                .send(WorkerMsg {
                                    env: env_id,
                                    obs,
                                    mask,
                                    prev: Some((rew, done, step_ms, ep)),
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                    }
                }
            });
            workers.push(handle);
        }

        let mut held = vec![None; n_envs];
        for _ in 0..n_envs {
            let msg = req_rx.recv().expect("async age worker failed at startup");
            held[msg.env] = Some((msg.obs, msg.mask));
        }

        Self {
            n_envs,
            act_tx,
            req_rx,
            held,
            workers,
            stream,
        }
    }

    pub fn n_envs(&self) -> usize {
        self.n_envs
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_worker_msg(
        msg: WorkerMsg,
        force_hold: bool,
        target_samples: usize,
        in_flight: &mut [Option<PendingStep>],
        n_in_flight: &mut usize,
        env_buf: &mut [EnvTraj],
        collected: &mut usize,
        stats: &mut CollectStats,
        episodes: &mut Vec<Episode>,
        ready: &mut Vec<(usize, Vec<f32>, Vec<bool>)>,
        held: &mut [Option<(Vec<f32>, Vec<bool>)>],
    ) {
        let e = msg.env;
        if let Some((rew, done, step_ms, ep)) = msg.prev {
            let pend = in_flight[e].take().expect("unexpected worker msg");
            *n_in_flight -= 1;
            env_buf[e].push(pend, rew, done);
            *collected += 1;
            if step_ms > stats.max_step_ms {
                stats.max_step_ms = step_ms;
            }
            if let Some(ep) = ep {
                episodes.push(ep);
            }
        }
        if !force_hold && *collected < target_samples {
            ready.push((e, msg.obs, msg.mask));
        } else {
            debug_assert!(held[e].is_none());
            held[e] = Some((msg.obs, msg.mask));
        }
    }

    /// Collects at least `target_samples` transitions with micro-batched inference and
    /// drains all in-flight worker steps cleanly so every trajectory stays strictly on-policy.
    pub fn collect(
        &mut self,
        ppo: &mut SpatialPpo,
        target_samples: usize,
        min_batch: usize,
        batch_wait_us: u64,
        episodes: &mut Vec<Episode>,
    ) -> (SpatialRollout, CollectStats) {
        let min_batch = min_batch.clamp(1, self.n_envs);
        let deadline_wait = Duration::from_micros(batch_wait_us);
        let mut stats = CollectStats::default();
        let mut env_buf: Vec<EnvTraj> = (0..self.n_envs).map(|_| EnvTraj::default()).collect();
        let mut in_flight: Vec<Option<PendingStep>> = (0..self.n_envs).map(|_| None).collect();
        let mut n_in_flight = 0usize;
        let mut collected = 0usize;

        let mut ready: Vec<(usize, Vec<f32>, Vec<bool>)> = Vec::with_capacity(self.n_envs);
        for e in 0..self.n_envs {
            if let Some((o, m)) = self.held[e].take() {
                ready.push((e, o, m));
            }
        }

        let mut b_obs = Vec::with_capacity(self.n_envs * OBS);
        let mut b_mask = Vec::with_capacity(self.n_envs * MASK_LEN);

        while collected < target_samples {
            if !ready.is_empty() {
                let b = ready.len();
                b_obs.clear();
                b_mask.clear();
                for (_, o, m) in &ready {
                    b_obs.extend_from_slice(o);
                    b_mask.extend_from_slice(m);
                }
                let t_inf = Instant::now();
                let (acts, logps, vals, probs) = ppo.act_probs(&b_obs, &b_mask, false);
                stats.infer_s += t_inf.elapsed().as_secs_f64();
                stats.infer_calls += 1;
                stats.infer_items += b;

                let push_probs = self.stream.as_ref().is_some_and(|h| h.has_clients());
                for (k, (e, o, m)) in ready.drain(..).enumerate() {
                    debug_assert!(in_flight[e].is_none());
                    let act = acts[k];
                    let val = vals[k];
                    let p_opt = (e < crate::stream::STREAM_ENVS && push_probs).then(|| probs[k * N_VERBS..(k + 1) * N_VERBS].to_vec());
                    self.act_tx[e]
                        .send(WorkerCmd::Step { act, val, probs: p_opt })
                        .expect("async age worker exited unexpectedly");
                    in_flight[e] = Some(PendingStep {
                        obs: o,
                        mask: m,
                        verb: act.verb,
                        cell: act.cell,
                        logp: logps[k],
                        val,
                    });
                    n_in_flight += 1;
                }
            }

            if n_in_flight == 0 {
                break;
            }
            let t_wait = Instant::now();
            let msg = self.req_rx.recv().expect("async age worker exited unexpectedly");
            Self::handle_worker_msg(
                msg,
                false,
                target_samples,
                &mut in_flight,
                &mut n_in_flight,
                &mut env_buf,
                &mut collected,
                &mut stats,
                episodes,
                &mut ready,
                &mut self.held,
            );
            if !deadline_wait.is_zero() {
                let t_first = Instant::now();
                while collected < target_samples && ready.len() < min_batch && n_in_flight > 0 {
                    let elapsed = t_first.elapsed();
                    if elapsed >= deadline_wait {
                        break;
                    }
                    match self.req_rx.recv_timeout(deadline_wait - elapsed) {
                        Ok(m) => Self::handle_worker_msg(
                            m,
                            false,
                            target_samples,
                            &mut in_flight,
                            &mut n_in_flight,
                            &mut env_buf,
                            &mut collected,
                            &mut stats,
                            episodes,
                            &mut ready,
                            &mut self.held,
                        ),
                        Err(mpsc::RecvTimeoutError::Timeout) => break,
                        Err(mpsc::RecvTimeoutError::Disconnected) => panic!("async age worker disconnected"),
                    }
                }
            }
            while let Ok(m) = self.req_rx.try_recv() {
                Self::handle_worker_msg(
                    m,
                    false,
                    target_samples,
                    &mut in_flight,
                    &mut n_in_flight,
                    &mut env_buf,
                    &mut collected,
                    &mut stats,
                    episodes,
                    &mut ready,
                    &mut self.held,
                );
            }
            stats.sim_wait_s += t_wait.elapsed().as_secs_f64();
        }

        for (e, o, m) in ready.drain(..) {
            debug_assert!(self.held[e].is_none());
            self.held[e] = Some((o, m));
        }
        if n_in_flight > 0 {
            let t_drain = Instant::now();
            while n_in_flight > 0 {
                let msg = self.req_rx.recv().expect("async age worker exited during drain");
                Self::handle_worker_msg(
                    msg,
                    true,
                    target_samples,
                    &mut in_flight,
                    &mut n_in_flight,
                    &mut env_buf,
                    &mut collected,
                    &mut stats,
                    episodes,
                    &mut ready,
                    &mut self.held,
                );
            }
            stats.drain_s += t_drain.elapsed().as_secs_f64();
        }

        b_obs.clear();
        b_mask.clear();
        for e in 0..self.n_envs {
            let (o, m) = self.held[e].as_ref().expect("every env must hold a next state after drain");
            b_obs.extend_from_slice(o);
            b_mask.extend_from_slice(m);
        }
        let t_inf = Instant::now();
        let last_val = ppo.act(&b_obs, &b_mask, true).2;
        stats.infer_s += t_inf.elapsed().as_secs_f64();

        let total: usize = env_buf.iter().map(|b| b.rew.len()).sum();
        let mut r = SpatialRollout {
            n_envs: self.n_envs,
            env_lens: env_buf.iter().map(|b| b.rew.len()).collect(),
            obs: Vec::with_capacity(total * OBS),
            mask: Vec::with_capacity(total * MASK_LEN),
            verb: Vec::with_capacity(total),
            cell: Vec::with_capacity(total),
            logp: Vec::with_capacity(total),
            val: Vec::with_capacity(total),
            rew: Vec::with_capacity(total),
            done: Vec::with_capacity(total),
            last_val,
        };
        for eb in env_buf {
            r.obs.extend(eb.obs);
            r.mask.extend(eb.mask);
            r.verb.extend(eb.verb);
            r.cell.extend(eb.cell);
            r.logp.extend(eb.logp);
            r.val.extend(eb.val);
            r.rew.extend(eb.rew);
            r.done.extend(eb.done);
        }
        (r, stats)
    }
}

impl Drop for AsyncAgeEnv {
    fn drop(&mut self) {
        for tx in self.act_tx.drain(..) {
            let _ = tx.send(WorkerCmd::Shutdown);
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
    fn gatherers_are_reasked_after_dropoff() {
        let mut g = Game::new(1, 12, None, None);
        let (mut reasks, mut steps) = (0, 0);
        while !g.done {
            if g.asking_reask {
                reasks += 1;
                let m = g.cur_mask();
                assert!(m[Verb::Keep as usize] && !m[Verb::Wait as usize] && !m[Verb::Scout as usize]);
            } else {
                let m = g.cur_mask();
                assert!(!m[Verb::Keep as usize], "Keep only on a re-ask");
            }
            steps += 1;
            let a = g.script_pick();
            g.act(a);
        }
        eprintln!("re-asks {reasks} of {steps} questions, Tool Age {:?}", g.tool);
        assert!(reasks > 10, "only {reasks} re-asks");
    }

    #[test]
    fn reward_matches_script_run_returns() {
        let sr = script_run(1, 12, None);
        assert!(!sr.s.verb.is_empty());
        let mut g = Game::new(1, 12, Some(sr.time), None);
        let mut rews = Vec::new();
        while !g.done {
            let a = g.script_pick();
            g.act(a);
            rews.push(g.take_reward());
        }
        assert_eq!(rews.len(), sr.s.ret.len());
        for j in 0..rews.len() {
            let suffix: f32 = rews[j..].iter().sum();
            assert!((suffix - sr.s.ret[j]).abs() < 1e-4, "step {j}: suffix {suffix} != ret {}", sr.s.ret[j]);
        }
    }

    #[test]
    fn samples_cache_roundtrip_and_invalidation() {
        let pairs = vec![(1001, 20), (1002, 24)];
        let key = samples_key(&pairs, "net_k1_fast");
        let s = Samples {
            obs: vec![0.25; 2 * OBS],
            mask: (0..2 * MASK_LEN).map(|i| i % 2 == 0).collect(),
            verb: vec![1, 5],
            cell: vec![0, 120],
            ret: vec![-0.5, 0.75],
        };
        let path = std::env::temp_dir().join(format!("aoe_rl_bc_test_{}.bin", std::process::id()));
        let path_str = path.to_str().unwrap();
        s.save(path_str, key).unwrap();
        let loaded = Samples::load(path_str, key).expect("matching key should load");
        assert_eq!(loaded, s);
        assert!(Samples::load(path_str, key ^ 1).is_none(), "mismatched key must return None");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn async_age_env_collects_valid_on_policy_rollout() {
        use crate::ppo::PpoConfig;
        use burn::tensor::Device;

        let cfg = PpoConfig {
            hidden: 16,
            n_steps: 4,
            epochs: 1,
            minibatch: 4,
            seed: 5,
            ..Default::default()
        };
        let mut ppo = SpatialPpo::new(cfg, SCALAR_OBS, GRID_C, GRID, N_VERBS, Verb::BuildBS as usize, Verb::BuildBG as usize, Device::flex());
        let mut env = AsyncAgeEnv::new(4, vec![1, 2], vec![12], HashMap::new(), 7, None, None);
        let mut eps = Vec::new();
        for _ in 0..2 {
            let (r, stats) = env.collect(&mut ppo, 16, 2, 1000, &mut eps);
            let n = r.rew.len();
            assert_eq!(r.n_envs, 4);
            assert_eq!(r.env_lens.len(), 4);
            assert_eq!(r.env_lens.iter().sum::<usize>(), n);
            assert!(n >= 16, "collected {n} < 16");
            assert_eq!(r.obs.len(), n * OBS);
            assert_eq!(r.mask.len(), n * MASK_LEN);
            assert_eq!(r.verb.len(), n);
            assert_eq!(r.cell.len(), n);
            assert_eq!(r.logp.len(), n);
            assert_eq!(r.val.len(), n);
            assert_eq!(r.done.len(), n);
            assert_eq!(r.last_val.len(), 4);
            assert!(stats.infer_calls > 0 && stats.infer_items == n);
            let upd = ppo.update(&r);
            assert!(upd.policy_loss.is_finite() && upd.value_loss.is_finite());
        }
    }
}
