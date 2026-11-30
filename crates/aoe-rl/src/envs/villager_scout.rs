//! M1a: early-game scouting with a villager (and any artifacts it captures).
//!
//! A real 1v1 start (Tiny or Small, teams 2/3, all `is_human`, Greek): P1's TC and 3
//! villagers, P2 idle. RL drives P1's first villager plus every artifact P1 owns
//! (`Artifact1` is movable; a human player takes a Gaia artifact when first seeing it,
//! `world.rs:6312`). Half of the maps have 5 artifacts (`rmm.rs:3254`).
//!
//! * Agents: `SLOTS` per env (slot 0 = the villager, 1.. = artifacts in capture order),
//!   sharing one policy. Empty slots see `active = 0` and may only take action 0.
//! * Actions (9): 0 = keep going, 1..=8 = Move 4 tiles in one of 8 directions (masked when
//!   the destination is not walkable).
//! * Observation (`OBS`), all relative to the unit and fog-honest (walkability of
//!   unexplored tiles reads 0.5, unexplored move destinations are allowed): see `write`.
//! * One decision = 15 ticks (0.5 s); episode = 3 game minutes.
//! * Reward, shared by the active slots, two levels only (docs/HIERARCHY_DRAFT.md §5): a
//!   tile seen for the first time (unexplored before) `NEW_TILE`; an explored tile under
//!   fog seen again `AGAIN_TILE`. Each tile pays once per episode (one call of the skill),
//!   so walking in and out of sight earns nothing. −3 when the villager dies.
//!   What is seen (gazelles, elephants, bushes, mines, the enemy TC) is counted for the
//!   evaluation only.
//! * Fighting back a lion (`ĐánhTrảThú`, docs/HIERARCHY_DRAFT.md): the frame the villager
//!   is bitten by a lion, the env interrupts its scouting and orders it to hunt that lion
//!   (an explicit hunt order: the engine's own fight-back restarts the throw at every bite,
//!   and does nothing while the villager walks; `bin/probe_lion.rs`). The policy's moves for
//!   it are masked until the lion is dead or leaves it; then scouting goes on. Only a
//!   fight it wins: when the lions after it would bite away its hp first (two lions, or
//!   low hp), it is left to the policy, which keeps moving.

use crate::rng::Rng;
use crate::vecenv::{Episode, VecEnv};
use aoe_assets::DatFile;
use aoe_core::{CivChoice, CivId, Command, EntityId, EntityState, FogState, MapSize, PlayerId, UnitKind, World};
use aoe_env::scenario::two_side_config;
use glam::Vec2;
use rayon::prelude::*;
use std::collections::HashSet;

pub const SLOTS: usize = 6;
pub const ACT: usize = 9;
const COARSE: i32 = 4; // cells of 4x4 tiles
const COARSE_R: i32 = 4; // 9x9 cells = 36x36 tiles
const GRID: i32 = 5; // 11x11 walkability
pub const OBS: usize = 13 + 81 + 121 + 81;
/// Reward per tile seen for the first time.
pub const NEW_TILE: f32 = 0.01;
/// Reward per explored tile under fog seen again (once per tile per episode).
pub const AGAIN_TILE: f32 = 0.0025;
const FRAME_SKIP: u32 = 15;
pub const MAX_DECISIONS: u32 = 360;
const STEP_TILES: f32 = 4.0;
const DIRS: [(f32, f32); 8] = [(1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (-1.0, 1.0), (-1.0, 0.0), (-1.0, -1.0), (0.0, -1.0), (1.0, -1.0)];
const P1: PlayerId = PlayerId(1);

pub fn discovery_value(k: UnitKind) -> f32 {
    match k {
        UnitKind::BerryBush => 0.05,
        UnitKind::GoldMine | UnitKind::StoneMine => 0.1,
        UnitKind::Gazelle => 0.03,
        UnitKind::Elephant => 0.2,
        UnitKind::TownCenter => 2.0,
        _ => 0.0,
    }
}

fn template(seed: u64, dat: Option<&DatFile>) -> World {
    let size = if seed % 2 == 0 { MapSize::Tiny } else { MapSize::Small };
    let mut cfg = two_side_config(size, 1, 1, seed);
    for s in &mut cfg.players {
        s.civ = CivChoice::Fixed(CivId::Greek);
    }
    World::new(cfg, dat)
}

#[derive(Clone)]
struct One {
    world: World,
    slots: [Option<EntityId>; SLOTS],
    tc: Vec2,
    explored: usize,
    seen: HashSet<EntityId>,
    t: u32,
    ret: f32,
    rng: Rng,
    villager_dead: bool,
    artifacts_taken: u32,
    /// Per tile: paid already this episode (seen at the start counts as paid).
    paid: Vec<bool>,
    /// Per tile: explored at the last step.
    was_explored: Vec<bool>,
    /// Explored tiles under fog seen again.
    again: usize,
    /// The lion the villager is fighting back (`fight_back`).
    fighting: Option<EntityId>,
    /// The villager's hp at the last frame.
    vil_hp: f32,
    fights: u32,
    lions_killed: u32,
    /// Commands for the first frame of the next step.
    pending: Vec<(PlayerId, Command)>,
}

impl One {
    fn reset(&mut self, templates: &[World]) {
        self.world = templates[self.rng.below(templates.len())].clone();
        let w = &self.world;
        self.tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).map_or(Vec2::ZERO, |e| e.pos);
        self.slots = [None; SLOTS];
        self.slots[0] = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::Villager).map(|e| e.id);
        self.t = 0;
        self.ret = 0.0;
        self.villager_dead = false;
        self.artifacts_taken = 0;
        self.seen.clear();
        self.explored = self.count_explored();
        self.again = 0;
        self.fighting = None;
        self.pending.clear();
        self.fights = 0;
        self.lions_killed = 0;
        self.vil_hp = self.slots[0].and_then(|id| self.world.entity(id)).map_or(0.0, |e| e.hp);
        let (mw, mh) = (self.world.map.width as i32, self.world.map.height as i32);
        let states: Vec<FogState> = (0..mh).flat_map(|y| (0..mw).map(move |x| (x, y))).map(|(x, y)| self.world.view_state(P1, x, y)).collect();
        self.paid = states.iter().map(|&f| f == FogState::Visible).collect();
        self.was_explored = states.iter().map(|&f| f != FogState::Unexplored).collect();
        self.refresh_seen();
        self.refresh_slots();
    }

    /// The scouting reward this step (`NEW_TILE`, `AGAIN_TILE`), and the counts.
    fn pay_tiles(&mut self) -> f32 {
        let (mw, mh) = (self.world.map.width as i32, self.world.map.height as i32);
        let mut r = 0.0;
        let mut explored = 0;
        for y in 0..mh {
            for x in 0..mw {
                let i = (y * mw + x) as usize;
                let f = self.world.view_state(P1, x, y);
                explored += (f != FogState::Unexplored) as usize;
                if f == FogState::Visible && !self.paid[i] {
                    self.paid[i] = true;
                    if self.was_explored[i] {
                        r += AGAIN_TILE;
                        self.again += 1;
                    } else {
                        r += NEW_TILE;
                    }
                }
                self.was_explored[i] = f != FogState::Unexplored;
            }
        }
        self.explored = explored;
        r
    }

    fn count_explored(&self) -> usize {
        let w = &self.world;
        let mut n = 0;
        for y in 0..w.map.height as i32 {
            for x in 0..w.map.width as i32 {
                n += (w.view_state(P1, x, y) != FogState::Unexplored) as usize;
            }
        }
        n
    }

    /// Notes things seen for the first time (for the evaluation).
    fn refresh_seen(&mut self) {
        for (i, e) in self.world.entities.iter().enumerate() {
            let counted = if e.owner.is_gaia() { discovery_value(e.kind) > 0.0 } else { e.owner != P1 && e.kind == UnitKind::TownCenter };
            if counted && !self.seen.contains(&e.id) && self.world.shown_to(P1, i) {
                self.seen.insert(e.id);
            }
        }
    }

    /// Drops dead / lost units, adds newly owned artifacts. Returns artifacts gained.
    fn refresh_slots(&mut self) -> u32 {
        let w = &self.world;
        let alive = |id: EntityId| w.entity(id).is_some_and(|e| e.owner == P1 && !e.is_dying());
        if let Some(v) = self.slots[0]
            && !alive(v)
        {
            self.slots[0] = None;
            self.villager_dead = true;
        }
        for s in 1..SLOTS {
            if self.slots[s].is_some_and(|id| !alive(id)) {
                self.slots[s] = None;
            }
        }
        let mut gained = 0;
        for e in w.entities.iter().filter(|e| e.owner == P1 && e.kind == UnitKind::Artifact && !e.is_dying()) {
            if self.slots.contains(&Some(e.id)) {
                continue;
            }
            if let Some(free) = (1..SLOTS).find(|&s| self.slots[s].is_none()) {
                self.slots[free] = Some(e.id);
                gained += 1;
            }
        }
        gained
    }

    /// Once a frame: the villager bitten by a lion fights it back; the fight ends when the
    /// lion is dead or no longer after the villager. Returns the command to give.
    fn fight_back(&mut self) -> Option<Command> {
        // `SCOUT_NO_FIGHT` turns it off, for comparing.
        static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *OFF.get_or_init(|| std::env::var("SCOUT_NO_FIGHT").is_ok()) {
            return None;
        }
        let vid = self.slots[0]?;
        let w = &self.world;
        let hp = w.entity(vid).filter(|e| !e.is_dying()).map(|e| e.hp)?;
        let bitten = hp < self.vil_hp;
        self.vil_hp = hp;
        if let Some(lid) = self.fighting {
            let lion = w.entity(lid).filter(|l| !l.is_dying() && !l.is_carcass && l.hp > 0.0);
            match lion {
                None => {
                    self.fighting = None;
                    self.lions_killed += 1;
                    return Some(Command::Stop { units: vec![vid] });
                }
                Some(l) if l.wildlife_aggro != Some(vid) => {
                    self.fighting = None;
                    return Some(Command::Stop { units: vec![vid] });
                }
                _ => return None,
            }
        }
        if !bitten {
            return None;
        }
        let lion = w.entities.iter().find(|l| l.kind == UnitKind::Lion && l.wildlife_aggro == Some(vid) && !l.is_dying() && !l.is_carcass)?;
        // Fight only a fight it wins: the lions after it, killed one by one at the
        // villager's rate, bite less than its hp in that time (DAT stats). Else the policy
        // keeps moving (a walking villager is left alone by the engine; lions give up).
        let after: Vec<&aoe_core::Entity> = w.entities.iter().filter(|l| l.kind == UnitKind::Lion && l.wildlife_aggro == Some(vid) && !l.is_dying() && !l.is_carcass).collect();
        let (vs, ls) = (w.stats_for(P1).get(UnitKind::Villager), w.stats_for(PlayerId::GAIA).get(UnitKind::Lion));
        let (v_dps, l_dps) = (vs.attack / vs.reload_time.max(0.1), ls.attack / ls.reload_time.max(0.1));
        let mut bites = 0.0;
        for (k, l) in after.iter().enumerate() {
            let kill = l.hp / v_dps.max(0.01);
            bites += kill * l_dps * (after.len() - k) as f32;
        }
        if bites >= hp {
            return None;
        }
        if std::env::var("SCOUT_DEBUG").is_ok() {
            let near = w.entities.iter().filter(|l| l.kind == UnitKind::Lion && !l.is_dying() && !l.is_carcass && l.pos.distance(lion.pos) < 5.0).count();
            let after = w.entities.iter().filter(|l| l.kind == UnitKind::Lion && l.wildlife_aggro == Some(vid)).count();
            eprintln!("fight t{} vil hp {hp} lions after it {after}, lions within 5 of the biter {near}", self.t);
        }
        self.fighting = Some(lion.id);
        self.fights += 1;
        Some(Command::Gather { units: vec![vid], target: lion.id })
    }

    fn active(&self) -> bool {
        self.slots.iter().any(Option::is_some)
    }

    fn write(&self, s: usize, obs: &mut [f32], mask: &mut [bool]) {
        obs.fill(0.0);
        mask.fill(false);
        mask[0] = true;
        let Some(e) = self.slots[s].and_then(|id| self.world.entity(id)) else { return };
        let w = &self.world;
        let p = e.pos;
        obs[0] = 1.0;
        obs[1] = (e.kind == UnitKind::Artifact) as u8 as f32;
        let to_tc = (self.tc - p) / 40.0;
        obs[2] = to_tc.x;
        obs[3] = to_tc.y;
        obs[4] = self.t as f32 / MAX_DECISIONS as f32;
        obs[5] = if e.max_hp > 0.0 { e.hp / e.max_hp } else { 1.0 };
        // Nearest dangerous animal the player can see.
        let danger = w
            .entities
            .iter()
            .enumerate()
            .filter(|(_, o)| matches!(o.kind, UnitKind::Lion | UnitKind::Elephant) && !o.is_dying())
            .filter(|(i, _)| w.shown_to(P1, *i))
            .map(|(_, o)| o.pos - p)
            .min_by(|a, b| a.length().total_cmp(&b.length()));
        if let Some(d) = danger {
            obs[6] = (d.x / 10.0).clamp(-1.5, 1.5);
            obs[7] = (d.y / 10.0).clamp(-1.5, 1.5);
            obs[8] = 1.0;
        }
        let friend = self
            .slots
            .iter()
            .enumerate()
            .filter(|&(k, _)| k != s)
            .filter_map(|(_, id)| id.and_then(|id| w.entity(id)))
            .map(|o| o.pos - p)
            .min_by(|a, b| a.length().total_cmp(&b.length()));
        if let Some(d) = friend {
            obs[9] = (d.x / 20.0).clamp(-1.5, 1.5);
            obs[10] = (d.y / 20.0).clamp(-1.5, 1.5);
            obs[11] = 1.0;
        }
        obs[12] = matches!(e.state, EntityState::Move(_)) as u8 as f32;
        // Coarse unexplored fraction; -1 off the map.
        let (cx, cy) = (p.x.floor() as i32, p.y.floor() as i32);
        let (mw, mh) = (w.map.width as i32, w.map.height as i32);
        let mut j = 13;
        for gy in -COARSE_R..=COARSE_R {
            for gx in -COARSE_R..=COARSE_R {
                let (x0, y0) = (cx + gx * COARSE - COARSE / 2, cy + gy * COARSE - COARSE / 2);
                let (mut un, mut tot) = (0, 0);
                for y in y0..y0 + COARSE {
                    for x in x0..x0 + COARSE {
                        if x >= 0 && y >= 0 && x < mw && y < mh {
                            tot += 1;
                            un += (w.view_state(P1, x, y) == FogState::Unexplored) as u32;
                        }
                    }
                }
                obs[j] = if tot == 0 { -1.0 } else { un as f32 / tot as f32 };
                j += 1;
            }
        }
        for dy in -GRID..=GRID {
            for dx in -GRID..=GRID {
                obs[j] = crate::envs::hunt::walk_obs(w, cx + dx, cy + dy);
                j += 1;
            }
        }
        // Coarse fraction of explored tiles under fog not yet paid (`AGAIN_TILE`); -1 off
        // the map.
        for gy in -COARSE_R..=COARSE_R {
            for gx in -COARSE_R..=COARSE_R {
                let (x0, y0) = (cx + gx * COARSE - COARSE / 2, cy + gy * COARSE - COARSE / 2);
                let (mut n, mut tot) = (0, 0);
                for y in y0..y0 + COARSE {
                    for x in x0..x0 + COARSE {
                        if x >= 0 && y >= 0 && x < mw && y < mh {
                            tot += 1;
                            n += (w.view_state(P1, x, y) == FogState::Explored && !self.paid[(y * mw + x) as usize]) as u32;
                        }
                    }
                }
                obs[j] = if tot == 0 { -1.0 } else { n as f32 / tot as f32 };
                j += 1;
            }
        }
        debug_assert_eq!(j, OBS);
        // Fighting back a lion: no moves until the fight is over.
        if s == 0 && self.fighting.is_some() {
            return;
        }
        for (k, &(dx, dy)) in DIRS.iter().enumerate() {
            let q = p + Vec2::new(dx, dy).normalize() * STEP_TILES;
            mask[1 + k] = crate::envs::hunt::walk_mask(w, q);
        }
    }

    /// `acts[s]` for each slot. Returns (reward, done).
    fn step(&mut self, acts: &[usize]) -> (f32, bool) {
        let mut cmds = Vec::new();
        for (s, &a) in acts.iter().enumerate() {
            if a == 0 || (s == 0 && self.fighting.is_some()) {
                continue;
            }
            let Some(e) = self.slots[s].and_then(|id| self.world.entity(id)) else { continue };
            let (dx, dy) = DIRS[a - 1];
            cmds.push((P1, Command::Move { units: vec![e.id], target: e.pos + Vec2::new(dx, dy).normalize() * STEP_TILES }));
        }
        // A fight-back order goes out the frame after the bite (one from the last frame of
        // the step, with the next step's commands).
        let mut next = cmds;
        next.append(&mut self.pending);
        for _ in 0..FRAME_SKIP {
            let now = std::mem::take(&mut next);
            self.world.step(&now);
            next.extend(self.fight_back().map(|c| (P1, c)));
        }
        self.pending = next;
        self.t += 1;
        let mut r = self.pay_tiles();
        self.refresh_seen();
        let was_dead = self.villager_dead;
        let gained = self.refresh_slots();
        self.artifacts_taken += gained;
        if self.villager_dead && !was_dead {
            if std::env::var("SCOUT_DEBUG").is_ok() {
                let v = self.world.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::Villager && e.is_dying());
                let by: Vec<String> = self.world.entities.iter().filter(|o| o.owner.is_gaia() && matches!(o.kind, UnitKind::Lion | UnitKind::Elephant) && v.is_some_and(|v| o.pos.distance(v.pos) < 3.0)).map(|o| format!("{:?} hp {}", o.kind, o.hp)).collect();
                eprintln!("died t{} fighting {:?}, near: {by:?}", self.t, self.fighting);
            }
            r -= 3.0;
        }
        self.ret += r;
        (r, self.t >= MAX_DECISIONS || !self.active() || self.world.winner.is_some())
    }
}

/// Per-episode outcome for evaluation.
#[derive(Debug, Clone, Copy, Default)]
pub struct ScoutOutcome {
    pub explored: usize,
    pub tiles: usize,
    pub resources_seen: usize,
    pub enemy_tc_seen: bool,
    pub artifacts: u32,
    pub villager_died: bool,
    /// Explored tiles under fog seen again.
    pub again: usize,
    /// Food sources seen: gazelles, elephants, berry bushes.
    pub gazelles: usize,
    pub elephants: usize,
    pub bushes: usize,
    /// Times the villager fought back a lion, and lions it killed.
    pub fights: u32,
    pub lions_killed: u32,
}

pub struct VillagerScout {
    templates: Vec<World>,
    envs: Vec<One>,
    pub outcomes: Vec<ScoutOutcome>,
}

impl VillagerScout {
    /// `n` envs (× `SLOTS` agents) over `n_maps` map seeds starting at `seed * 1000`.
    pub fn new(n: usize, seed: u64, n_maps: usize, dat: Option<&DatFile>) -> Self {
        let templates: Vec<World> = (0..n_maps as u64).into_par_iter().map(|s| template(seed * 1000 + s, dat)).collect();
        let proto = One {
            world: templates[0].clone(),
            slots: [None; SLOTS],
            tc: Vec2::ZERO,
            explored: 0,
            seen: HashSet::new(),
            t: 0,
            ret: 0.0,
            rng: Rng::new(0),
            villager_dead: false,
            artifacts_taken: 0,
            paid: Vec::new(),
            was_explored: Vec::new(),
            again: 0,
            fighting: None,
            vil_hp: 0.0,
            fights: 0,
            lions_killed: 0,
            pending: Vec::new(),
        };
        let envs = (0..n).map(|i| One { rng: Rng::new(seed.wrapping_mul(7919) + i as u64), ..proto.clone() }).collect();
        VillagerScout { templates, envs, outcomes: Vec::new() }
    }

    /// Read-only access for scripted baselines.
    pub fn world(&self, env: usize) -> &World {
        &self.envs[env].world
    }

    pub fn slot_unit(&self, env: usize, slot: usize) -> Option<EntityId> {
        self.envs[env].slots[slot]
    }

    fn outcome(e: &One) -> ScoutOutcome {
        let tc_seen = e.seen.iter().any(|id| e.world.entity(*id).is_some_and(|x| x.kind == UnitKind::TownCenter));
        let kind_seen = |k: UnitKind| e.seen.iter().filter(|id| e.world.entity(**id).is_some_and(|x| x.kind == k)).count();
        ScoutOutcome {
            explored: e.explored,
            tiles: e.world.map.width * e.world.map.height,
            resources_seen: e.seen.len() - tc_seen as usize,
            enemy_tc_seen: tc_seen,
            artifacts: e.artifacts_taken,
            villager_died: e.villager_dead,
            again: e.again,
            gazelles: kind_seen(UnitKind::Gazelle),
            elephants: kind_seen(UnitKind::Elephant),
            bushes: kind_seen(UnitKind::BerryBush),
            fights: e.fights,
            lions_killed: e.lions_killed,
        }
    }
}

impl VecEnv for VillagerScout {
    fn n_envs(&self) -> usize {
        self.envs.len() * SLOTS
    }
    fn obs_dim(&self) -> usize {
        OBS
    }
    fn n_actions(&self) -> usize {
        ACT
    }
    fn reset(&mut self, obs: &mut [f32], mask: &mut [bool]) {
        let t = &self.templates;
        self.envs.par_iter_mut().for_each(|e| e.reset(t));
        self.write_all(obs, mask);
    }
    fn step(&mut self, act: &[usize], obs: &mut [f32], mask: &mut [bool], rew: &mut [f32], done: &mut [bool]) -> Vec<Episode> {
        let t = &self.templates;
        let out: Vec<(f32, bool, Vec<bool>, Option<(Episode, ScoutOutcome)>)> = self
            .envs
            .par_iter_mut()
            .zip(act.par_chunks(SLOTS))
            .map(|(e, a)| {
                let active: Vec<bool> = e.slots.iter().map(Option::is_some).collect();
                let (r, d) = e.step(a);
                let fin = d.then(|| (Episode { ret: e.ret, len: e.t, success: !e.villager_dead }, Self::outcome(e)));
                if d {
                    e.reset(t);
                }
                (r, d, active, fin)
            })
            .collect();
        let mut eps = Vec::new();
        for (i, (r, d, active, fin)) in out.into_iter().enumerate() {
            for s in 0..SLOTS {
                // The reward goes to slots that acted this step.
                rew[i * SLOTS + s] = if active[s] { r } else { 0.0 };
                done[i * SLOTS + s] = d;
            }
            if let Some((ep, oc)) = fin {
                eps.push(ep);
                self.outcomes.push(oc);
            }
        }
        self.write_all(obs, mask);
        eps
    }
}

impl VillagerScout {
    fn write_all(&self, obs: &mut [f32], mask: &mut [bool]) {
        let chunks: Vec<(Vec<f32>, Vec<bool>)> = self
            .envs
            .par_iter()
            .map(|e| {
                let mut o = vec![0.0; SLOTS * OBS];
                let mut m = vec![false; SLOTS * ACT];
                for s in 0..SLOTS {
                    e.write(s, &mut o[s * OBS..(s + 1) * OBS], &mut m[s * ACT..(s + 1) * ACT]);
                }
                (o, m)
            })
            .collect();
        for (i, (o, m)) in chunks.into_iter().enumerate() {
            obs[i * SLOTS * OBS..(i + 1) * SLOTS * OBS].copy_from_slice(&o);
            mask[i * SLOTS * ACT..(i + 1) * SLOTS * ACT].copy_from_slice(&m);
        }
    }
}

/// Scripted baseline on the same observation: head for the coarse cell that pays the most
/// (unexplored tiles, and explored ones under fog not yet paid, by their rewards) (nearer cells weigh more), away from a visible lion / elephant closer
/// than 6 tiles; keep going while moving.
pub fn frontier_action(obs: &[f32], mask: &[bool]) -> usize {
    if obs[0] == 0.0 {
        return 0;
    }
    let mut goal = Vec2::ZERO;
    if obs[8] > 0.0 {
        let d = Vec2::new(obs[6], obs[7]) * 10.0;
        if d.length() < 6.0 {
            goal = -d;
        }
    }
    if goal == Vec2::ZERO {
        if obs[12] > 0.0 {
            return 0;
        }
        let mut best = (0.0f32, Vec2::ZERO);
        let mut j = 13;
        let again0 = 13 + 81 + 121;
        for gy in -COARSE_R..=COARSE_R {
            for gx in -COARSE_R..=COARSE_R {
                // What the cell pays: unexplored tiles, and explored ones under fog not yet paid.
                let u = if obs[j] < 0.0 { 0.0 } else { obs[j] + obs[again0 + j - 13] * AGAIN_TILE / NEW_TILE };
                j += 1;
                if (gx, gy) == (0, 0) || u <= 0.0 {
                    continue;
                }
                let v = Vec2::new(gx as f32, gy as f32);
                let score = u / v.length();
                if score > best.0 {
                    best = (score, v);
                }
            }
        }
        goal = best.1;
    }
    if goal == Vec2::ZERO {
        return 0;
    }
    (0..8)
        .filter(|&k| mask[1 + k])
        .max_by(|&a, &b| {
            let s = |k: usize| Vec2::new(DIRS[k].0, DIRS[k].1).normalize().dot(goal.normalize());
            s(a).total_cmp(&s(b))
        })
        .map_or(0, |k| k + 1)
}
