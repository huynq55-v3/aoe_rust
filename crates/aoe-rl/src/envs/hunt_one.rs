//! M1b v4: one villager hunts one given gazelle (the user's design, 2026-11-29).
//!
//! The macro decides how many villagers hunt and which gazelle each takes (it may give
//! several the same one); this skill gets one villager and the gazelle's last seen
//! position, and gets the meat home as fast as it can: approach (from whichever side),
//! shoot, butcher, carry to the nearest drop site, repeat until the carcass is empty.
//!
//! * Map: a real 1v1 start (Greek), map wildlife removed, a herd of 4–7 gazelles 12–27
//!   tiles from P1's TC (as on the real maps); half the episodes have a Storage Pit 3–12
//!   tiles from the herd (placed by "the macro"). The villager starts 2–20 tiles from
//!   the TC (just trained, or coming from another job). 0–2 other villagers, scripted,
//!   hunt other gazelles of the herd from random times in the first minute (their shots
//!   panic the herd).
//! * Actions (`ACT` = 11): 0 keep going; 1..=8 Move 2 tiles; 9 Gather the target (hunt
//!   it alive, butcher it dead); 10 DropOff at the nearest drop site; 11 walk to where the
//!   target was last seen (the macro hands over a position; walking there 2 tiles at a
//!   time took the untrained policy most of a 20-minute run to find); 12 push: stand 1.2
//!   tiles behind the live, visible target on the far side from its nearest drop site (it
//!   flees about 2.7 tiles homewards). 12 is an option: once chosen the env keeps pushing
//!   every second until the target is within `PUSH_TO` tiles of the drop site (or dead, or
//!   out of sight), unless the policy picks another non-zero action. As a one-step
//!   action PPO always dropped it: a push with gaps loses to shooting at once.
//! * Reward: food this villager delivers / 10, minus 0.02 per second (≈ 12 food/min: the
//!   policy is paid for food per minute, not just food). Done when the carcass is empty
//!   and the load delivered, or after 8 game minutes. One decision per second.

use crate::envs::hunt::{DIRS, STEP_TILES, template, walk_mask, walk_obs};
use crate::rng::Rng;
use crate::vecenv::{Episode, VecEnv};
use aoe_assets::DatFile;
use aoe_core::{Command, EntityId, EntityState, PlayerId, ResourceType, UnitKind, World};
use aoe_env::scenario::open_tile_near;
use glam::Vec2;
use rayon::prelude::*;

const P1: PlayerId = PlayerId(1);
const FRAME_SKIP: u32 = 30;
pub const MAX_DECISIONS: u32 = 480;
const GRID: i32 = 5;
const N_OTHER: usize = 4;
const N_HELP: usize = 2;
const TIME_COST: f32 = 0.02;
pub const ACT: usize = 13;
/// The push option stops when the target is this close to its nearest drop site.
pub const PUSH_TO: f32 = 4.0;
const BASE: usize = 19;
pub const OBS: usize = BASE + N_OTHER * 3 + N_HELP * 3 + 121;

#[derive(Debug, Clone, Copy, Default)]
pub struct HuntOneOutcome {
    /// Food this villager delivered.
    pub food: f32,
    /// Game seconds until done (the carcass empty and delivered) or the time limit.
    pub secs: f32,
    pub finished: bool,
    /// Start distances: villager to target, target to its nearest drop site.
    pub start_dist: f32,
    pub drop_dist: f32,
    pub pit: bool,
    pub helpers: usize,
}

impl HuntOneOutcome {
    pub fn per_minute(&self) -> f32 {
        self.food / (self.secs / 60.0).max(1.0 / 60.0)
    }
}

#[derive(Clone)]
struct One {
    world: World,
    me: Option<EntityId>,
    target: EntityId,
    last_seen: Vec2,
    last_pos: Vec2,
    helpers: Vec<(EntityId, EntityId, u32)>,
    tc: Vec2,
    prev_carry: f32,
    delivered: f32,
    t: u32,
    ret: f32,
    rng: Rng,
    oc: HuntOneOutcome,
    push: Push,
}

/// A footprint near `c` on walkable, unbuilt tiles with no unit on it. Not
/// `find_build_spot_near`: that one also needs the tiles explored (`check_build_placement`),
/// and the macro may have built this pit before.
pub fn free_spot(w: &World, kind: UnitKind, c: Vec2, r: i32) -> Option<(i32, i32)> {
    let (fw, fh) = kind.footprint();
    let (cx, cy) = (c.x.floor() as i32, c.y.floor() as i32);
    let mut best: Option<((i32, i32), i32)> = None;
    for dy in -r..=r {
        for dx in -r..=r {
            let (x, y) = (cx + dx, cy + dy);
            let free = (0..fh).all(|j| (0..fw).all(|i| w.map.idx(x + i, y + j).is_some_and(|k| w.map.is_walkable(x + i, y + j) && !w.map.building_occupied[k])));
            let centre = Vec2::new(x as f32 + fw as f32 * 0.5, y as f32 + fh as f32 * 0.5);
            let clear = w.entities.iter().all(|e| !e.kind.is_mobile() || e.pos.distance(centre) > 2.0);
            let d2 = dx * dx + dy * dy;
            if free && clear && best.is_none_or(|(_, b)| d2 < b) {
                best = Some(((x, y), d2));
            }
        }
    }
    best.map(|b| b.0)
}

/// Seconds standing behind the target without it getting 0.5 tiles nearer its drop site
/// before the option gives up on that target (it is cornered or keeps slipping past).
/// Walking round to get behind does not count, and a push lasts at most `PUSH_MAX` seconds
/// within 5 tiles of the target.
pub(crate) const PUSH_STALL: u32 = 15;
pub(crate) const PUSH_MAX: u32 = 45;

/// Diagnostic: pushes given up [stalled, too long], and (walk home at start, at give-up).
pub static GIVE_UPS: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];
pub static GIVE_UP_DIST: std::sync::Mutex<Vec<(f32, f32)>> = std::sync::Mutex::new(Vec::new());

pub(crate) fn angle_to(from: Vec2, to: Vec2) -> f32 {
    let mut d = to.y.atan2(to.x) - from.y.atan2(from.x);
    while d > std::f32::consts::PI {
        d -= std::f32::consts::TAU;
    }
    while d < -std::f32::consts::PI {
        d += std::f32::consts::TAU;
    }
    d
}

/// Which way round (+1 / −1) a villager at `v` walks to get behind a gazelle at `t` that is
/// pushed towards `d`: the short way, picked once when the push starts.
pub(crate) fn push_side(v: Vec2, t: Vec2, d: Vec2) -> f32 {
    let a = angle_to((v - t).normalize_or_zero(), (t - d).normalize_or_zero());
    if a < 0.0 { -1.0 } else { 1.0 }
}

/// Where to stand to push a gazelle at `t` towards `d` (its drop site, or a point on the
/// walk there), for a villager at `v` going round on `side`, and the side it now goes
/// round on. Once it is behind (within 17 degrees): 1.2 tiles behind the gazelle, or 20 /
/// 40 degrees off that (trees at its back). Before that: a step of up to 50 degrees along
/// an arc 3 tiles out (outside the 2 tiles of the gazelle's sight), or 4 / 2.5 tiles out
/// with trees in the way; if that side is all trees, the same the other way round (and it
/// keeps that side). Never straight across: from in front that walks through the gazelle
/// and drives it away from home. None when there is nowhere to stand.
pub(crate) fn push_target(w: &World, v: Vec2, t: Vec2, d: Vec2, side: f32) -> Option<(Vec2, f32)> {
    push_target_avoiding(w, v, t, d, side, &[])
}

/// Gazelle sight (2 tiles) plus a margin: how far to keep from gazelles not being pushed.
const AVOID: f32 = 2.5;

/// As `push_target`, keeping the spot and the walk to it (checked at its middle) `AVOID`
/// tiles from the gazelles in `avoid` (mates' targets), so going round one gazelle does
/// not scare another; when no spot is that far, as `push_target`.
pub(crate) fn push_target_avoiding(w: &World, v: Vec2, t: Vec2, d: Vec2, side: f32, avoid: &[Vec2]) -> Option<(Vec2, f32)> {
    let clear = |q: Vec2| avoid.iter().all(|&g| g.distance(q) >= AVOID && g.distance(v.lerp(q, 0.5)) >= AVOID);
    spot_for_push(w, v, t, d, side, &|q| walk_mask(w, q) && clear(q)).or_else(|| spot_for_push(w, v, t, d, side, &|q| walk_mask(w, q)))
}

fn spot_for_push(_w: &World, v: Vec2, t: Vec2, d: Vec2, side: f32, ok: &dyn Fn(Vec2) -> bool) -> Option<(Vec2, f32)> {
    let back = (t - d).normalize_or_zero();
    let ba = back.y.atan2(back.x);
    let at = |a: f32, r: f32| t + Vec2::new(a.cos(), a.sin()) * r;
    let me = (v - t).normalize_or_zero();
    let diff = angle_to(me, back);
    let side = if side == 0.0 { push_side(v, t, d) } else { side };
    // Go in only from nearly straight behind: from 30 degrees off it drives the gazelle
    // sideways.
    if me == Vec2::ZERO || diff.abs() < 0.3 {
        return [0.0, 0.35, -0.35, 0.7, -0.7].iter().map(|&o| at(ba + o, 1.2)).find(|&q| ok(q)).map(|q| (q, side));
    }
    let ma = me.y.atan2(me.x);
    // Not nearer than it is now (up to 4 tiles): walking round must not close in on it.
    let r0 = v.distance(t).clamp(3.0, 4.0);
    for sd in [side, -side] {
        let turn = if diff.signum() == sd { diff.abs().min(0.87) } else { 0.87 };
        // A tree or the edge in the way of a full step: a shorter step the same way round
        // before turning back (turning back every second left it pacing between two spots).
        for scale in [1.0, 0.5, 0.25] {
            for r in [r0, r0 + 1.0, 2.5] {
                let q = at(ma + sd * turn * scale, r);
                if ok(q) {
                    return Some((q, sd));
                }
            }
        }
    }
    None
}

/// The push option's state for one villager.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Push {
    pub on: bool,
    pub side: f32,
    best: f32,
    stall: u32,
    secs: u32,
    /// Stalled once on this target: no more pushing it.
    pub gave_up: bool,
    /// Walk home when the push started (diagnostic).
    pub start: Option<f32>,
}

impl Push {
    /// Bookkeeping for the agent's action `a` (12 starts the option, anything but 0 and 12
    /// ends it). `geo` is (villager, target, the point to push it towards, how far it is
    /// from its drop site) while the target can be pushed. Returns whether the option runs
    /// this step.
    pub(crate) fn step(&mut self, a: usize, geo: Option<(Vec2, Vec2, Vec2, f32)>) -> bool {
        self.step_with(a, geo, PUSH_STALL, f32::MAX, PUSH_MAX)
    }

    /// As `step`, giving up after `stall_limit` seconds behind it, within `close` tiles,
    /// without progress, or after `max_secs` within 5 tiles of it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step_with(&mut self, a: usize, geo: Option<(Vec2, Vec2, Vec2, f32)>, stall_limit: u32, close: f32, max_secs: u32) -> bool {
        if a == 12 && !self.on {
            *self = Push { on: true, side: 0.0, best: f32::MAX, stall: 0, secs: 0, gave_up: self.gave_up, start: None };
        } else if a != 0 && a != 12 {
            self.on = false;
        }
        if !self.on {
            return false;
        }
        let Some((v, t, d, dist)) = geo else {
            self.on = false;
            return false;
        };
        if self.side == 0.0 {
            self.side = push_side(v, t, d);
        }
        if self.start.is_none() {
            self.start = Some(dist);
        }
        let behind = angle_to((v - t).normalize_or_zero(), (t - d).normalize_or_zero()).abs() < 1.0;
        // The time limit counts from when it is close, not the walk there.
        if v.distance(t) < 5.0 {
            self.secs += 1;
        }
        if dist < self.best - 0.5 {
            self.best = dist;
            self.stall = 0;
        } else if behind && v.distance(t) <= close {
            self.stall += 1;
        }
        if self.stall >= stall_limit || self.secs >= max_secs {
            GIVE_UPS[(self.stall < stall_limit) as usize].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            GIVE_UP_DIST.lock().unwrap().push((self.start.unwrap_or(dist), dist));
            self.on = false;
            self.gave_up = true;
            return false;
        }
        true
    }
}

/// Busy with its own target: gathering (hunting) it, or carrying meat home. The engine
/// retargets a hunter whose prey another villager killed to the nearest animal; that is
/// not the job it was given (and the carcass would rot), so it does not count as busy.
pub(crate) fn busy_with(state: &EntityState, target: Option<EntityId>) -> bool {
    match state {
        EntityState::Gather { target: g, .. } => Some(*g) == target,
        EntityState::ReturnResource { .. } => true,
        _ => false,
    }
}

/// The drop site (TC or Storage Pit) the shortest walk from `p`, by the engine's own A*
/// but without the in-game search cap (25 nodes per tile of straight distance, which gives
/// up on a walk round a lake): its id, the path and the path's length. None when none can
/// be walked to.
pub(crate) fn drop_route(w: &World, p: Vec2) -> Option<(EntityId, Vec<Vec2>, f32)> {
    drop_route_opt(w, p, false)
}

/// `drop_route`, also over Storage Pits still being built when `foundations`.
pub(crate) fn drop_route_opt(w: &World, p: Vec2, foundations: bool) -> Option<(EntityId, Vec<Vec2>, f32)> {
    w.entities
        .iter()
        .filter(|e| {
            e.owner == P1
                && !e.is_dying()
                && (matches!(e.kind, UnitKind::TownCenter | UnitKind::StoragePit) && e.is_completed()
                    || foundations && e.kind == UnitKind::StoragePit)
        })
        .filter_map(|d| {
            let path = aoe_core::find_path(&w.map, p, d.pos, 20_000);
            // The path ends next to the building (its tiles are blocked).
            if path.last().copied().unwrap_or(p).distance(d.pos) > 3.0 {
                return None;
            }
            let len = std::iter::once(p).chain(path.iter().copied()).collect::<Vec<_>>().windows(2).map(|q| q[0].distance(q[1])).sum::<f32>();
            Some((d.id, path, len))
        })
        .min_by(|a, b| a.2.total_cmp(&b.2))
}

pub(crate) fn drop_site(w: &World, p: Vec2) -> Option<(EntityId, Vec2)> {
    w.entities
        .iter()
        .filter(|e| e.owner == P1 && matches!(e.kind, UnitKind::TownCenter | UnitKind::StoragePit) && e.is_completed() && !e.is_dying())
        .map(|e| (e.id, e.pos))
        .min_by(|a, b| a.1.distance(p).total_cmp(&b.1.distance(p)))
}

impl One {
    fn reset(&mut self, templates: &[World]) {
        let mut w = templates[self.rng.below(templates.len())].clone();
        w.retain_entities(|e| !(e.owner == P1 && e.kind == UnitKind::Villager));
        self.tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).map_or(Vec2::ZERO, |e| e.pos);
        let (mw, mh) = (w.map.width as f32, w.map.height as f32);
        let inside = |p: Vec2| p.clamp(Vec2::splat(4.0), Vec2::new(mw - 4.0, mh - 4.0));
        let ang = self.rng.range(0.0, std::f32::consts::TAU);
        let herd = open_tile_near(&w, inside(self.tc + Vec2::new(ang.cos(), ang.sin()) * self.rng.range(12.0, 27.0)));
        let n = 4 + self.rng.below(4);
        let mut gz = Vec::new();
        for _ in 0..n {
            let at = open_tile_near(&w, herd);
            gz.push(w.spawn_entity(PlayerId::GAIA, UnitKind::Gazelle, at, 0, 1.0, (at.x as i32, at.y as i32)));
        }
        let mut pit = false;
        if self.rng.below(2) == 0 {
            let a = self.rng.range(0.0, std::f32::consts::TAU);
            let spot = herd + Vec2::new(a.cos(), a.sin()) * self.rng.range(3.0, 16.0);
            if let Some(tile) = free_spot(&w, UnitKind::StoragePit, spot, 5) {
                let (fw, fh) = UnitKind::StoragePit.footprint();
                w.map.set_building_footprint(tile, (fw, fh), UnitKind::StoragePit, true);
                let pos = Vec2::new(tile.0 as f32 + fw as f32 * 0.5, tile.1 as f32 + fh as f32 * 0.5);
                w.spawn_entity(P1, UnitKind::StoragePit, pos, 0, 1.0, tile);
                pit = true;
            }
        }
        let spawn_vil = |w: &mut World, rng: &mut Rng| {
            let a = rng.range(0.0, std::f32::consts::TAU);
            let at = open_tile_near(w, inside(self.tc + Vec2::new(a.cos(), a.sin()) * rng.range(2.0, 20.0)));
            w.spawn_entity(P1, UnitKind::Villager, at, 0, 1.0, (at.x as i32, at.y as i32))
        };
        let me = spawn_vil(&mut w, &mut self.rng);
        let ti = self.rng.below(n);
        self.target = gz[ti];
        let nh = self.rng.below(N_HELP + 1);
        self.helpers.clear();
        for h in 0..nh {
            let id = spawn_vil(&mut w, &mut self.rng);
            let other = gz[(ti + 1 + h) % n];
            self.helpers.push((id, other, self.rng.below(60) as u32));
        }
        let tp = w.entity(self.target).unwrap().pos;
        let mp = w.entity(me).unwrap().pos;
        self.oc = HuntOneOutcome {
            start_dist: mp.distance(tp),
            drop_dist: drop_site(&w, tp).map_or(0.0, |d| d.1.distance(tp)),
            pit,
            helpers: nh,
            ..Default::default()
        };
        self.world = w;
        self.me = Some(me);
        self.last_seen = tp;
        self.last_pos = tp;
        self.prev_carry = 0.0;
        self.delivered = 0.0;
        self.t = 0;
        self.ret = 0.0;
        self.push = Push::default();
    }

    /// The target is alive, in sight and farther than `PUSH_TO` from its drop site.
    fn push_wanted(&self) -> bool {
        self.target_idx().is_some_and(|i| {
            let t = &self.world.entities[i];
            !self.push.gave_up && !t.is_carcass && !t.is_dying() && self.world.shown_to(P1, i) && drop_site(&self.world, t.pos).is_some_and(|d| d.1.distance(t.pos) > PUSH_TO)
        })
    }

    /// (villager, target, its drop site, distance) while the target can be pushed.
    fn push_geo(&self) -> Option<(Vec2, Vec2, Vec2, f32)> {
        if !self.push_wanted() {
            return None;
        }
        let v = self.world.entity(self.me?)?.pos;
        let t = self.world.entities[self.target_idx()?].pos;
        let d = drop_site(&self.world, t)?.1;
        Some((v, t, d, t.distance(d)))
    }

    fn target_idx(&self) -> Option<usize> {
        self.world.entity_index(self.target)
    }

    fn exhausted(&self) -> bool {
        self.target_idx().is_none_or(|i| {
            let e = &self.world.entities[i];
            // A carcass eaten up stays a while with `is_carcass` cleared; a live animal has its
            // full food.
            e.resource_left <= 0.0
        })
    }

    fn command(&self, a: usize) -> Option<Command> {
        let id = self.me?;
        let e = self.world.entity(id)?;
        match a {
            0 => None,
            1..=8 => {
                let (dx, dy) = DIRS[a - 1];
                Some(Command::Move { units: vec![id], target: e.pos + Vec2::new(dx, dy).normalize() * STEP_TILES })
            }
            9 => (!self.exhausted()).then(|| Command::Gather { units: vec![id], target: self.target }),
            11 => (e.pos.distance(self.last_seen) > 2.0).then(|| Command::Move { units: vec![id], target: self.last_seen }),
            12 => {
                let i = self.target_idx()?;
                let t = &self.world.entities[i];
                if t.is_carcass || t.is_dying() || !self.world.shown_to(P1, i) {
                    return None;
                }
                let d = drop_site(&self.world, t.pos)?.1;
                let (spot, _) = push_target(&self.world, e.pos, t.pos, d, self.push.side)?;
                Some(Command::Move { units: vec![id], target: spot })
            }
            _ => {
                if e.carry_amount <= 0.0 {
                    return None;
                }
                Some(Command::DropOff { units: vec![id], dropoff: drop_site(&self.world, e.pos)?.0 })
            }
        }
    }

    fn allowed(&self, a: usize) -> bool {
        if a == 0 {
            return true;
        }
        let Some(e) = self.me.and_then(|id| self.world.entity(id)) else { return false };
        match a {
            1..=8 => {
                let (dx, dy) = DIRS[a - 1];
                walk_mask(&self.world, e.pos + Vec2::new(dx, dy).normalize() * STEP_TILES)
            }
            11 => self.command(a).is_some(),
            12 => self.push_wanted() && self.command(a).is_some(),
            _ => match self.command(a) {
                None => false,
                Some(Command::DropOff { .. }) => true,
                Some(c) => self.world.check_command(P1, &c).is_some_and(|k| k.allowed()),
            },
        }
    }

    fn write(&self, obs: &mut [f32], mask: &mut [bool]) {
        obs.fill(0.0);
        for a in 0..ACT {
            mask[a] = self.allowed(a);
        }
        let Some(e) = self.me.and_then(|id| self.world.entity(id)) else { return };
        let w = &self.world;
        let p = e.pos;
        let rel = |q: Vec2, sc: f32| ((q - p) / sc).clamp(Vec2::splat(-2.0), Vec2::splat(2.0));
        let put = |o: &mut [f32], k: usize, v: Vec2| {
            o[k] = v.x;
            o[k + 1] = v.y;
        };
        obs[0] = 1.0;
        put(obs, 1, rel(self.tc, 20.0));
        put(obs, 3, rel(self.last_seen, 10.0));
        let ti = self.target_idx();
        let shown = ti.is_some_and(|i| w.shown_to(P1, i));
        if let Some(i) = ti {
            let t = &w.entities[i];
            obs[5] = t.is_carcass as u8 as f32;
            obs[6] = if t.is_carcass { t.resource_left / 150.0 } else { t.hp / t.max_hp.max(1.0) };
            if shown {
                put(obs, 7, (t.pos - self.last_pos) / 3.0);
            }
        }
        if let Some((_, dp)) = drop_site(w, self.last_seen) {
            put(obs, 9, rel(dp, 20.0));
        }
        if let Some((_, dp)) = drop_site(w, p) {
            put(obs, 11, rel(dp, 20.0));
        }
        obs[13] = e.carry_amount / 10.0;
        obs[14] = busy_with(&e.state, Some(self.target)) as u8 as f32;
        obs[15] = matches!(e.state, EntityState::Move(_)) as u8 as f32;
        obs[16] = self.t as f32 / MAX_DECISIONS as f32;
        obs[17] = shown as u8 as f32;
        obs[18] = self.push.on as u8 as f32;
        // Other visible gazelles, nearest to the target first.
        let mut others: Vec<usize> = (0..w.entities.len())
            .filter(|&i| {
                let g = &w.entities[i];
                g.kind == UnitKind::Gazelle && g.id != self.target && !g.is_carcass && !g.is_dying() && w.shown_to(P1, i)
            })
            .collect();
        others.sort_by(|&a, &b| w.entities[a].pos.distance(self.last_seen).total_cmp(&w.entities[b].pos.distance(self.last_seen)));
        let mut k = BASE;
        for &i in others.iter().take(N_OTHER) {
            put(obs, k, rel(w.entities[i].pos, 10.0));
            obs[k + 2] = 1.0;
            k += 3;
        }
        let mut k = BASE + N_OTHER * 3;
        for &(h, _, _) in self.helpers.iter().take(N_HELP) {
            if let Some(q) = w.entity(h) {
                put(obs, k, rel(q.pos, 10.0));
                obs[k + 2] = 1.0;
            }
            k += 3;
        }
        let mut j = BASE + N_OTHER * 3 + N_HELP * 3;
        let (cx, cy) = (p.x.floor() as i32, p.y.floor() as i32);
        for dy in -GRID..=GRID {
            for dx in -GRID..=GRID {
                obs[j] = walk_obs(w, cx + dx, cy + dy);
                j += 1;
            }
        }
        debug_assert_eq!(j, OBS);
    }

    fn step(&mut self, a: usize) -> (f32, bool) {
        let mut cmds = Vec::new();
        // The option ends when it has nothing left to do, cannot stand behind the target,
        // or stalls.
        let geo = self.push_geo();
        if self.push.step(a, geo) {
            // Keep to the side it can walk round on.
            let (v, t, d, _) = geo.unwrap();
            match push_target(&self.world, v, t, d, self.push.side) {
                Some((_, side)) => self.push.side = side,
                None => self.push.on = false,
            }
        }
        let a = if self.push.on { 12 } else { a };
        if let Some(c) = self.command(a) {
            cmds.push((P1, c));
        }
        for &(h, g, at) in &self.helpers {
            if at == self.t {
                cmds.push((P1, Command::Gather { units: vec![h], target: g }));
            }
        }
        if let Some(i) = self.target_idx() {
            self.last_pos = self.world.entities[i].pos;
        }
        for k in 0..FRAME_SKIP {
            self.world.step(if k == 0 { &cmds } else { &[] });
        }
        self.t += 1;
        let mut r = -TIME_COST;
        if let Some(i) = self.target_idx()
            && self.world.shown_to(P1, i)
        {
            self.last_seen = self.world.entities[i].pos;
        }
        let me = self.me.and_then(|id| self.world.entity(id));
        let carry = me.filter(|e| e.carry_type == Some(ResourceType::Food)).map_or(0.0, |e| e.carry_amount);
        if me.is_some() && carry < self.prev_carry {
            let d = self.prev_carry - carry;
            self.delivered += d;
            r += d / 10.0;
        }
        self.prev_carry = carry;
        let finished = self.exhausted() && carry <= 0.0;
        let done = finished || me.is_none() || self.t >= MAX_DECISIONS;
        if done {
            self.oc.food = self.delivered;
            self.oc.secs = self.t as f32 * FRAME_SKIP as f32 / 30.0;
            self.oc.finished = finished;
        }
        self.ret += r;
        (r, done)
    }
}

pub struct HuntOne {
    templates: Vec<World>,
    envs: Vec<One>,
    pub outcomes: Vec<HuntOneOutcome>,
}

impl HuntOne {
    pub fn new(n: usize, seed: u64, n_maps: usize, dat: Option<&DatFile>) -> Self {
        let templates: Vec<World> = (0..n_maps as u64).into_par_iter().map(|s| template(seed * 1000 + s, dat)).collect();
        let proto = One {
            world: templates[0].clone(),
            me: None,
            target: EntityId(0),
            last_seen: Vec2::ZERO,
            last_pos: Vec2::ZERO,
            helpers: Vec::new(),
            tc: Vec2::ZERO,
            prev_carry: 0.0,
            delivered: 0.0,
            t: 0,
            ret: 0.0,
            rng: Rng::new(0),
            oc: HuntOneOutcome::default(),
            push: Push::default(),
        };
        let envs = (0..n).map(|i| One { rng: Rng::new(seed.wrapping_mul(104_729) + i as u64), ..proto.clone() }).collect();
        HuntOne { templates, envs, outcomes: Vec::new() }
    }

    pub fn world(&self, i: usize) -> &World {
        &self.envs[i].world
    }

    /// (villager, target, helpers, TC, decision index) of env `i`.
    pub fn view(&self, i: usize) -> (Option<EntityId>, EntityId, Vec<EntityId>, Vec2, u32) {
        let e = &self.envs[i];
        (e.me, e.target, e.helpers.iter().map(|h| h.0).collect(), e.tc, e.t)
    }

    fn write_all(&self, obs: &mut [f32], mask: &mut [bool]) {
        obs.par_chunks_mut(OBS).zip(mask.par_chunks_mut(ACT)).zip(self.envs.par_iter()).for_each(|((o, m), e)| e.write(o, m));
    }
}

impl VecEnv for HuntOne {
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
        self.write_all(obs, mask);
    }
    fn step(&mut self, act: &[usize], obs: &mut [f32], mask: &mut [bool], rew: &mut [f32], done: &mut [bool]) -> Vec<Episode> {
        let t = &self.templates;
        let out: Vec<(f32, bool, Option<(Episode, HuntOneOutcome)>)> = self
            .envs
            .par_iter_mut()
            .zip(act.par_iter())
            .map(|(e, &a)| {
                let (r, d) = e.step(a);
                let fin = d.then(|| (Episode { ret: e.ret, len: e.t, success: e.oc.finished }, e.oc));
                if d {
                    e.reset(t);
                }
                (r, d, fin)
            })
            .collect();
        let mut eps = Vec::new();
        for (i, (r, d, fin)) in out.into_iter().enumerate() {
            rew[i] = r;
            done[i] = d;
            if let Some((ep, oc)) = fin {
                eps.push(ep);
                self.outcomes.push(oc);
            }
        }
        self.write_all(obs, mask);
        eps
    }
}

/// Baseline: walk to where the target was seen, then Gather it and let the engine do the
/// rest (shoot, butcher, carry to the nearest drop site, come back).
pub fn gather_target(obs: &[f32], mask: &[bool]) -> usize {
    if obs[0] == 0.0 || obs[14] > 0.0 {
        return 0;
    }
    if obs[13] >= 1.0 && mask[10] {
        // Full (10) and standing: take it home.
        return 10;
    }
    if mask[9] {
        return 9;
    }
    if obs[6] <= 0.0 && mask[10] {
        // Target eaten up: take home what is left in hand.
        return 10;
    }
    if obs[15] > 0.0 {
        return 0;
    }
    toward(Vec2::new(obs[3], obs[4]), mask)
}

/// Baseline: first walk round to the far side of the target (seen from its nearest drop
/// site, 1.5 tiles out) so it runs homewards when it flees, then as `gather_target`.
pub fn approach_from_behind(obs: &[f32], mask: &[bool]) -> usize {
    if obs[0] == 0.0 || obs[14] > 0.0 {
        return 0;
    }
    let target = Vec2::new(obs[3], obs[4]) * 10.0;
    let drop = Vec2::new(obs[9], obs[10]) * 20.0;
    let alive = obs[5] == 0.0;
    if alive && obs[17] > 0.0 {
        let behind = target + (target - drop).normalize_or_zero() * 1.5;
        if behind.length() > 1.0 && target.length() > 1.0 {
            return toward(behind, mask);
        }
    }
    gather_target(obs, mask)
}

pub(crate) fn toward(goal: Vec2, mask: &[bool]) -> usize {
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

/// Baseline: push the live target to within `PUSH_TO` tiles of its nearest drop site
/// (stand 1.2 tiles behind it, on the far side; a gazelle flees about 2.7 tiles from a
/// villager within about 1.4), then as `gather_target`. Short carries, and a live gazelle
/// does not rot.
pub fn push_home(obs: &[f32], mask: &[bool]) -> usize {
    const PUSH_TO: f32 = 4.0;
    if obs[0] == 0.0 || obs[14] > 0.0 {
        return 0;
    }
    let target = Vec2::new(obs[3], obs[4]) * 10.0;
    let drop = Vec2::new(obs[9], obs[10]) * 20.0;
    if obs[5] == 0.0 && obs[17] > 0.0 && target.distance(drop) > PUSH_TO {
        let behind = target + (target - drop).normalize_or_zero() * 1.2;
        return toward(behind, mask);
    }
    gather_target(obs, mask)
}

/// `push_home` with the skill's own high-level actions (11 walk to the target, 12 push):
/// the teacher for behavior cloning.
pub fn push_home_hl(obs: &[f32], mask: &[bool]) -> usize {
    if obs[0] == 0.0 || obs[14] > 0.0 {
        return 0;
    }
    let target = Vec2::new(obs[3], obs[4]) * 10.0;
    if obs[18] > 0.0 {
        return 0;
    }
    if mask[12] {
        return 12;
    }
    if obs[13] >= 1.0 && mask[10] {
        // Full (10) and standing: take it home.
        return 10;
    }
    if mask[9] {
        return 9;
    }
    if obs[6] <= 0.0 && mask[10] {
        return 10;
    }
    if obs[15] > 0.0 {
        return 0;
    }
    if mask[11] { 11 } else { toward(target, mask) }
}
