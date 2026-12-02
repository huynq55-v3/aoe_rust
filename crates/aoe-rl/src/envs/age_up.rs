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
use crate::stream::{DecisionInfo, StreamHub};
use crate::vecenv::Episode;
use aoe_core::{CivChoice, CivId, EntityId, MapSize, MapType, World};
use aoe_env::scenario::two_side_config;
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;

pub const OBS: usize = SCALAR_OBS + GRID_OBS;
pub const ACT: usize = N_VERBS;

/// A villager left free is asked again after this many frames (2 s).
const ASK_AGAIN: u64 = 60;
/// Periodic build check while all villagers are busy and wood >= 120 (10 s).
const BUILD_ASK_INTERVAL: u64 = 300;
/// Seconds past the script's time an episode may run.
pub const SLACK: f32 = 180.0;
/// Food wanted at Tool Age, and how much missing weighs a minute.
pub const FOOD_GOAL: f32 = 500.0;
pub const FOOD_PER_UNIT: f32 = 300.0;
/// Shaping: minutes per resource gathered.
pub const SHAPE: f32 = 1.0 / 400.0;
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
        s.civ = CivChoice::Fixed(CivId::Greek);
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
    /// Tick and potential at the last step (shaping).
    last_tick: u64,
    last_phi: f32,
    pub done: bool,
    stream: Option<Arc<StreamHub>>,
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
            build_only: false,
            last_build_ask: 0,
            prev_afford_120: false,
            asked: HashMap::new(),
            base,
            tool: None,
            food: 0.0,
            idle: 0,
            steps: 0,
            last_tick: 0,
            last_phi: 0.0,
            done: false,
            stream: None,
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

    pub fn attach_stream(&mut self, hub: Arc<StreamHub>, game_id: u64) {
        self.game_id = game_id;
        self.log_sent = 0;
        self.last_decision = None;
        hub.push_meta(game_id, self.seed, self.n, self.base, &self.w);
        if hub.has_clients() {
            hub.push_frame(game_id, &self.w, &self.sk, 0, None);
            self.log_sent = self.sk.log.len();
        }
        self.stream = Some(hub);
    }

    pub fn pending_script_pick(&self) -> Option<SpatialAction> {
        (!self.done && (self.build_only || !self.pending.is_empty())).then(|| self.script_pick())
    }

    pub fn set_decision(&mut self, d: DecisionInfo) {
        self.last_decision = Some(d);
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

    /// Runs the world until a decision is needed (free villager or build check) or the game ends.
    fn run(&mut self) {
        loop {
            self.pending.retain(|&v| self.sk.free.contains(&v) && self.w.entity(v).is_some());
            while !self.pending.is_empty() {
                let m = self.sk.full_mask(&self.w, &self.belief, false);
                if Self::has_decision(&m) {
                    self.build_only = false;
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
                    return;
                }
                self.build_only = false;
            }

            let now = std::mem::take(&mut self.cmds);
            self.w.step(&now);
            self.belief.update(&self.w);
            let mut ctx = Ctx::new(&mut self.w, P1, &mut self.cmds, &mut self.emit_stats);
            let st = self.sk.step(&mut ctx, &self.belief);
            // Free villagers (no job, or Wait) are idle.
            self.idle += self.sk.free.len() as u64;
            if self.track_deaths && self.w.tick % 10 == 0 {
                self.check_deaths();
            }
            if st == Status::Done {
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
                hub.push_frame(self.game_id, &self.w, &self.sk, self.log_sent, self.last_decision.as_ref());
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

    fn give(&mut self, v: Option<EntityId>, a: SpatialAction) {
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
        (g.food + g.wood) * SHAPE
    }

    pub fn obs(&self, o: &mut [f32], m: &mut [bool]) {
        self.sk.write_obs(&self.w, &self.belief, self.build_only, o);
        m.copy_from_slice(&self.sk.full_mask(&self.w, &self.belief, self.build_only));
    }

    /// The script's action for the current question (`build_only` or pending villager).
    pub fn script_pick(&self) -> SpatialAction {
        let m = self.sk.full_mask(&self.w, &self.belief, self.build_only);
        let v = (!self.build_only).then(|| self.pending[0]);
        self.sk.script_action(&self.w, &self.belief, v, &m)
    }

    /// Applies decision `a`, then advances to the next question.
    pub fn act(&mut self, a: SpatialAction) {
        self.steps += 1;
        if self.build_only {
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
            if self.tool.is_none() {
                r -= 1.0;
            }
        }
        r
    }

    pub fn short(&self) -> f32 {
        if self.tool.is_some() { (FOOD_GOAL - self.food).max(0.0) / FOOD_PER_UNIT } else { FOOD_GOAL / FOOD_PER_UNIT }
    }

    /// A game's score (the sum of its rewards): time vs the script (minutes) less the food short of 500.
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
            g0.attach_stream(hub, id);
        }
    }

    pub fn record_env0_decision(&mut self, a: SpatialAction, val: f32, verb_probs: &[f32], mask: &[bool]) {
        if self.stream.as_ref().is_some_and(|h| h.has_clients())
            && let Some(g0) = self.games.first_mut()
        {
            let script = g0.pending_script_pick().map(|s| s.verb);
            let t = (g0.w.tick / 30) as u32;
            let cell = Verb::from_index(a.verb)
                .is_spatial()
                .then(|| cell_center(g0.w.map.width, g0.w.map.height, a.cell))
                .map(|p| (p.x, p.y));
            g0.set_decision(DecisionInfo {
                t,
                act: a.verb,
                cell,
                script,
                val,
                probs: verb_probs.to_vec(),
                mask: mask[..N_VERBS].to_vec(),
            });
        }
    }

    pub fn reset_spatial(&mut self, obs: &mut [f32], mask: &mut [bool]) {
        for (i, g) in self.games.iter().enumerate() {
            g.obs(&mut obs[i * OBS..(i + 1) * OBS], &mut mask[i * MASK_LEN..(i + 1) * MASK_LEN]);
        }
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
            .map(|((g, &a), &(s, n))| {
                g.act(a);
                let r = g.take_reward();
                if !g.done {
                    return (r, None);
                }
                let total = g.score();
                let fin = (Episode { ret: total, len: g.w.tick as u32 / 30, success: g.tool.is_some() }, (g.seed, g.n, g.tool, total));
                *g = Game::from_world(templates[&s].clone(), s, n, base.get(&(s, n)).copied());
                (r, Some(fin))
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
            self.games[i].obs(&mut obs[i * OBS..(i + 1) * OBS], &mut mask[i * MASK_LEN..(i + 1) * MASK_LEN]);
        }
        if done.first() == Some(&true)
            && let Some(hub) = self.stream.clone()
            && let Some(g0) = self.games.first_mut()
        {
            let id = self.next_game_id;
            self.next_game_id += 1;
            g0.attach_stream(hub, id);
            g0.obs(&mut obs[..OBS], &mut mask[..MASK_LEN]);
        }
        eps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
