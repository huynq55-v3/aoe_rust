//! M0.5 arena on the real engine: one Scout must reach a target tile 6–15 tiles away on a
//! Tiny map with its trees, mines and bushes as obstacles.
//!
//! * Actions (9): 0 = keep going, 1..=8 = Move 3 tiles in one of 8 directions. A direction
//!   is masked when its destination tile is not walkable.
//! * Observation (125): target offset /20 (2), distance /20, time fraction, an 11×11
//!   walkability grid centred on the Scout's tile (as the local map of §4). No absolute
//!   position: with it the net memorised the training maps (69% on unseen maps).
//! * One decision = 10 ticks (0.33 s). Success: within 1.5 tiles. Limit: 90 decisions.
//! * Reward: progress (Δ distance / 3) + 2 on success − 0.005 per decision.
//! * Resets clone one of a few prebuilt template worlds (cheap) and spawn the Scout.
//!   Targets the tile pathfinder cannot reach are resampled.

use crate::rng::Rng;
use crate::vecenv::{Episode, VecEnv};
use aoe_assets::DatFile;
use aoe_core::{CivChoice, CivId, Command, EntityId, MapSize, PlayerId, UnitKind, World, find_path};
use aoe_env::scenario::{open_tile_near, two_side_config};
use glam::Vec2;
use rayon::prelude::*;

const GRID: i32 = 5; // radius: 11x11
pub const OBS: usize = 4 + 121;
pub const ACT: usize = 9;
const FRAME_SKIP: u32 = 10;
const MAX_DECISIONS: u32 = 90;
const DIRS: [(f32, f32); 8] = [(1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (-1.0, 1.0), (-1.0, 0.0), (-1.0, -1.0), (0.0, -1.0), (1.0, -1.0)];

struct One {
    world: World,
    scout: EntityId,
    target: Vec2,
    prev: f32,
    t: u32,
    ret: f32,
    rng: Rng,
    unreachable: u32,
}

pub struct ScoutGoto {
    templates: Vec<World>,
    envs: Vec<One>,
}

fn template(seed: u64, dat: Option<&DatFile>) -> World {
    let mut cfg = two_side_config(MapSize::Tiny, 1, 1, seed);
    for s in &mut cfg.players {
        s.civ = CivChoice::Fixed(CivId::Greek);
    }
    let mut w = World::new(cfg, dat);
    // Keep Gaia obstacles and P2's Town Center (so nobody is defeated).
    w.retain_entities(|e| {
        if e.owner.is_gaia() {
            !(e.kind.is_wildlife() || e.kind.is_artifact() || e.kind == UnitKind::Ruins)
        } else {
            e.owner == PlayerId(2) && e.kind == UnitKind::TownCenter
        }
    });
    w
}

impl One {
    fn reset(&mut self, templates: &[World]) {
        let mut w = templates[self.rng.below(templates.len())].clone();
        let (mw, mh) = (w.map.width as f32, w.map.height as f32);
        let start = open_tile_near(&w, Vec2::new(self.rng.range(4.0, mw - 4.0), self.rng.range(4.0, mh - 4.0)));
        self.scout = w.spawn_entity(PlayerId(1), UnitKind::Scout, start, 0, 1.0, (start.x as i32, start.y as i32));
        // Resample targets the engine's tile pathfinder cannot reach (inside tree clumps),
        // so 100% success is possible; `unreachable` counts the rejected ones.
        for _ in 0..20 {
            let ang = self.rng.range(0.0, std::f32::consts::TAU);
            let d = self.rng.range(6.0, 15.0);
            let raw = (start + Vec2::new(ang.cos(), ang.sin()) * d).clamp(Vec2::splat(3.0), Vec2::new(mw - 3.0, mh - 3.0));
            self.target = open_tile_near(&w, raw);
            let path = find_path(&w.map, start, self.target, 4000);
            if path.last().is_some_and(|p| p.distance(self.target) < 1.0) {
                break;
            }
            self.unreachable += 1;
        }
        self.world = w;
        self.prev = start.distance(self.target);
        self.t = 0;
        self.ret = 0.0;
    }

    fn pos(&self) -> Vec2 {
        self.world.entity(self.scout).map_or(Vec2::ZERO, |e| e.pos)
    }

    fn walkable(&self, p: Vec2) -> bool {
        self.world.map.is_walkable(p.x.floor() as i32, p.y.floor() as i32)
    }

    fn write(&self, obs: &mut [f32], mask: &mut [bool]) {
        let p = self.pos();
        let off = (self.target - p) / 20.0;
        obs[0] = off.x.clamp(-1.5, 1.5);
        obs[1] = off.y.clamp(-1.5, 1.5);
        obs[2] = p.distance(self.target) / 20.0;
        obs[3] = self.t as f32 / MAX_DECISIONS as f32;
        mask[0] = true;
        for (k, &(dx, dy)) in DIRS.iter().enumerate() {
            let dir = Vec2::new(dx, dy).normalize();
            mask[1 + k] = self.walkable(p + dir * 3.0);
        }
        let (cx, cy) = (p.x.floor() as i32, p.y.floor() as i32);
        let mut j = 4;
        for dy in -GRID..=GRID {
            for dx in -GRID..=GRID {
                obs[j] = self.world.map.is_walkable(cx + dx, cy + dy) as u8 as f32;
                j += 1;
            }
        }
        debug_assert_eq!(j, OBS);
    }

    /// (reward, done, success)
    fn step(&mut self, a: usize) -> (f32, bool, bool) {
        let p = self.pos();
        let cmds = if a == 0 {
            Vec::new()
        } else {
            let (dx, dy) = DIRS[a - 1];
            vec![(PlayerId(1), Command::Move { units: vec![self.scout], target: p + Vec2::new(dx, dy).normalize() * 3.0 })]
        };
        for k in 0..FRAME_SKIP {
            self.world.step(if k == 0 { &cmds } else { &[] });
        }
        self.t += 1;
        let d = self.pos().distance(self.target);
        let success = d < 1.5;
        let r = (self.prev - d) / 3.0 + if success { 2.0 } else { 0.0 } - 0.005;
        self.prev = d;
        self.ret += r;
        (r, success || self.t >= MAX_DECISIONS, success)
    }
}

impl ScoutGoto {
    pub fn new(n: usize, seed: u64, n_maps: usize, dat: Option<&DatFile>) -> Self {
        let templates: Vec<World> = (0..n_maps as u64).into_par_iter().map(|s| template(seed * 1000 + s, dat)).collect();
        let envs = (0..n)
            .map(|i| One {
                world: templates[0].clone(),
                scout: EntityId(0),
                target: Vec2::ZERO,
                prev: 0.0,
                t: 0,
                ret: 0.0,
                rng: Rng::new(seed.wrapping_mul(7919) + i as u64),
                unreachable: 0,
            })
            .collect();
        ScoutGoto { templates, envs }
    }
}

impl ScoutGoto {
    /// Targets rejected so far because the pathfinder could not reach them.
    /// (scout position, target, decisions so far, scout state) of env `i`, for debugging.
    pub fn debug_state(&self, i: usize) -> (Vec2, Vec2, u32, String) {
        let e = &self.envs[i];
        let st = e.world.entity(e.scout).map(|x| format!("{:?}", x.state)).unwrap_or_default();
        (e.pos(), e.target, e.t, st)
    }

    pub fn unreachable_targets(&self) -> u32 {
        self.envs.iter().map(|e| e.unreachable).sum()
    }
}

impl VecEnv for ScoutGoto {
    fn n_envs(&self) -> usize {
        self.envs.len()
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
        for (i, e) in self.envs.iter().enumerate() {
            e.write(&mut obs[i * OBS..(i + 1) * OBS], &mut mask[i * ACT..(i + 1) * ACT]);
        }
    }
    fn step(&mut self, act: &[usize], obs: &mut [f32], mask: &mut [bool], rew: &mut [f32], done: &mut [bool]) -> Vec<Episode> {
        let t = &self.templates;
        let out: Vec<(f32, bool, Option<Episode>)> = self
            .envs
            .par_iter_mut()
            .zip(act.par_iter())
            .map(|(e, &a)| {
                let (r, d, s) = e.step(a);
                let ep = d.then(|| Episode { ret: e.ret, len: e.t, success: s });
                if d {
                    e.reset(t);
                }
                (r, d, ep)
            })
            .collect();
        let mut eps = Vec::new();
        for (i, (r, d, ep)) in out.into_iter().enumerate() {
            rew[i] = r;
            done[i] = d;
            eps.extend(ep);
            self.envs[i].write(&mut obs[i * OBS..(i + 1) * OBS], &mut mask[i * ACT..(i + 1) * ACT]);
        }
        eps
    }
}
