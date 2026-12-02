//! RL `LênĐời2`, v3 (spatial CNN + factored verb/cell actions), two sides on one map:
//! - P1 and P2 (both Shang) play LênĐời2 on the same map, competing for the same game and
//!   bushes; the policy plays both, each side being its own trajectory.
//! - RL gives each free villager its job (`Wait`, `Wood`, `Berries`, `Gazelle`, `Scout`,
//!   `BuildBS`, `BuildBG`), re-asks wood/berry gatherers after each drop-off (`Keep` or another
//!   job), and decides when/where on the `16×16` coarse grid to build Storage Pits and Granaries.
//! - The lower-level skills handle execution (TC, houses, gazelle pushing, elephant luring,
//!   drop-off / pathing, clicking the age).
//!
//! Default map is locked to [`MapType::HillCountry`] (zero water); override with `AGE_MAP`.

use crate::envs::hunt::as_player;
use crate::rng::Rng;
pub use crate::skills::age::{
    AgeUp, GRID, GRID_C, GRID_CELLS, GRID_OBS, MASK_LEN, N_VERBS, SCALAR_OBS, SpatialAction, Verb, cell_center,
};
use crate::skills::{Belief, Cmds, Ctx, EmitStats, P1, Skill, Status};
use crate::spatial_ppo::{SpatialPpo, SpatialRollout};
use crate::stream::{DecisionInfo, StreamHub};
use crate::vecenv::Episode;
use aoe_core::{CivChoice, CivId, EntityId, MapSize, MapType, PlayerId, UnitKind, World};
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

/// Sides in one game: P1 and P2, both Shang, both playing LênĐời2 on the same map (they compete
/// for the same game and bushes). The policy plays both; each side is its own trajectory.
pub const SIDES: usize = 2;

/// Player of side `s`.
pub fn side_player(s: usize) -> PlayerId {
    PlayerId(s as u8 + 1)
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

/// One side's LênĐời2 state: its fog-honest belief, its skill, its open question, its score.
pub struct Side {
    pub player: PlayerId,
    pub belief: Belief,
    pub emit_stats: EmitStats,
    pub sk: AgeUp,
    cmds: Cmds,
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
    /// The script's time for this side on this map and `n` (seconds), if known.
    pub base: Option<f32>,
    /// Seconds to Tool Age (click + research) when done (None: stopped).
    pub tool: Option<f32>,
    /// Food at the click.
    pub food: f32,
    /// Idle villager-frames.
    pub idle: u64,
    /// Steps asked (choices made).
    pub steps: u32,
    pending_mask: [bool; MASK_LEN],
    mask_valid: bool,
    /// Tick and potential at the last reward (shaping); `None` before the side's first question.
    last: Option<(u64, f32)>,
    /// Φ term set once when the first own Granary (foundation included) appears.
    bg_term: Option<f32>,
    /// The side's episode is over (clicked Tool Age, failed, or hit its cap).
    pub done: bool,
    /// Its skill still runs. After the episode ends (a click) it plays on as the script until
    /// Tool Age, so the other side keeps a competitor.
    running: bool,
}

impl Side {
    fn new(w: &World, s: usize, n: usize, base: Option<f32>) -> Self {
        let player = side_player(s);
        let belief = Belief::new(w, player);
        let mut sk = AgeUp::new(&belief, n);
        sk.external = true;
        Side {
            player,
            belief,
            emit_stats: EmitStats::default(),
            sk,
            cmds: Vec::new(),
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
            last: None,
            bg_term: None,
            done: false,
            running: true,
        }
    }

    fn cap(&self) -> u64 {
        self.base.map_or(MAX_FRAMES, |b| ((b + SLACK) * 30.0) as u64)
    }

    /// The mask of the side's open question.
    fn cur_mask(&self, w: &World) -> [bool; MASK_LEN] {
        if self.mask_valid {
            return self.pending_mask;
        }
        match self.sk.ask_job.filter(|_| self.asking_reask) {
            Some(job) => self.sk.reask_mask(w, &self.belief, job),
            None => self.sk.full_mask(w, &self.belief, self.build_only),
        }
    }

    /// Queues gatherers whose carry just went from > 0 to 0 (a drop-off).
    fn note_dropoffs(&mut self, w: &World) {
        let gs = self.sk.gatherers();
        self.carry_last.retain(|v, _| gs.contains(v));
        for v in gs {
            let now = w.entity(v).map_or(0.0, |e| e.carry_amount);
            let last = self.carry_last.insert(v, now).unwrap_or(0.0);
            if last > 0.0 && now <= 0.0 && !self.reask.contains(&v) {
                self.reask.push(v);
            }
        }
    }

    fn clear_question(&mut self) {
        self.mask_valid = false;
        self.asking_reask = false;
        self.sk.ask_job = None;
    }

    /// Opens the side's next question (free villager, build check, re-ask), if any; jobs with
    /// one choice are given without asking.
    fn find_question(&mut self, w: &World) -> bool {
        self.clear_question();
        self.pending.retain(|&v| self.sk.free.contains(&v) && w.entity(v).is_some());
        while !self.pending.is_empty() {
            let m = self.sk.full_mask(w, &self.belief, false);
            if has_decision(&m) {
                self.build_only = false;
                self.pending_mask = m;
                self.mask_valid = true;
                return true;
            }
            let v = self.pending.remove(0);
            if let Some(a) = single_auto_action(&m) {
                self.give(w, Some(v), a);
            } else {
                self.asked.insert(v, w.tick);
            }
        }
        if self.build_only {
            let m = self.sk.full_mask(w, &self.belief, true);
            if m[Verb::BuildBS as usize] || m[Verb::BuildBG as usize] {
                self.pending_mask = m;
                self.mask_valid = true;
                return true;
            }
            self.build_only = false;
        }
        while let Some(&v) = self.reask.first() {
            let job = self.sk.job_of(v);
            if !matches!(job, "wood" | "berries") || w.entity(v).is_none() {
                self.reask.remove(0);
                continue;
            }
            let m = self.sk.reask_mask(w, &self.belief, job);
            if has_decision(&m) {
                self.asking_reask = true;
                self.sk.ask_job = Some(job);
                self.pending_mask = m;
                self.mask_valid = true;
                return true;
            }
            self.reask.remove(0);
        }
        false
    }

    /// After a frame: free villagers due again, or a build check, become pending questions.
    fn schedule(&mut self, w: &World) {
        let t = w.tick;
        let afford_120 = self.sk.available_wood(w, &self.belief) >= 120.0;
        let ready: Vec<EntityId> = self
            .sk
            .free
            .iter()
            .copied()
            .filter(|v| self.asked.get(v).is_none_or(|&a| t >= a + ASK_AGAIN))
            .collect();
        if !ready.is_empty() {
            let m = self.sk.full_mask(w, &self.belief, false);
            if has_decision(&m) {
                self.pending = ready;
                self.build_only = false;
                self.prev_afford_120 = afford_120;
            } else if let Some(a) = single_auto_action(&m) {
                // Single non-Wait job allowed: apply one at a time cleanly without asking.
                self.give(w, Some(ready[0]), a);
            }
        } else if afford_120 && (!self.prev_afford_120 || t >= self.last_build_ask + BUILD_ASK_INTERVAL) {
            let m = self.sk.full_mask(w, &self.belief, true);
            if m[Verb::BuildBS as usize] || m[Verb::BuildBG as usize] {
                self.build_only = true;
                self.last_build_ask = t;
                self.prev_afford_120 = afford_120;
            }
        }
    }

    /// Answer to a re-ask of gatherer `v`: keep its job, or leave it for the chosen one.
    fn give_reask(&mut self, w: &World, v: EntityId, a: SpatialAction) {
        self.asked.insert(v, w.tick);
        let verb = Verb::from_index(a.verb);
        if verb == Verb::Keep {
            return;
        }
        if !verb.is_spatial() {
            self.sk.release_gatherer(v);
        }
        self.sk.apply_action(w, &self.belief, Some(v), a, " (re-ask)");
        // A job that could not start leaves the villager free, never orphaned.
        if self.sk.job_of(v) == "free" && !self.sk.free.contains(&v) {
            self.sk.free.push(v);
        }
    }

    fn give(&mut self, w: &World, v: Option<EntityId>, a: SpatialAction) {
        if let Some(vid) = v {
            self.asked.insert(vid, w.tick);
            if a.verb != Verb::Wait as usize {
                self.sk.free.retain(|&x| x != vid);
            }
        }
        self.sk.apply_action(w, &self.belief, v, a, "");
    }

    /// Applies `a` to the open question and closes it.
    fn answer(&mut self, w: &World, a: SpatialAction) {
        self.steps += 1;
        if self.asking_reask {
            self.clear_question();
            let v = self.reask.remove(0);
            self.give_reask(w, v, a);
        } else if self.build_only {
            self.clear_question();
            self.build_only = false;
            self.last_build_ask = w.tick;
            self.give(w, None, a);
        } else {
            self.clear_question();
            let v = self.pending.remove(0);
            self.give(w, Some(v), a);
        }
    }

    /// Φ: resources gathered, in reward units.
    pub fn phi(&self) -> f32 {
        let g = &self.belief.gathered;
        (g.food + g.wood) * SHAPE + self.bg_term.unwrap_or(0.0)
    }

    /// The first own Granary's Φ term (see [`BG_SHAPE`]), once it is placed.
    fn first_granary_term(&self) -> Option<f32> {
        let bg = self.belief.own_buildings().find(|e| e.kind == UnitKind::Granary)?;
        let d = self
            .belief
            .live_resources(UnitKind::BerryBush)
            .map(|b| b.pos.distance(bg.pos))
            .min_by(f32::total_cmp);
        Some(d.map_or(0.0, |d| BG_SHAPE * ((BG_NEAR + BG_SPAN - d) / BG_SPAN).clamp(-1.0, 1.0)))
    }

    /// The script's action for the open question. It never moves a gatherer on a re-ask.
    fn script_pick(&self, w: &World) -> SpatialAction {
        if self.asking_reask {
            return SpatialAction { verb: Verb::Keep as usize, cell: 0 };
        }
        let v = (!self.build_only).then(|| self.pending[0]);
        self.sk.script_action(w, &self.belief, v, &self.cur_mask(w))
    }

    /// The reward since the last call (the end part included once the side is done).
    fn take_reward(&mut self, tick: u64) -> f32 {
        let phi = self.phi();
        let (t0, phi0) = self.last.unwrap_or((tick, phi));
        let mut r = (phi - phi0) - (tick - t0) as f32 / 30.0 / 60.0;
        self.last = Some((tick, phi));
        if self.done {
            r += self.base.unwrap_or(0.0) / 60.0 - phi - self.short();
            // The research after the click is not simulated: charge it here.
            if let Some(tool) = self.tool {
                r -= (tool - tick as f32 / 30.0).max(0.0) / 60.0;
            }
            if self.tool.is_none() {
                r -= 1.0;
            }
        }
        r
    }

    /// Penalty (minutes) for a side that never reached Tool Age; none once it clicked.
    pub fn short(&self) -> f32 {
        if self.tool.is_some() { 0.0 } else { FOOD_GOAL / FOOD_PER_UNIT }
    }

    /// The side's score (the sum of its rewards): time vs the script (minutes), less the
    /// no-Tool-Age penalties.
    pub fn score(&self, tick: u64) -> f32 {
        let t = self.tool.unwrap_or(tick as f32 / 30.0);
        self.base.map_or(0.0, |b| (b - t) / 60.0) - self.short() - if self.tool.is_none() { 1.0 } else { 0.0 }
    }

    pub fn episode(&self, tick: u64) -> Episode {
        Episode { ret: self.score(tick), len: tick as u32 / 30, success: self.tool.is_some() }
    }
}

/// One game: two sides on one world. Questions come one at a time from either side.
pub struct Game {
    pub w: World,
    pub seed: u64,
    pub n: usize,
    pub sides: Vec<Side>,
    /// The side whose question is open.
    pub cur: usize,
    /// Sides whose episode ended since the last `act` (their last reward is still to be taken).
    pub ended: Vec<usize>,
    /// Every side is done.
    pub done: bool,
    stream: Option<Arc<StreamHub>>,
    stream_env: usize,
    game_id: u64,
    log_sent: usize,
    last_decision: Option<DecisionInfo>,
    /// Off by default: when set, side 0's villager deaths are logged in `deaths` (every 10 frames).
    pub track_deaths: bool,
    /// (seconds, job then, wild animal within 4 tiles then) per villager death of side 0.
    pub deaths: Vec<(f32, &'static str, Option<UnitKind>)>,
    vil_last: HashMap<EntityId, (glam::Vec2, &'static str)>,
    /// The game from tick 0 (config + commands), sent to `aoe-client --watch` when streamed.
    rec: Option<aoe_core::Replay>,
}

impl Game {
    pub fn new(seed: u64, n: usize, base: [Option<f32>; SIDES], dat: Option<&aoe_assets::DatFile>) -> Self {
        Self::from_world(start(seed, dat), seed, n, base)
    }

    pub fn from_world(w: World, seed: u64, n: usize, base: [Option<f32>; SIDES]) -> Self {
        let sides = (0..SIDES).map(|s| as_player(side_player(s), || Side::new(&w, s, n, base[s]))).collect();
        let mut g = Game {
            w,
            seed,
            n,
            sides,
            cur: 0,
            ended: Vec::new(),
            done: false,
            stream: None,
            stream_env: 0,
            game_id: 0,
            log_sent: 0,
            last_decision: None,
            track_deaths: false,
            deaths: Vec::new(),
            vil_last: HashMap::new(),
            rec: None,
        };
        g.rec = Some(aoe_core::Replay::new(0, g.w.config.clone()));
        g.run();
        g
    }

    /// Streams this game (side 0's view, side 1 drawn as the enemy) as env `env` of the live page.
    pub fn attach_stream(&mut self, hub: Arc<StreamHub>, env: usize, game_id: u64) {
        self.stream_env = env;
        self.game_id = game_id;
        self.log_sent = 0;
        self.last_decision = None;
        hub.push_meta(env, game_id, self.seed, self.n, self.sides[0].base, &self.w);
        if let Some(r) = &mut self.rec {
            r.game_id = game_id;
        }
        if hub.has_clients() {
            hub.push_frame(env, game_id, &self.w, &self.sides[0].sk, 0, None, true);
            self.log_sent = self.sides[0].sk.log.len();
        }
        self.stream = Some(hub);
    }

    /// Records side 0's chosen decision for the stream (side 1's decisions are not shown).
    pub fn record_decision(&mut self, a: SpatialAction, val: f32, verb_probs: &[f32]) {
        if self.cur != 0 || self.done || !self.stream.as_ref().is_some_and(|h| h.has_clients()) {
            return;
        }
        let side = &self.sides[0];
        let (script, mask) = as_player(side.player, || (Some(side.script_pick(&self.w).verb), side.cur_mask(&self.w)[..N_VERBS].to_vec()));
        let cell = Verb::from_index(a.verb)
            .is_spatial()
            .then(|| cell_center(self.w.map.width, self.w.map.height, a.cell))
            .map(|p| (p.x, p.y));
        self.last_decision = Some(DecisionInfo {
            t: (self.w.tick / 30) as u32,
            act: a.verb,
            cell,
            script,
            val,
            probs: verb_probs.to_vec(),
            mask,
        });
    }

    /// Runs the world until a side has a question or every side is done. A side whose episode
    /// is over but whose skill still runs answers its own questions with the script.
    fn run(&mut self) {
        loop {
            for s in 0..SIDES {
                let side = &mut self.sides[s];
                let w = &self.w;
                let asked = as_player(side.player, || {
                    if side.done {
                        while side.running && side.find_question(w) {
                            let a = side.script_pick(w);
                            side.answer(w, a);
                        }
                        side.clear_question();
                        false
                    } else {
                        side.find_question(w)
                    }
                });
                if asked {
                    self.cur = s;
                    return;
                }
            }

            let mut now = Vec::new();
            for side in &mut self.sides {
                now.append(&mut side.cmds);
            }
            if let Some(r) = &mut self.rec {
                r.record(&self.w, &now);
            }
            self.w.step(&now);
            if let Some(r) = &mut self.rec {
                r.after_step(&self.w);
            }
            for s in 0..SIDES {
                let side = &mut self.sides[s];
                if !side.running {
                    continue;
                }
                let (w, ended) = (&mut self.w, &mut self.ended);
                as_player(side.player, || Self::step_side(w, side, s, ended));
            }
            if self.track_deaths && self.w.tick % 10 == 0 {
                self.check_deaths();
            }
            self.done = self.sides.iter().all(|s| s.done);
            if let Some(hub) = &self.stream
                && hub.has_clients()
                && (self.w.tick % 30 == 0 || self.done)
            {
                // The fog map every 5 game seconds (the page keeps the last one).
                let fog = self.done || self.w.tick % 150 == 0;
                let sk = &self.sides[0].sk;
                hub.push_frame(self.stream_env, self.game_id, &self.w, sk, self.log_sent, self.last_decision.as_ref(), fog);
                self.log_sent = sk.log.len();
            }
            if self.done {
                if let (Some(mut r), Some(hub)) = (self.rec.take(), &self.stream) {
                    let t = |s: &Side| s.tool.map_or("-".to_string(), |t| format!("{}:{:02}", t as u32 / 60, t as u32 % 60));
                    r.note = format!("đời 2: phe 1 {}, phe 2 {}", t(&self.sides[0]), t(&self.sides[1]));
                    hub.push_replay(self.stream_env, &r);
                }
                return;
            }
            for side in &mut self.sides {
                if side.running {
                    as_player(side.player, || side.schedule(&self.w));
                }
            }
        }
    }

    /// After a world step: side `s`'s belief and skill, then its end checks.
    fn step_side(w: &mut World, side: &mut Side, s: usize, ended: &mut Vec<usize>) {
        side.belief.update(w);
        let mut ctx = Ctx::new(w, side.player, &mut side.cmds, &mut side.emit_stats);
        let st = side.sk.step(&mut ctx, &side.belief);
        if side.done {
            side.running = st == Status::Running;
            return;
        }
        if side.bg_term.is_none() {
            side.bg_term = side.first_granary_term();
        }
        if w.tick % 10 == 0 {
            side.note_dropoffs(w);
        }
        // Free villagers (no job, or Wait) are idle.
        side.idle += side.sk.free.len() as u64;
        if let Some(c) = side.sk.clicked_at {
            // The episode ends at the click: Tool Age time = click + research time (the
            // TC researches without a break), food = stock at the click.
            let research = w.age_advance_cost(side.player).map_or(0.0, |(_, t)| t);
            side.tool = Some(c as f32 / 30.0 + research);
            side.food = side.belief.resources_stock.food;
            side.done = true;
        } else if st == Status::Done {
            side.tool = side.sk.tool_at.map(|t| t as f32 / 30.0);
            side.food = side.belief.resources_stock.food;
            side.done = true;
            side.running = false;
        } else if st == Status::Failed || st == Status::Cancelled || w.tick >= side.cap() {
            side.done = true;
            side.running = false;
        }
        if side.done {
            side.clear_question();
            ended.push(s);
        }
    }

    fn check_deaths(&mut self) {
        let sk = &self.sides[0].sk;
        let alive: HashMap<EntityId, (glam::Vec2, &'static str)> = self
            .w
            .entities
            .iter()
            .filter(|e| e.owner == P1 && e.kind == UnitKind::Villager && !e.is_dying() && e.hp > 0.0)
            .map(|e| {
                let job = sk.job_of(e.id);
                let job = match (job, sk.elephant_hunt()) {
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

    /// Observation and mask of the open question (side `cur`'s view).
    pub fn obs(&self, o: &mut [f32], m: &mut [bool]) {
        let side = &self.sides[self.cur];
        as_player(side.player, || {
            side.sk.write_obs(&self.w, &side.belief, side.build_only, o);
            m.copy_from_slice(&side.cur_mask(&self.w));
        });
    }

    /// The mask of the open question.
    pub fn cur_mask(&self) -> [bool; MASK_LEN] {
        let side = &self.sides[self.cur];
        as_player(side.player, || side.cur_mask(&self.w))
    }

    /// True when the open question is a re-ask after a drop-off.
    pub fn asking_reask(&self) -> bool {
        self.sides[self.cur].asking_reask
    }

    /// The script's action for the open question.
    pub fn script_pick(&self) -> SpatialAction {
        let side = &self.sides[self.cur];
        as_player(side.player, || side.script_pick(&self.w))
    }

    /// Applies decision `a` to the open question, then advances to the next one.
    pub fn act(&mut self, a: SpatialAction) {
        let side = &mut self.sides[self.cur];
        as_player(side.player, || side.answer(&self.w, a));
        self.run();
    }

    /// Side `s`'s reward since its last one (its end part included once it is done).
    pub fn take_reward(&mut self, s: usize) -> f32 {
        let t = self.w.tick;
        self.sides[s].take_reward(t)
    }

    /// Reward of the open question's side since its previous question; `None` on its first
    /// question (which only starts its count).
    pub fn ask_reward(&mut self) -> Option<f32> {
        let s = self.cur;
        let first = self.sides[s].last.is_none();
        let r = self.take_reward(s);
        (!first).then_some(r)
    }

    pub fn episode(&self, s: usize) -> Episode {
        self.sides[s].episode(self.w.tick)
    }

    pub fn score(&self, s: usize) -> f32 {
        self.sides[s].score(self.w.tick)
    }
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


/// The script's result per (map, n), one value per side: seconds to Tool Age, food at the
/// click, idle villager-seconds (both sides played by the script on the same map).
pub struct Base {
    pub times: HashMap<(u64, usize), [f32; SIDES]>,
    pub food: HashMap<(u64, usize), [f32; SIDES]>,
    pub idle: HashMap<(u64, usize), [f32; SIDES]>,
}

impl Base {
    /// Lines `seed,n,time0,time1,food0,food1,idle0,idle1` (other lines are ignored).
    pub fn load(path: &str) -> Self {
        let mut b = Base { times: HashMap::new(), food: HashMap::new(), idle: HashMap::new() };
        if let Ok(s) = std::fs::read_to_string(path) {
            for l in s.lines() {
                let v: Vec<&str> = l.split(',').collect();
                if v.len() != 2 + 3 * SIDES {
                    continue;
                }
                let (Ok(a), Ok(n)) = (v[0].parse::<u64>(), v[1].parse::<usize>()) else { continue };
                let f: Vec<f32> = v[2..].iter().filter_map(|x| x.parse().ok()).collect();
                if f.len() != 3 * SIDES {
                    continue;
                }
                b.times.insert((a, n), [f[0], f[1]]);
                b.food.insert((a, n), [f[2], f[3]]);
                b.idle.insert((a, n), [f[4], f[5]]);
            }
        }
        b
    }

    fn add(&mut self, f: &mut std::fs::File, k: (u64, usize), r: &ScriptRun) {
        use std::io::Write;
        writeln!(f, "{},{},{},{},{},{},{},{}", k.0, k.1, r.time[0], r.time[1], r.food[0], r.food[1], r.idle[0], r.idle[1]).unwrap();
        self.times.insert(k, r.time);
        self.food.insert(k, r.food);
        self.idle.insert(k, r.idle);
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
                self.add(&mut f, k, &r);
            }
            out.extend(r.s);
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
            self.add(&mut f, k, &r);
            out.extend(r.s);
        }
        out
    }
}

impl Samples {
    fn extend(&mut self, o: Samples) {
        self.obs.extend(o.obs);
        self.mask.extend(o.mask);
        self.verb.extend(o.verb);
        self.cell.extend(o.cell);
        self.ret.extend(o.ret);
    }
}

/// A script-vs-script game: per-side results, and every question of both sides as BC samples.
pub struct ScriptRun {
    pub time: [f32; SIDES],
    pub food: [f32; SIDES],
    pub idle: [f32; SIDES],
    pub s: Samples,
    /// Side of each sample.
    pub side: Vec<usize>,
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

/// One game with the script's picks on both sides.
pub fn script_run(seed: u64, n: usize, dat: Option<&aoe_assets::DatFile>) -> ScriptRun {
    let mut g = Game::new(seed, n, [None; SIDES], dat);
    let mut s = Samples::default();
    let mut side = Vec::new();
    let mut at = Vec::new();
    let (mut ob, mut mb) = (vec![0.0; OBS], vec![false; MASK_LEN]);
    while !g.done {
        g.obs(&mut ob, &mut mb);
        let k = g.script_pick();
        s.obs.extend_from_slice(&ob);
        s.mask.extend_from_slice(&mb);
        s.verb.push(k.verb);
        s.cell.push(k.cell);
        side.push(g.cur);
        at.push((g.w.tick, g.sides[g.cur].phi()));
        g.act(k);
    }
    let tick = g.w.tick;
    let time: [f32; SIDES] = std::array::from_fn(|i| g.sides[i].tool.unwrap_or(tick as f32 / 30.0));
    let short: [f32; SIDES] = std::array::from_fn(|i| {
        let sd = &mut g.sides[i];
        sd.base = Some(time[i]);
        sd.short() + if sd.tool.is_none() { 1.0 } else { 0.0 }
    });
    s.ret = at.iter().zip(&side).map(|(&(t, phi), &i)| t as f32 / 30.0 / 60.0 - phi - short[i]).collect();
    ScriptRun {
        time,
        food: std::array::from_fn(|i| g.sides[i].food),
        idle: std::array::from_fn(|i| g.sides[i].idle as f32 / 30.0),
        s,
        side,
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

enum WorkerMsg {
    /// Side `side` of env `env` has a question. `rew`: its reward since its previous question
    /// (`None` on its first question of a game).
    Ask { env: usize, side: usize, obs: Vec<f32>, mask: Vec<bool>, rew: Option<f32>, step_ms: f32 },
    /// Side `side` of env `env` finished its episode with last reward `rew`.
    End { env: usize, side: usize, rew: f32, ep: Episode },
}

enum WorkerCmd {
    Step { act: SpatialAction, val: f32, probs: Option<Vec<f32>> },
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

/// A question waiting for the policy.
struct Ask {
    env: usize,
    side: usize,
    obs: Vec<f32>,
    mask: Vec<bool>,
}

/// Asynchronous multi-worker environment pool for [`SpatialPpo`].
///
/// Each env (one game, [`SIDES`] sides) advances on its own OS thread; a central loop
/// micro-batches open questions onto the policy. Every (env, side) is its own trajectory
/// ("slot" `env * SIDES + side`) for variable-length GAE. A step's reward is known only at the
/// side's next question, so a step still open at the end of a rollout is carried into the next.
pub struct AsyncAgeEnv {
    n_envs: usize,
    act_tx: Vec<mpsc::Sender<WorkerCmd>>,
    req_rx: mpsc::Receiver<WorkerMsg>,
    /// Questions received after the last rollout's target: answered first in the next one.
    held: Vec<Ask>,
    /// Per slot: the step acted on whose reward is not known yet.
    open: Vec<Option<PendingStep>>,
    workers: Vec<JoinHandle<()>>,
    stream: Option<Arc<StreamHub>>,
}

impl AsyncAgeEnv {
    pub fn new(
        n_envs: usize,
        seeds: Vec<u64>,
        ns: Vec<usize>,
        base: HashMap<(u64, usize), [f32; SIDES]>,
        seed: u64,
        dat: Option<aoe_assets::DatFile>,
        stream: Option<Arc<StreamHub>>,
    ) -> Self {
        assert!(n_envs > 0 && !seeds.is_empty() && !ns.is_empty());
        let mut uniq = seeds.clone();
        uniq.sort_unstable();
        uniq.dedup();
        let templates: Arc<HashMap<u64, World>> = Arc::new(uniq.into_par_iter().map(|s| (s, start(s, dat.as_ref()))).collect());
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
                let mut game_id = 0u64;
                let mut new_game = |rng: &mut Rng| {
                    let (s, n) = (seeds[rng.below(seeds.len())], ns[rng.below(ns.len())]);
                    let b = base.get(&(s, n)).map_or([None; SIDES], |b| b.map(Some));
                    let mut g = Game::from_world(templates[&s].clone(), s, n, b);
                    if let Some(h) = &hub {
                        game_id += 1;
                        g.attach_stream(Arc::clone(h), env_id, game_id);
                    }
                    g
                };
                let mut g = new_game(&mut rng);
                let mut step_ms = 0.0f32;
                loop {
                    // Report sides that ended, start a new game when all did, then ask.
                    for s in std::mem::take(&mut g.ended) {
                        let rew = g.take_reward(s);
                        if req.send(WorkerMsg::End { env: env_id, side: s, rew, ep: g.episode(s) }).is_err() {
                            return;
                        }
                    }
                    if g.done {
                        g = new_game(&mut rng);
                        continue;
                    }
                    let rew = g.ask_reward();
                    let mut obs = vec![0.0; OBS];
                    let mut mask = vec![false; MASK_LEN];
                    g.obs(&mut obs, &mut mask);
                    if req.send(WorkerMsg::Ask { env: env_id, side: g.cur, obs, mask, rew, step_ms }).is_err() {
                        return;
                    }
                    match cmd_rx.recv() {
                        Ok(WorkerCmd::Step { act, val, probs }) => {
                            if let Some(p) = probs {
                                g.record_decision(act, val, &p);
                            }
                            let t = Instant::now();
                            g.act(act);
                            step_ms = t.elapsed().as_secs_f32() * 1e3;
                        }
                        Ok(WorkerCmd::Shutdown) | Err(_) => return,
                    }
                }
            });
            workers.push(handle);
        }

        let mut env = Self {
            n_envs,
            act_tx,
            req_rx,
            held: Vec::new(),
            open: (0..n_envs * SIDES).map(|_| None).collect(),
            workers,
            stream,
        };
        // Every env's first question (End messages cannot come before it).
        while env.held.len() < n_envs {
            match env.req_rx.recv().expect("async age worker failed at startup") {
                WorkerMsg::Ask { env: e, side, obs, mask, .. } => env.held.push(Ask { env: e, side, obs, mask }),
                WorkerMsg::End { .. } => {}
            }
        }
        env
    }

    pub fn n_envs(&self) -> usize {
        self.n_envs
    }

    /// Trajectory slots (env × side).
    pub fn n_slots(&self) -> usize {
        self.n_envs * SIDES
    }

    /// Closes open steps with a worker message; returns the question it carries, if any.
    fn handle(&mut self, msg: WorkerMsg, buf: &mut [EnvTraj], collected: &mut usize, stats: &mut CollectStats, episodes: &mut Vec<Episode>) -> Option<Ask> {
        match msg {
            WorkerMsg::Ask { env, side, obs, mask, rew, step_ms } => {
                let slot = env * SIDES + side;
                stats.max_step_ms = stats.max_step_ms.max(step_ms);
                if let Some(p) = self.open[slot].take() {
                    buf[slot].push(p, rew.unwrap_or(0.0), false);
                    *collected += 1;
                }
                Some(Ask { env, side, obs, mask })
            }
            WorkerMsg::End { env, side, rew, ep } => {
                let slot = env * SIDES + side;
                if let Some(p) = self.open[slot].take() {
                    buf[slot].push(p, rew, true);
                    *collected += 1;
                }
                episodes.push(ep);
                None
            }
        }
    }

    /// Collects at least `target_samples` finished steps with micro-batched inference. When the
    /// target is reached every env is left waiting on a question (held for the next rollout).
    pub fn collect(
        &mut self,
        ppo: &mut SpatialPpo,
        target_samples: usize,
        min_batch: usize,
        batch_wait_us: u64,
        episodes: &mut Vec<Episode>,
    ) -> (SpatialRollout, CollectStats) {
        let min_batch = min_batch.clamp(1, self.n_envs);
        let wait = Duration::from_micros(batch_wait_us);
        let mut stats = CollectStats::default();
        let slots = self.n_slots();
        let mut buf: Vec<EnvTraj> = (0..slots).map(|_| EnvTraj::default()).collect();
        let mut collected = 0usize;
        let mut in_flight = 0usize;
        let mut ready: Vec<Ask> = std::mem::take(&mut self.held);
        let (mut b_obs, mut b_mask) = (Vec::with_capacity(self.n_envs * OBS), Vec::with_capacity(self.n_envs * MASK_LEN));

        while collected < target_samples {
            if !ready.is_empty() {
                b_obs.clear();
                b_mask.clear();
                for q in &ready {
                    b_obs.extend_from_slice(&q.obs);
                    b_mask.extend_from_slice(&q.mask);
                }
                let t = Instant::now();
                let (acts, logps, vals, probs) = ppo.act_probs(&b_obs, &b_mask, false);
                stats.infer_s += t.elapsed().as_secs_f64();
                stats.infer_calls += 1;
                stats.infer_items += ready.len();
                let push_probs = self.stream.as_ref().is_some_and(|h| h.has_clients());
                for (k, q) in ready.drain(..).enumerate() {
                    let p = (q.env < crate::stream::STREAM_ENVS && q.side == 0 && push_probs).then(|| probs[k * N_VERBS..(k + 1) * N_VERBS].to_vec());
                    self.act_tx[q.env]
                        .send(WorkerCmd::Step { act: acts[k], val: vals[k], probs: p })
                        .expect("async age worker exited unexpectedly");
                    self.open[q.env * SIDES + q.side] = Some(PendingStep {
                        obs: q.obs,
                        mask: q.mask,
                        verb: acts[k].verb,
                        cell: acts[k].cell,
                        logp: logps[k],
                        val: vals[k],
                    });
                    in_flight += 1;
                }
            }
            if in_flight == 0 {
                break;
            }
            let t_wait = Instant::now();
            let mut first = true;
            let t_first = Instant::now();
            loop {
                let msg = if first {
                    first = false;
                    self.req_rx.recv().expect("async age worker exited unexpectedly")
                } else if collected < target_samples && ready.len() < min_batch && in_flight > 0 && t_first.elapsed() < wait {
                    match self.req_rx.recv_timeout(wait.saturating_sub(t_first.elapsed())) {
                        Ok(m) => m,
                        Err(mpsc::RecvTimeoutError::Timeout) => break,
                        Err(mpsc::RecvTimeoutError::Disconnected) => panic!("async age worker disconnected"),
                    }
                } else {
                    match self.req_rx.try_recv() {
                        Ok(m) => m,
                        Err(_) => break,
                    }
                };
                if let Some(q) = self.handle(msg, &mut buf, &mut collected, &mut stats, episodes) {
                    in_flight -= 1;
                    if collected < target_samples {
                        ready.push(q);
                    } else {
                        self.held.push(q);
                    }
                }
            }
            stats.sim_wait_s += t_wait.elapsed().as_secs_f64();
        }

        // Every env must end waiting on a question.
        self.held.append(&mut ready);
        if in_flight > 0 {
            let t = Instant::now();
            while in_flight > 0 {
                let msg = self.req_rx.recv().expect("async age worker exited during drain");
                if let Some(q) = self.handle(msg, &mut buf, &mut collected, &mut stats, episodes) {
                    in_flight -= 1;
                    self.held.push(q);
                }
            }
            stats.drain_s += t.elapsed().as_secs_f64();
        }

        // Bootstrap per slot: the value of its waiting question, or of its open step's state.
        let mut last_val = vec![0.0f32; slots];
        for (slot, o) in self.open.iter().enumerate() {
            if let Some(p) = o {
                last_val[slot] = p.val;
            }
        }
        if !self.held.is_empty() {
            b_obs.clear();
            b_mask.clear();
            for q in &self.held {
                b_obs.extend_from_slice(&q.obs);
                b_mask.extend_from_slice(&q.mask);
            }
            let t = Instant::now();
            let v = ppo.act(&b_obs, &b_mask, true).2;
            stats.infer_s += t.elapsed().as_secs_f64();
            for (q, v) in self.held.iter().zip(v) {
                last_val[q.env * SIDES + q.side] = v;
            }
        }

        let total: usize = buf.iter().map(|b| b.rew.len()).sum();
        let mut r = SpatialRollout {
            n_envs: slots,
            env_lens: buf.iter().map(|b| b.rew.len()).collect(),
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
        for b in buf {
            r.obs.extend(b.obs);
            r.mask.extend(b.mask);
            r.verb.extend(b.verb);
            r.cell.extend(b.cell);
            r.logp.extend(b.logp);
            r.val.extend(b.val);
            r.rew.extend(b.rew);
            r.done.extend(b.done);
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
    fn both_sides_play_and_gatherers_are_reasked() {
        let mut g = Game::new(1, 12, [None; SIDES], None);
        let (mut reasks, mut asks) = ([0; SIDES], [0; SIDES]);
        while !g.done {
            let m = g.cur_mask();
            if g.asking_reask() {
                reasks[g.cur] += 1;
                assert!(m[Verb::Keep as usize] && !m[Verb::Wait as usize] && !m[Verb::Scout as usize]);
            } else {
                assert!(!m[Verb::Keep as usize], "Keep only on a re-ask");
            }
            asks[g.cur] += 1;
            let a = g.script_pick();
            g.act(a);
        }
        let tools: Vec<Option<f32>> = g.sides.iter().map(|s| s.tool).collect();
        eprintln!("questions {asks:?}, re-asks {reasks:?}, Tool Age {tools:?}");
        for s in 0..SIDES {
            assert!(asks[s] > 10 && reasks[s] > 5, "side {s}: {} questions, {} re-asks", asks[s], reasks[s]);
            assert!(g.sides[s].tool.is_some(), "side {s} did not reach Tool Age");
        }
    }

    #[test]
    fn an_age_game_replays_without_diverging() {
        let mut g = Game::new(2, 12, [None; SIDES], None);
        while !g.done && g.w.tick < 30 * 60 * 4 {
            let a = g.script_pick();
            g.act(a);
        }
        let rep = g.rec.clone().unwrap();
        let mut w = World::new(rep.config.clone(), None);
        let mut p = aoe_core::replay::Player::new(&rep);
        while !p.finished(&w) {
            p.step(&mut w).unwrap_or_else(|t| panic!("replay diverged at tick {t}"));
        }
        assert_eq!(w.state_digest(), g.w.state_digest());
    }

    #[test]
    fn reward_matches_script_run_returns() {
        let sr = script_run(1, 12, None);
        assert!(!sr.s.verb.is_empty());
        let mut g = Game::new(1, 12, sr.time.map(Some), None);
        let mut rews: Vec<Vec<f32>> = vec![Vec::new(); SIDES];
        let mut order = Vec::new();
        while !g.done {
            if let Some(r) = g.ask_reward() {
                rews[g.cur].push(r);
            }
            order.push(g.cur);
            let a = g.script_pick();
            g.act(a);
            for s in std::mem::take(&mut g.ended) {
                let r = g.take_reward(s);
                rews[s].push(r);
            }
        }
        assert_eq!(order, sr.side, "same questions in the same order");
        for s in 0..SIDES {
            let ret: Vec<f32> = sr.s.ret.iter().zip(&sr.side).filter(|&(_, &i)| i == s).map(|(&r, _)| r).collect();
            assert_eq!(rews[s].len(), ret.len(), "side {s}");
            for j in 0..ret.len() {
                let suffix: f32 = rews[s][j..].iter().sum();
                assert!((suffix - ret[j]).abs() < 1e-4, "side {s} step {j}: suffix {suffix} != ret {}", ret[j]);
            }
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
    fn async_age_env_collects_both_sides() {
        use crate::ppo::PpoConfig;
        use burn::tensor::Device;

        let cfg = PpoConfig { hidden: 16, n_steps: 4, epochs: 1, minibatch: 4, seed: 5, ..Default::default() };
        let mut ppo = SpatialPpo::new(cfg, SCALAR_OBS, GRID_C, GRID, N_VERBS, Verb::BuildBS as usize, Verb::BuildBG as usize, Device::flex());
        let mut env = AsyncAgeEnv::new(3, vec![1, 2], vec![12], HashMap::new(), 7, None, None);
        let mut eps = Vec::new();
        // Steps per slot over all rollouts: one rollout of 40 steps may miss a side by timing.
        let mut per_slot = vec![0usize; 3 * SIDES];
        for _ in 0..3 {
            let (r, _) = env.collect(&mut ppo, 40, 2, 1000, &mut eps);
            per_slot.iter_mut().zip(&r.env_lens).for_each(|(a, b)| *a += b);
            let n = r.rew.len();
            assert_eq!(r.n_envs, 3 * SIDES);
            assert_eq!(r.env_lens.len(), 3 * SIDES);
            assert_eq!(r.env_lens.iter().sum::<usize>(), n);
            assert!(n >= 40, "collected {n} < 40");
            assert_eq!(r.obs.len(), n * OBS);
            assert_eq!(r.mask.len(), n * MASK_LEN);
            assert_eq!(r.last_val.len(), 3 * SIDES);
            let upd = ppo.update(&r);
            assert!(upd.policy_loss.is_finite() && upd.value_loss.is_finite());
        }
        assert!(per_slot.iter().all(|&n| n > 0), "every side of every env has steps: {per_slot:?}");
    }
}
