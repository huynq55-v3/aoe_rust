//! M1b (gazelles) and M1c (elephants): bring meat home.
//!
//! A real 1v1 start (Tiny or Small, Greek, all `is_human`), map wildlife removed, then a
//! herd spawned `dist` tiles from P1's TC in a random direction: 4–7 gazelles (M1b) or
//! 1–3 elephants (M1c). P1 knows where the herd was seen (as after scouting) but sees the
//! animals only through its own fog. Half the episodes start with a Storage Pit 3–12 tiles
//! from the herd (placed by "the macro"; the skill never builds).
//!
//! * Agents: P1's 3 villagers (one shared policy).
//! * Actions (13): 0 keep going; 1..=8 Move 2 tiles (fine steps, for pushing gazelles or
//!   leading an elephant); 9 Gather (= hunt) the nearest visible live animal; 10 Gather the
//!   nearest visible carcass; 11 DropOff at the nearest drop site; 12 unused (always masked). Masks use `World::check_command` where it applies.
//! * Reward, shared: food delivered / 10; −3 per villager killed; plus potential-based
//!   shaping γΦ' − Φ with Φ = 0.05 × food carried and Φ' = 0 at the end of the episode
//!   (Ng et al. 1999: leaves the optimal policy unchanged; gives a signal before the
//!   first delivery). `Hunt::gamma` must match the PPO gamma. Episode: 16 game minutes, one decision per second (long enough to use a herd up, so
//!   food kept from rotting by herding counts; docs/RL_DESIGN.md §7.0c).
//!
//! Engine rules that make the skills (see docs/RL_DESIGN.md §7.0b): a gazelle runs
//! speed × 3 away from a player unit within its LOS (2 tiles with the DAT; a villager
//! must stand about 1.4 tiles away, each push moves it about 2.7 tiles); an elephant chases whoever hit
//! it while that unit stays within 9 tiles (8 s grace) and gives up beyond 28 tiles from
//! home.

use crate::rng::Rng;
use crate::vecenv::{Episode, VecEnv};
use aoe_assets::DatFile;
use aoe_core::{CivChoice, CivId, Command, EntityId, EntityState, MapSize, MapType, PlayerId, UnitKind, World};
use aoe_env::scenario::{open_tile_near, two_side_config};
use glam::Vec2;
use rayon::prelude::*;

pub const SLOTS: usize = 3;
pub const ACT: usize = 13;
const GRID: i32 = 5;
const N_ANIM: usize = 3;
pub const OBS: usize = 20 + N_ANIM * 7 + 121;
const FRAME_SKIP: u32 = 30;
/// 16 game minutes at one decision per second: long enough for a herd to be used up, so
/// food kept alive by herding (live animals do not rot) counts.
pub const MAX_DECISIONS: u32 = 960;
pub(crate) const STEP_TILES: f32 = 2.0;
pub(crate) const DIRS: [(f32, f32); 8] = [(1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (-1.0, 1.0), (-1.0, 0.0), (-1.0, -1.0), (0.0, -1.0), (1.0, -1.0)];
thread_local! {
    static ME: std::cell::Cell<PlayerId> = const { std::cell::Cell::new(PlayerId(1)) };
}

/// The player the hunt code (this module, `hunt_one`, `hunt_group`) acts and sees for: P1
/// unless set by [`as_player`]. The hunt envs are P1-only; a two-side game sets each side.
pub fn me() -> PlayerId {
    ME.with(|c| c.get())
}

/// Runs `f` with the hunt code acting for `p` (restored after, so calls can nest).
pub fn as_player<R>(p: PlayerId, f: impl FnOnce() -> R) -> R {
    let old = ME.with(|c| c.replace(p));
    let r = f();
    ME.with(|c| c.set(old));
    r
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prey {
    Gazelle,
    Elephant,
}

impl Prey {
    pub fn kind(self) -> UnitKind {
        match self {
            Prey::Gazelle => UnitKind::Gazelle,
            Prey::Elephant => UnitKind::Elephant,
        }
    }
    /// (min, max) herd size and distance from the TC.
    fn setup(self) -> ((usize, usize), (f32, f32)) {
        match self {
            // As on the real maps (12 seeds, tests/hunt_strategies.rs): 4–7 gazelles 12–27 tiles out.
            Prey::Gazelle => ((4, 7), (12.0, 27.0)),
            // Beyond 28 tiles an elephant cannot be led to the TC: a Storage Pit is needed.
            Prey::Elephant => ((1, 3), (12.0, 36.0)),
        }
    }
}

/// Walkability as the player knows it: 1 walkable, 0 blocked, 0.5 unexplored. Trees and
/// mines block tiles from map generation on, so reading `is_walkable` under fog would
/// reveal them.
pub fn walk_obs(w: &World, x: i32, y: i32) -> f32 {
    if w.view_state(me(), x, y) == aoe_core::FogState::Unexplored {
        0.5
    } else {
        w.map.is_walkable(x, y) as u8 as f32
    }
}

/// Move mask: allowed when the destination is walkable or not explored yet.
pub fn walk_mask(w: &World, q: Vec2) -> bool {
    let (x, y) = (q.x.floor() as i32, q.y.floor() as i32);
    let inside = x >= 0 && y >= 0 && (x as usize) < w.map.width && (y as usize) < w.map.height;
    inside && (w.view_state(me(), x, y) == aoe_core::FogState::Unexplored || w.map.is_walkable(x, y))
}

pub fn template(seed: u64, dat: Option<&DatFile>) -> World {
    let size = if seed % 2 == 0 { MapSize::Tiny } else { MapSize::Small };
    let mut cfg = two_side_config(size, 1, 1, seed);
    // Hill Country only (no water).
    cfg.map_type = MapType::HillCountry;
    for s in &mut cfg.players {
        s.civ = CivChoice::Fixed(CivId::Greek);
    }
    let mut w = World::new(cfg, dat);
    w.retain_entities(|e| !e.kind.is_wildlife());
    w
}

#[derive(Clone)]
struct One {
    world: World,
    prey: Prey,
    slots: [Option<EntityId>; SLOTS],
    tc: Vec2,
    herd: Vec2,
    food0: f32,
    dead: u32,
    t: u32,
    ret: f32,
    rng: Rng,
    pit_built: bool,
    herd_size: usize,
    phi: f32,
    gamma: f32,
    food4: f32,
    food8: f32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct HuntOutcome {
    /// Food delivered by the end (16 min), and by 4 and 8 game minutes.
    pub food: f32,
    pub food4: f32,
    pub food8: f32,
    pub villagers_lost: u32,
    pub herd_dist: f32,
    pub herd_size: usize,
    pub pit_built: bool,
}

impl One {
    fn reset(&mut self, templates: &[World]) {
        let mut w = templates[self.rng.below(templates.len())].clone();
        self.tc = w.entities.iter().find(|e| e.owner == me() && e.kind == UnitKind::TownCenter).map_or(Vec2::ZERO, |e| e.pos);
        let ((nmin, nmax), (dmin, dmax)) = self.prey.setup();
        let (mw, mh) = (w.map.width as f32, w.map.height as f32);
        let ang = self.rng.range(0.0, std::f32::consts::TAU);
        let d = self.rng.range(dmin, dmax);
        let raw = (self.tc + Vec2::new(ang.cos(), ang.sin()) * d).clamp(Vec2::splat(4.0), Vec2::new(mw - 4.0, mh - 4.0));
        self.herd = open_tile_near(&w, raw);
        let n = nmin + self.rng.below(nmax - nmin + 1);
        self.herd_size = n;
        for _ in 0..n {
            let at = open_tile_near(&w, self.herd);
            w.spawn_entity(PlayerId::GAIA, self.prey.kind(), at, 0, 1.0, (at.x as i32, at.y as i32));
        }
        // Building a Storage Pit is the macro's call (it also serves wood, stone and gold),
        // so the skill never builds one; half the episodes start with one the macro put
        // somewhere 3–12 tiles from the herd, and meat goes to the nearest of it and the TC.
        let mut pit = false;
        if self.rng.below(2) == 0 {
            let a = self.rng.range(0.0, std::f32::consts::TAU);
            let spot = self.herd + Vec2::new(a.cos(), a.sin()) * self.rng.range(3.0, 12.0);
            if let Some(tile) = w.find_build_spot_near(me(), UnitKind::StoragePit, spot, 0, 4) {
                let (fw, fh) = UnitKind::StoragePit.footprint();
                w.map.set_building_footprint(tile, (fw, fh), UnitKind::StoragePit, true);
                let pos = Vec2::new(tile.0 as f32 + fw as f32 * 0.5, tile.1 as f32 + fh as f32 * 0.5);
                w.spawn_entity(me(), UnitKind::StoragePit, pos, 0, 1.0, tile);
                pit = true;
            }
        }
        let mut vils = w.entities.iter().filter(|e| e.owner == me() && e.kind == UnitKind::Villager).map(|e| e.id);
        self.slots = [vils.next(), vils.next(), vils.next()];
        self.food0 = w.player(me()).stats.gathered.food;
        self.world = w;
        self.dead = 0;
        self.t = 0;
        self.ret = 0.0;
        self.pit_built = pit;
        self.phi = 0.0;
        self.food4 = 0.0;
        self.food8 = 0.0;
    }

    fn potential(&self) -> f32 {
        self.slots
            .iter()
            .flatten()
            .filter_map(|id| self.world.entity(*id))
            .filter(|e| e.carry_type == Some(aoe_core::ResourceType::Food))
            .map(|e| e.carry_amount * 0.05)
            .sum()
    }

    fn drop_site(&self, p: Vec2) -> Option<(EntityId, Vec2)> {
        self.world
            .entities
            .iter()
            .filter(|e| e.owner == me() && matches!(e.kind, UnitKind::TownCenter | UnitKind::StoragePit) && e.is_completed() && !e.is_dying())
            .map(|e| (e.id, e.pos))
            .min_by(|a, b| a.1.distance(p).total_cmp(&b.1.distance(p)))
    }

    /// Visible animals of the prey kind, live or carcass, nearest first.
    fn animals(&self, p: Vec2) -> Vec<usize> {
        let w = &self.world;
        let mut v: Vec<usize> = (0..w.entities.len())
            .filter(|&i| {
                let e = &w.entities[i];
                e.kind == self.prey.kind() && !(e.is_dying() && !e.is_carcass) && w.shown_to(me(), i)
                    && (!e.is_carcass || e.resource_left > 0.0)
            })
            .collect();
        v.sort_by(|&a, &b| w.entities[a].pos.distance(p).total_cmp(&w.entities[b].pos.distance(p)));
        v
    }

    fn command(&self, s: usize, a: usize) -> Option<Command> {
        let id = self.slots[s]?;
        let e = self.world.entity(id)?;
        let p = e.pos;
        let w = &self.world;
        match a {
            0 => None,
            1..=8 => {
                let (dx, dy) = DIRS[a - 1];
                Some(Command::Move { units: vec![id], target: p + Vec2::new(dx, dy).normalize() * STEP_TILES })
            }
            9 | 10 => {
                let want_carcass = a == 10;
                let t = self.animals(p).into_iter().find(|&i| w.entities[i].is_carcass == want_carcass)?;
                Some(Command::Gather { units: vec![id], target: w.entities[t].id })
            }
            11 => {
                if e.carry_amount <= 0.0 {
                    return None;
                }
                Some(Command::DropOff { units: vec![id], dropoff: self.drop_site(p)?.0 })
            }
            // 12 (was: build a Storage Pit) is always masked: where to put one is the
            // macro's call (see `reset`). Kept so the action layout stays the same.
            _ => None,
        }
    }

    fn allowed(&self, s: usize, a: usize) -> bool {
        if a == 0 {
            return true;
        }
        if self.slots[s].is_none() {
            return false;
        }
        match a {
            1..=8 => {
                let Some(e) = self.slots[s].and_then(|id| self.world.entity(id)) else { return false };
                let (dx, dy) = DIRS[a - 1];
                let q = e.pos + Vec2::new(dx, dy).normalize() * STEP_TILES;
                walk_mask(&self.world, q)
            }
            _ => match self.command(s, a) {
                None => false,
                // DropOff has no mask in the engine; `command` already required a load and a site.
                Some(Command::DropOff { .. }) => true,
                Some(c) => self.world.check_command(me(), &c).is_some_and(|k| k.allowed()),
            },
        }
    }

    fn write(&self, s: usize, obs: &mut [f32], mask: &mut [bool]) {
        obs.fill(0.0);
        for a in 0..ACT {
            mask[a] = self.allowed(s, a);
        }
        let Some(e) = self.slots[s].and_then(|id| self.world.entity(id)) else { return };
        let w = &self.world;
        let p = e.pos;
        let rel = |q: Vec2, sc: f32| ((q - p) / sc).clamp(Vec2::splat(-1.5), Vec2::splat(1.5));
        obs[0] = 1.0;
        let t = rel(self.tc, 30.0);
        obs[1] = t.x;
        obs[2] = t.y;
        let h = rel(self.herd, 30.0);
        obs[3] = h.x;
        obs[4] = h.y;
        obs[5] = e.carry_amount / 10.0;
        obs[6] = if e.max_hp > 0.0 { e.hp / e.max_hp } else { 1.0 };
        obs[7] = matches!(e.state, EntityState::Move(_)) as u8 as f32;
        // Busy with the gather loop: gathering or carrying the load home.
        obs[8] = matches!(e.state, EntityState::Gather { .. } | EntityState::ReturnResource { .. }) as u8 as f32;
        if let Some((_, dp)) = self.drop_site(p) {
            let d = rel(dp, 30.0);
            obs[9] = d.x;
            obs[10] = d.y;
        }
        obs[11] = self.pit_built as u8 as f32;
        obs[12] = self.t as f32 / MAX_DECISIONS as f32;
        let mut k = 13;
        for (o, id) in self.slots.iter().enumerate() {
            if o == s {
                continue;
            }
            if let Some(q) = id.and_then(|id| w.entity(id)) {
                let r = rel(q.pos, 20.0);
                obs[k] = r.x;
                obs[k + 1] = r.y;
                obs[k + 2] = 1.0;
            }
            k += 3;
        }
        debug_assert_eq!(k, 19);
        obs[19] = (w.player(me()).resources.wood >= 120.0) as u8 as f32;
        let mut j = 20;
        for &i in self.animals(p).iter().take(N_ANIM) {
            let a = &w.entities[i];
            let r = rel(a.pos, 10.0);
            obs[j] = r.x;
            obs[j + 1] = r.y;
            obs[j + 2] = 1.0;
            obs[j + 3] = a.is_carcass as u8 as f32;
            obs[j + 4] = if a.is_carcass { a.resource_left / 150.0 } else { a.hp / a.max_hp.max(1.0) };
            obs[j + 5] = (a.wildlife_aggro == Some(e.id)) as u8 as f32;
            obs[j + 6] = a.pos.distance(a.home_pos) / 28.0;
            j += 7;
        }
        let j = 20 + N_ANIM * 7;
        let (cx, cy) = (p.x.floor() as i32, p.y.floor() as i32);
        let mut j = j;
        for dy in -GRID..=GRID {
            for dx in -GRID..=GRID {
                obs[j] = walk_obs(w, cx + dx, cy + dy);
                j += 1;
            }
        }
        debug_assert_eq!(j, OBS);
    }

    fn step(&mut self, acts: &[usize]) -> (f32, bool) {
        let mut cmds = Vec::new();
        for (s, &a) in acts.iter().enumerate() {
            if let Some(c) = self.command(s, a) {
                if let Command::Build { .. } = c {
                    unreachable!("the skill does not build");
                }
                cmds.push((me(), c));
            }
        }
        for k in 0..FRAME_SKIP {
            self.world.step(if k == 0 { &cmds } else { &[] });
        }
        self.t += 1;
        let food = self.world.player(me()).stats.gathered.food;
        let mut r = (food - self.food0) / 10.0;
        self.food0 = food;
        match self.t {
            240 => self.food4 = food,
            480 => self.food8 = food,
            _ => {}
        }
        for s in 0..SLOTS {
            if let Some(id) = self.slots[s]
                && self.world.entity(id).is_none_or(|e| e.is_dying() || e.owner != me())
            {
                self.slots[s] = None;
                self.dead += 1;
                r -= 3.0;
            }
        }
        let done = self.t >= MAX_DECISIONS || self.slots.iter().all(Option::is_none);
        let phi = if done { 0.0 } else { self.potential() };
        r += self.gamma * phi - self.phi;
        self.phi = phi;
        self.ret += r;
        (r, done)
    }

    fn outcome(&self) -> HuntOutcome {
        HuntOutcome {
            food: self.world.player(me()).stats.gathered.food,
            food4: self.food4,
            food8: self.food8,
            villagers_lost: self.dead,
            herd_dist: self.herd.distance(self.tc),
            herd_size: self.herd_size,
            pit_built: self.pit_built,
        }
    }
}

pub struct Hunt {
    templates: Vec<World>,
    envs: Vec<One>,
    pub outcomes: Vec<HuntOutcome>,
}

impl Hunt {
    /// `gamma`: discount of the learner, used by the reward shaping.
    pub fn new(prey: Prey, n: usize, seed: u64, n_maps: usize, gamma: f32, dat: Option<&DatFile>) -> Self {
        let templates: Vec<World> = (0..n_maps as u64).into_par_iter().map(|s| template(seed * 1000 + s, dat)).collect();
        let proto = One {
            world: templates[0].clone(),
            prey,
            slots: [None; SLOTS],
            tc: Vec2::ZERO,
            herd: Vec2::ZERO,
            food0: 0.0,
            dead: 0,
            t: 0,
            ret: 0.0,
            rng: Rng::new(0),
            pit_built: false,
            herd_size: 0,
            phi: 0.0,
            gamma,
            food4: 0.0,
            food8: 0.0,
        };
        let envs = (0..n).map(|i| One { rng: Rng::new(seed.wrapping_mul(104_729) + i as u64), ..proto.clone() }).collect();
        Hunt { templates, envs, outcomes: Vec::new() }
    }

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

impl Hunt {
    /// World of env `i` (for replays and debugging).
    pub fn world(&self, i: usize) -> &World {
        &self.envs[i].world
    }

    /// (slot units, TC position, herd position as first seen, decision index) of env `i`.
    pub fn view(&self, i: usize) -> ([Option<EntityId>; SLOTS], Vec2, Vec2, u32) {
        let e = &self.envs[i];
        (e.slots, e.tc, e.herd, e.t)
    }

    /// Debug view of env `i`: villager (pos, state, carry) and prey (pos, hp, carcass, left, shown).
    pub fn debug(&self, i: usize) -> String {
        let e = &self.envs[i];
        let w = &e.world;
        let v: Vec<_> = e.slots.iter().flatten().filter_map(|id| w.entity(*id)).map(|x| (x.pos, format!("{:?}", x.state), x.carry_amount)).collect();
        let a: Vec<_> = (0..w.entities.len())
            .filter(|&k| w.entities[k].kind == e.prey.kind())
            .map(|k| { let x = &w.entities[k]; (x.pos, x.hp, x.is_carcass, x.resource_left, w.shown_to(me(), k)) })
            .collect();
        format!("t{} herd {:?} tc {:?}\n  vils {v:?}\n  prey {a:?}", e.t, e.herd, e.tc)
    }
}

impl VecEnv for Hunt {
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
        let out: Vec<(f32, bool, Vec<bool>, Option<(Episode, HuntOutcome)>)> = self
            .envs
            .par_iter_mut()
            .zip(act.par_chunks(SLOTS))
            .map(|(e, a)| {
                let active: Vec<bool> = e.slots.iter().map(Option::is_some).collect();
                let (r, d) = e.step(a);
                let fin = d.then(|| (Episode { ret: e.ret, len: e.t, success: e.dead == 0 }, e.outcome()));
                if d {
                    e.reset(t);
                }
                (r, d, active, fin)
            })
            .collect();
        let mut eps = Vec::new();
        for (i, (r, d, active, fin)) in out.into_iter().enumerate() {
            for s in 0..SLOTS {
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

/// Engine-default baseline: every idle villager hunts the nearest visible animal (the
/// engine's gather loop kills, butchers and walks meat to the nearest drop site); with
/// none in sight, walk towards the herd's known position.
pub fn hunt_in_place(obs: &[f32], mask: &[bool]) -> usize {
    if obs[0] == 0.0 || obs[8] > 0.0 {
        return 0;
    }
    if mask[10] {
        return 10;
    }
    if mask[9] {
        return 9;
    }
    if obs[7] > 0.0 {
        return 0;
    }
    let goal = Vec2::new(obs[3], obs[4]);
    if goal.length() < 1e-3 {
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

/// Scripted pusher: walk behind the nearest gazelle (on the far side from the TC, 1.2 tiles
/// out; with the DAT a gazelle's LOS is only 2 tiles) so it runs towards the TC; hunt it
/// once within 5 tiles of the TC; then butcher.
pub fn push_then_hunt(obs: &[f32], mask: &[bool]) -> usize {
    if obs[0] == 0.0 || obs[8] > 0.0 {
        return 0;
    }
    if mask[10] {
        return 10;
    }
    let toward = |goal: Vec2| {
        (0..8)
            .filter(|&k| mask[1 + k])
            .max_by(|&a, &b| {
                let s = |k: usize| Vec2::new(DIRS[k].0, DIRS[k].1).normalize().dot(goal.normalize());
                s(a).total_cmp(&s(b))
            })
            .map_or(0, |k| k + 1)
    };
    let tc = Vec2::new(obs[1], obs[2]) * 30.0;
    if obs[22] > 0.0 && obs[23] == 0.0 {
        let g = Vec2::new(obs[20], obs[21]) * 10.0;
        if g.distance(tc) < 5.0 && mask[9] {
            return 9;
        }
        let behind = g + (g - tc).normalize_or_zero() * 1.2;
        if behind.length() < 0.5 {
            return 0;
        }
        return toward(behind);
    }
    if obs[7] > 0.0 {
        return 0;
    }
    let herd = Vec2::new(obs[3], obs[4]);
    if herd.length() < 1e-3 { 0 } else { toward(herd) }
}
