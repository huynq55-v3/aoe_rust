//! Multi-agent environments over `aoe_core::World` for RL (docs/RL_DESIGN.md §3).
//!
//! * Exactly two sides, 2..=8 players. Sides use teams 2 and 3 (team 1 means "no team" to
//!   the map generator, `rmm.rs:3187`, but "all allies" to `is_hostile`).
//! * Every player is `is_human = true`, so unit AI keeps the orders it is given.
//! * One controller per player: `Rl` (actions come from the caller), `Script`
//!   (`ScriptedAi`), or `Idle` (nothing).
//! * One env step = `frame_skip` world ticks. RL actions are applied on the first tick only,
//!   and only those with `World::check_command(..).allowed()` (plus `Stop`); everything
//!   else, including command kinds without a mask, is counted and dropped (a rejected
//!   command still re-tasks the listed units in `World::step`).
//! * Reward per player, shared by its side: Δ(side kill_value − side loss_value) /
//!   `value_scale`, plus ±1 when a side wins.

pub mod policy;
pub mod scenario;

use aoe_assets::DatFile;
use aoe_core::{Command, PlayerId, ScriptedAi, World};
use rayon::prelude::*;
use std::sync::Arc;

pub use scenario::Scenario;

pub const MAX_PLAYERS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Controller {
    Rl,
    Script,
    Idle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    A,
    B,
}

impl Side {
    pub fn team(self) -> u8 {
        match self {
            Side::A => 2,
            Side::B => 3,
        }
    }
}

#[derive(Debug, Clone)]
pub struct EnvConfig {
    pub scenario: Scenario,
    pub frame_skip: u32,
    /// Episode is truncated after this many game seconds.
    pub max_secs: u32,
    pub value_scale: f32,
}

/// Outcome of one env step.
#[derive(Debug, Clone, Default)]
pub struct StepResult {
    /// Indexed by player id (0 = Gaia, always 0).
    pub rewards: Vec<f32>,
    pub done: bool,
    /// Done because of `max_secs` (bootstrap the value), not a terminal state.
    pub truncated: bool,
    pub winner: Option<Side>,
    /// RL commands dropped by the mask this step, per player.
    pub dropped: Vec<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct EpisodeSummary {
    pub seed: u64,
    pub ticks: u64,
    pub winner: Option<Side>,
    pub returns: Vec<f32>,
}

#[derive(Clone)]
pub struct Env {
    pub cfg: EnvConfig,
    pub world: World,
    pub seed: u64,
    sides: Vec<Option<Side>>,
    controllers: Vec<Option<Controller>>,
    scripts: Vec<Option<ScriptedAi>>,
    last_score: Vec<f32>,
    returns: Vec<f32>,
    /// Total RL commands sent / dropped this episode.
    pub sent: u64,
    pub dropped_total: u64,
}

impl Env {
    pub fn new(cfg: EnvConfig, seed: u64, dat: Option<&DatFile>) -> Self {
        let built = cfg.scenario.build(seed, dat);
        let n = built.world.players.len();
        let mut sides = vec![None; n];
        let mut controllers = vec![None; n];
        let mut scripts = vec![None; n];
        for (i, (side, ctl)) in built.slots.iter().enumerate() {
            let pi = i + 1;
            sides[pi] = Some(*side);
            controllers[pi] = Some(*ctl);
            if *ctl == Controller::Script {
                scripts[pi] = Some(ScriptedAi::new(PlayerId(pi as u8)));
            }
        }
        let mut env = Env {
            cfg,
            world: built.world,
            seed,
            sides,
            controllers,
            scripts,
            last_score: vec![0.0; n],
            returns: vec![0.0; n],
            sent: 0,
            dropped_total: 0,
        };
        env.last_score = (0..n).map(|pi| env.side_score(pi)).collect();
        env
    }

    pub fn num_players(&self) -> usize {
        self.world.players.len() - 1
    }

    pub fn side_of(&self, p: PlayerId) -> Option<Side> {
        self.sides.get(p.0 as usize).copied().flatten()
    }

    pub fn controller(&self, p: PlayerId) -> Option<Controller> {
        self.controllers.get(p.0 as usize).copied().flatten()
    }

    /// Players driven by the caller.
    pub fn rl_players(&self) -> impl Iterator<Item = PlayerId> + '_ {
        (1..self.world.players.len())
            .filter(|&pi| self.controllers[pi] == Some(Controller::Rl))
            .map(|pi| PlayerId(pi as u8))
    }

    fn side_score(&self, pi: usize) -> f32 {
        let Some(side) = self.sides[pi] else { return 0.0 };
        let mut s = 0.0;
        for (qi, q) in self.world.players.iter().enumerate() {
            if self.sides.get(qi).copied().flatten() == Some(side) {
                s += q.stats.kill_value + q.stats.converted_value - q.stats.loss_value;
            }
        }
        s
    }

    /// Applies `actions` (RL players only; others are ignored) and advances `frame_skip`
    /// ticks.
    pub fn step(&mut self, actions: &[(PlayerId, Command)]) -> StepResult {
        let n = self.world.players.len();
        let mut dropped = vec![0u32; n];
        let mut first: Vec<(PlayerId, Command)> = Vec::with_capacity(actions.len());
        for (p, cmd) in actions {
            if self.controller(*p) != Some(Controller::Rl) {
                continue;
            }
            self.sent += 1;
            match self.world.check_command(*p, cmd) {
                Some(c) if c.allowed() => first.push((*p, cmd.clone())),
                // Default deny: kinds without a mask (AttackGround, Heal, ...) are dropped,
                // since `World::step` re-tasks listed units even for a rejected command.
                // `Stop` is always valid and only touches the player's own units.
                None if matches!(cmd, Command::Stop { .. }) => first.push((*p, cmd.clone())),
                _ => {
                    dropped[p.0 as usize] += 1;
                    self.dropped_total += 1;
                }
            }
        }
        for t in 0..self.cfg.frame_skip {
            let mut cmds = if t == 0 { std::mem::take(&mut first) } else { Vec::new() };
            for s in self.scripts.iter_mut().flatten() {
                cmds.extend(s.decide(&self.world));
            }
            self.world.step(&cmds);
            if self.terminal().is_some() {
                break;
            }
        }
        let mut rewards = vec![0.0; n];
        for pi in 1..n {
            let s = self.side_score(pi);
            rewards[pi] = (s - self.last_score[pi]) / self.cfg.value_scale;
            self.last_score[pi] = s;
        }
        let winner = self.terminal().flatten();
        let ended = self.terminal().is_some();
        if let Some(w) = winner {
            for pi in 1..n {
                if let Some(s) = self.sides[pi] {
                    rewards[pi] += if s == w { 1.0 } else { -1.0 };
                }
            }
        }
        let truncated = !ended && self.world.clock.world_time_ms as u64 >= self.cfg.max_secs as u64 * 1000;
        for pi in 1..n {
            self.returns[pi] += rewards[pi];
        }
        StepResult { rewards, done: ended || truncated, truncated, winner, dropped }
    }

    /// `Some(winner)` when the episode has ended: by the engine's victory or the scenario's
    /// own end rule.
    fn terminal(&self) -> Option<Option<Side>> {
        if let Some(w) = self.world.winner {
            return Some(self.side_of(w));
        }
        self.cfg.scenario.terminal(&self.world, &self.sides)
    }

    pub fn summary(&self) -> EpisodeSummary {
        EpisodeSummary {
            seed: self.seed,
            ticks: self.world.tick,
            winner: self.terminal().flatten(),
            returns: self.returns.clone(),
        }
    }
}

/// A batch of envs stepped in parallel. Env `i` of episode `k` uses seed
/// `base_seed + k * len + i`, so results do not depend on the thread count.
pub struct EnvPool {
    pub envs: Vec<Env>,
    episodes: Vec<u64>,
    base_seed: u64,
    cfg: EnvConfig,
    dat: Option<Arc<DatFile>>,
    pub finished: Vec<EpisodeSummary>,
}

impl EnvPool {
    pub fn new(cfg: EnvConfig, n: usize, base_seed: u64, dat: Option<Arc<DatFile>>) -> Self {
        let envs = (0..n)
            .into_par_iter()
            .map(|i| Env::new(cfg.clone(), base_seed + i as u64, dat.as_deref()))
            .collect();
        EnvPool { envs, episodes: vec![0; n], base_seed, cfg, dat, finished: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.envs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.envs.is_empty()
    }

    /// Steps every env with its actions (`actions[i]` for env `i`). Envs that finish are
    /// summarized into `finished` and reset. Returns the step results before the reset.
    pub fn step(&mut self, actions: &[Vec<(PlayerId, Command)>]) -> Vec<StepResult> {
        assert_eq!(actions.len(), self.envs.len());
        let n = self.envs.len() as u64;
        let base = self.base_seed;
        let cfg = &self.cfg;
        let dat = self.dat.as_deref();
        let out: Vec<(StepResult, Option<EpisodeSummary>)> = self
            .envs
            .par_iter_mut()
            .zip(self.episodes.par_iter_mut())
            .zip(actions.par_iter())
            .enumerate()
            .map(|(i, ((env, ep), act))| {
                let r = env.step(act);
                let mut sum = None;
                if r.done {
                    sum = Some(env.summary());
                    *ep += 1;
                    *env = Env::new(cfg.clone(), base + *ep * n + i as u64, dat);
                }
                (r, sum)
            })
            .collect();
        let mut results = Vec::with_capacity(out.len());
        for (r, s) in out {
            if let Some(s) = s {
                self.finished.push(s);
            }
            results.push(r);
        }
        results
    }
}
