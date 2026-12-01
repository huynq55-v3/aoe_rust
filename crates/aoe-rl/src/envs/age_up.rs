//! RL `LênĐời2`, v1: the policy gives each free villager its job (`skills::age::Job`);
//! the script (`skills::age::AgeUp`) does everything else (TC, houses, Tool Age buildings,
//! hunts started from the woodcutters, the elephant, clicking the age).
//!
//! * A real 1v1 start as in `bench_age` (Tiny or Small, Hill Country or Highland, Greek,
//!   the enemy doing nothing); `n` (the villagers to make) is an input, in the observation.
//! * A step: the job of one free villager. Between steps the world runs until a villager is
//!   free (one that was given Wait, or whose job could not start, is asked again after
//!   `ASK_AGAIN` frames).
//! * Reward, at the end only: (script's time − own time) / 60 on the same map and `n`
//!   (`Base`), so maps that are slow for everyone do not weigh. Stopped at the script's time
//!   plus `SLACK` seconds (reward as if it ended then, less 1).

use crate::rng::Rng;
use crate::skills::age::{AgeUp, FEATURES, Job};
use crate::skills::{Cmds, Status};
use crate::vecenv::{Episode, VecEnv};
use aoe_core::{CivChoice, CivId, EntityId, MapSize, MapType, World};
use aoe_env::scenario::two_side_config;
use rayon::prelude::*;
use std::collections::HashMap;

pub const OBS: usize = FEATURES;
pub const ACT: usize = Job::ALL.len();
/// A villager left free is asked again after this many frames (2 s).
const ASK_AGAIN: u64 = 60;
/// Seconds past the script's time an episode may run.
pub const SLACK: f32 = 180.0;
/// Hard cap without a base (30 game minutes, as `bench_age`).
const MAX_FRAMES: u64 = 30 * 60 * 30;

/// The `bench_age` start for map `seed`.
pub fn start(seed: u64, dat: Option<&aoe_assets::DatFile>) -> World {
    let size = if seed % 2 == 0 { MapSize::Tiny } else { MapSize::Small };
    let mut cfg = two_side_config(size, 1, 1, seed);
    cfg.map_type = [MapType::HillCountry, MapType::Highland][(seed / 2 % 2) as usize];
    for s in &mut cfg.players {
        s.civ = CivChoice::Fixed(CivId::Greek);
    }
    World::new(cfg, dat)
}

/// One game.
pub struct Game {
    pub w: World,
    pub sk: AgeUp,
    cmds: Cmds,
    pub seed: u64,
    pub n: usize,
    /// Free villagers still to be given a job this frame.
    pending: Vec<EntityId>,
    asked: HashMap<EntityId, u64>,
    /// The script's time on this map and `n` (seconds), if known.
    pub base: Option<f32>,
    /// Seconds to Tool Age when done (None: stopped).
    pub tool: Option<f32>,
    pub done: bool,
}

impl Game {
    pub fn new(seed: u64, n: usize, base: Option<f32>, dat: Option<&aoe_assets::DatFile>) -> Self {
        let w = start(seed, dat);
        let mut sk = AgeUp::new(&w, n);
        sk.external = true;
        let mut g = Game { w, sk, cmds: Vec::new(), seed, n, pending: Vec::new(), asked: HashMap::new(), base, tool: None, done: false };
        g.run();
        g
    }

    fn cap(&self) -> u64 {
        self.base.map_or(MAX_FRAMES, |b| ((b + SLACK) * 30.0) as u64)
    }

    /// Runs the world until a free villager needs a job or the game ends.
    fn run(&mut self) {
        loop {
            self.pending.retain(|&v| self.sk.free.contains(&v) && self.w.entity(v).is_some());
            if !self.pending.is_empty() {
                return;
            }
            let now = std::mem::take(&mut self.cmds);
            self.w.step(&now);
            let st = self.sk.tick(&mut self.w, &mut self.cmds);
            if st == Status::Done {
                self.tool = self.sk.tool_at.map(|t| t as f32 / 30.0);
                self.done = true;
                return;
            }
            if st == Status::Failed || self.w.tick >= self.cap() {
                self.done = true;
                return;
            }
            let t = self.w.tick;
            self.pending = self.sk.free.iter().copied().filter(|v| self.asked.get(v).is_none_or(|&a| t >= a + ASK_AGAIN)).collect();
        }
    }

    pub fn obs(&self, o: &mut [f32], m: &mut [bool]) {
        o.copy_from_slice(&self.sk.features(&self.w));
        m.copy_from_slice(&self.sk.options(&self.w));
    }

    /// The script's job for the villager being asked.
    pub fn script_pick(&self) -> usize {
        let need = self.sk.wood_still_needed(&self.w) > 0.0;
        self.sk.script_job(&self.w, self.pending[0], need).0 as usize
    }

    /// Gives the villager being asked job `a`, then runs to the next question.
    pub fn act(&mut self, a: usize) {
        let v = self.pending.remove(0);
        self.asked.insert(v, self.w.tick);
        self.sk.apply(&self.w, v, Job::ALL[a], "");
        // Given a job: no longer free (the next questions see the counts with it).
        if Job::ALL[a] != Job::Wait {
            self.sk.free.retain(|&x| x != v);
        }
        self.run();
    }

    /// The end reward (0 before the end, or without a base).
    pub fn reward(&self) -> f32 {
        let Some(b) = self.base else { return 0.0 };
        match self.tool {
            Some(t) => (b - t) / 60.0,
            None => -SLACK / 60.0 - 1.0,
        }
    }
}

/// The script's time per (map, n): `script_time` runs the env with the script's picks
/// (its one frame later start of a job included), cached in a CSV.
pub struct Base {
    pub times: HashMap<(u64, usize), f32>,
}

impl Base {
    pub fn load(path: &str) -> Self {
        let mut times = HashMap::new();
        if let Ok(s) = std::fs::read_to_string(path) {
            for l in s.lines() {
                let v: Vec<&str> = l.split(',').collect();
                if let [a, b, c] = v[..]
                    && let (Ok(a), Ok(b), Ok(c)) = (a.parse(), b.parse(), c.parse())
                {
                    times.insert((a, b), c);
                }
            }
        }
        Base { times }
    }

    /// Fills in the missing (map, n) pairs (in parallel), appends them to `path`, and
    /// returns the samples of those runs (obs, mask, script pick) for behaviour cloning.
    pub fn fill(&mut self, path: &str, pairs: &[(u64, usize)], dat: Option<&aoe_assets::DatFile>) -> (Vec<f32>, Vec<bool>, Vec<usize>) {
        let todo: Vec<(u64, usize)> = pairs.iter().copied().filter(|p| !self.times.contains_key(p)).collect();
        let runs: Vec<((u64, usize), f32, Vec<f32>, Vec<bool>, Vec<usize>)> = todo
            .par_iter()
            .map(|&(seed, n)| {
                let (t, o, m, a) = script_run(seed, n, dat);
                ((seed, n), t, o, m, a)
            })
            .collect();
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
        let (mut o, mut m, mut a) = (Vec::new(), Vec::new(), Vec::new());
        for (k, t, ro, rm, ra) in runs {
            use std::io::Write;
            writeln!(f, "{},{},{t}", k.0, k.1).unwrap();
            self.times.insert(k, t);
            o.extend(ro);
            m.extend(rm);
            a.extend(ra);
        }
        (o, m, a)
    }
}

/// One game with the script's picks: (seconds to Tool Age, or the 30 min cap; samples).
pub fn script_run(seed: u64, n: usize, dat: Option<&aoe_assets::DatFile>) -> (f32, Vec<f32>, Vec<bool>, Vec<usize>) {
    let mut g = Game::new(seed, n, None, dat);
    let (mut o, mut m, mut a) = (Vec::new(), Vec::new(), Vec::new());
    let (mut ob, mut mb) = (vec![0.0; OBS], vec![false; ACT]);
    while !g.done {
        g.obs(&mut ob, &mut mb);
        let k = g.script_pick();
        o.extend_from_slice(&ob);
        m.extend_from_slice(&mb);
        a.push(k);
        g.act(k);
    }
    (g.tool.unwrap_or(MAX_FRAMES as f32 / 30.0), o, m, a)
}

/// Batched games for PPO: each env plays maps drawn from `seeds` with `n` from `ns`.
pub struct AgeEnv {
    pub games: Vec<Game>,
    seeds: Vec<u64>,
    ns: Vec<usize>,
    pub base: HashMap<(u64, usize), f32>,
    rng: Rng,
    dat: Option<aoe_assets::DatFile>,
    /// (seed, n, seconds to Tool Age or None, reward) of finished games.
    pub results: Vec<(u64, usize, Option<f32>, f32)>,
}

impl AgeEnv {
    pub fn new(n_envs: usize, seeds: Vec<u64>, ns: Vec<usize>, base: HashMap<(u64, usize), f32>, seed: u64, dat: Option<aoe_assets::DatFile>) -> Self {
        let mut rng = Rng::new(seed);
        let picks: Vec<(u64, usize)> = (0..n_envs).map(|_| (seeds[rng.below(seeds.len())], ns[rng.below(ns.len())])).collect();
        let games = picks.par_iter().map(|&(s, n)| Game::new(s, n, base.get(&(s, n)).copied(), dat.as_ref())).collect();
        AgeEnv { games, seeds, ns, base, rng, dat, results: Vec::new() }
    }
}

impl VecEnv for AgeEnv {
    fn n_envs(&self) -> usize {
        self.games.len()
    }
    fn obs_dim(&self) -> usize {
        OBS
    }
    fn n_actions(&self) -> usize {
        ACT
    }
    fn reset(&mut self, obs: &mut [f32], mask: &mut [bool]) {
        for (i, g) in self.games.iter().enumerate() {
            g.obs(&mut obs[i * OBS..(i + 1) * OBS], &mut mask[i * ACT..(i + 1) * ACT]);
        }
    }
    fn step(&mut self, act: &[usize], obs: &mut [f32], mask: &mut [bool], rew: &mut [f32], done: &mut [bool]) -> Vec<Episode> {
        // New maps for the games that end this step, drawn up front (one rng).
        let next: Vec<(u64, usize)> = (0..self.games.len()).map(|_| (self.seeds[self.rng.below(self.seeds.len())], self.ns[self.rng.below(self.ns.len())])).collect();
        let (base, dat) = (&self.base, self.dat.as_ref());
        let out: Vec<Option<(Episode, (u64, usize, Option<f32>, f32))>> = self
            .games
            .par_iter_mut()
            .zip(act.par_iter())
            .zip(next.par_iter())
            .map(|((g, &a), &(s, n))| {
                g.act(a);
                if !g.done {
                    return None;
                }
                let r = g.reward();
                let fin = (Episode { ret: r, len: g.w.tick as u32 / 30, success: g.tool.is_some() }, (g.seed, g.n, g.tool, r));
                *g = Game::new(s, n, base.get(&(s, n)).copied(), dat);
                Some(fin)
            })
            .collect();
        let mut eps = Vec::new();
        for (i, o) in out.into_iter().enumerate() {
            match o {
                Some((ep, res)) => {
                    rew[i] = ep.ret;
                    done[i] = true;
                    eps.push(ep);
                    self.results.push(res);
                }
                None => {
                    rew[i] = 0.0;
                    done[i] = false;
                }
            }
            self.games[i].obs(&mut obs[i * OBS..(i + 1) * OBS], &mut mask[i * ACT..(i + 1) * ACT]);
        }
        eps
    }
}
