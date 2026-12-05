//! `SănVoi`: hunt an elephant with a few villagers (docs/HIERARCHY_DRAFT.md).
//!
//! Reads only [`Belief`], approaches unseen elephants via `Move` until visible so
//! `World::check_command` always allows `Gather`, emits exclusively through [`Ctx::emit`],
//! and drains cargo cleanly on [`Skill::cancel`].

use super::{Belief, Ctx, Skill, Status, drain_cargo};
use aoe_core::{Command, EntityId, EntityState, UnitKind, World};
use aoe_env::scenario::open_tile_near;
use glam::Vec2;

/// A butcher leaves its job once the elephant's way left to `wait_at` is within its own
/// way there plus this (the user: arrive ~3 tiles before the elephant, no waiting).
pub const BUTCHER_LEAD: f32 = 8.0;
/// The lurer within this of a called butcher: all throw (the user).
const MEET_DIST: f32 = 3.0;
/// The lurer throws from this far out (centre to centre; spear reach is a 4-tile gap).
const STAND: f32 = 4.0;
/// The elephant this near the target (way left): no lure, all kill it there.
const NEAR_HOME: f32 = 8.0;
/// The lurer keeps throwing while the elephant is at least this far (centre to centre)...
const WEAR_SAFE: f32 = 3.5;
/// ...and above this many hit points (3 spears: it must not die far from home).
const WEAR_MIN_HP: f32 = 12.0;
/// A butcher this near `wait_at` is home.
const AT_HOME: f32 = 2.5;
/// The butchers throw only once the elephant is this near `wait_at` (never on the way).
const KILL_DIST: f32 = 3.0;
/// The lurer's carrot: this far ahead along the route.
const CARROT: f32 = 4.0;
/// No one walks nearer the elephant than this (the user: never stand near it).
const SAFE_GAP: f32 = 3.0;
/// The lurer waits once the elephant falls this far inside its sight edge, and walks on
/// again when it is `RESUME` tiles further in (well out of its reach, ~2.2 tiles).
const HOLD_MARGIN: f32 = 0.3;
const RESUME: f32 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Lure,
    Direct,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The lurer walks up and throws; the waiters stay on their jobs until matching distance.
    Throw,
    /// The lurer walks home with the elephant after it.
    Lead,
    /// All hunt it, then cut and carry the meat.
    Hunt,
}

#[derive(Clone)]
pub struct ElephantHunt {
    /// The drop site the elephant is led to (may still be a foundation).
    pub site: EntityId,
    /// The 5 butchers picked at the start (the user): they keep their jobs until called;
    /// the lurer throws only once every one of them is nearer `wait_at` than the elephant
    /// by `BUTCHER_LEAD`. Kept up to date by `AgeUp` (a lost one is replaced).
    pub team: Vec<EntityId>,
    /// Butchers sent to finish a foundation drop site after the kill.
    building: Vec<EntityId>,
    /// The lurer was sent to throw (the elephant is after someone else).
    lurer_throw: bool,
    /// Whom the elephant was after last step (Hunt).
    last_aggro: Option<EntityId>,
    /// The lurer's throwing spot on the way home (fixed once picked).
    stand_at: Option<Vec2>,
    pub way: Way,
    pub el: EntityId,
    pub lurer: EntityId,
    pub waiters: Vec<EntityId>,
    pub wait_at: Vec2,
    phase: Phase,
    hp0: f32,
    last_pos: Vec2,
    /// Frames in a row the elephant was after no one while being led.
    calm: u32,
    unseen_ticks: u32,
    wait_ticks: u32,
    step_cd: u32,
    throw_ordered: bool,
    approaching: bool,
    hunt_ordered: bool,
    /// The elephant gave up the chase: hunted where it stands.
    pub gave_up: bool,
    /// The lurer stands, waiting for the elephant to catch up.
    holding: bool,
    called: Vec<EntityId>,
    cancelling: bool,
    drain_ticks: u32,
    /// The walk from the elephant to the drop site (`drop_route`), and the site itself.
    route: Vec<Vec2>,
    site_pos: Vec2,
    site_half: f32,
    /// Lead: where the elephant stood when it last moved a tile, and frames since.
    stall_pos: Vec2,
    stall_ticks: u32,
    /// The lurer's last Move target (re-ordered only when it moves on).
    lead_target: Option<Vec2>,
    /// The route segment the lurer is on (only moves forward).
    route_k: usize,
    /// The lurer–elephant gap half a second ago (is it closing?).
    gap_then: f32,
    /// The elephant is down: the lurer leaves (it only lures, the user), free for a job.
    lurer_out: bool,
}

/// The least gap from `el` along the straight walk `a` → `b`.
fn seg_gap(a: Vec2, b: Vec2, el: Vec2) -> f32 {
    let ab = b - a;
    let t = if ab.length_squared() > 0.0 { ((el - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
    (a + ab * t).distance(el)
}

impl ElephantHunt {
    /// `vils`: the first is the lurer. None when not in `belief` or no drop site reachable.
    pub fn new(w: &World, belief: &Belief, el: EntityId, vils: &[EntityId], way: Way) -> Option<Self> {
        if vils.is_empty() {
            return None;
        }
        let e = belief.wildlife_by_id(el)?;
        // A Storage Pit still being built counts (it is built before the meat, the user).
        let (site, path, _) = crate::envs::hunt_one::drop_route_opt(w, e.pos, true)?;
        let d = belief.own_entity(site)?;
        let end = path.last().copied().unwrap_or(e.pos);
        let out = (end - d.pos).normalize_or_zero();
        let wait_at = open_tile_near(w, end + out);
        let (fw, fh) = d.kind.footprint();
        let route: Vec<Vec2> = std::iter::once(e.pos).chain(path.iter().copied()).collect();
        Some(Self {
            site,
            route,
            site_pos: d.pos,
            site_half: fw.max(fh) as f32 * 0.5,
            stall_pos: e.pos,
            stall_ticks: 0,
            lead_target: None,
            route_k: 0,
            gap_then: 0.0,
            lurer_out: false,
            team: Vec::new(),
            building: Vec::new(),
            lurer_throw: false,
            last_aggro: None,
            stand_at: None,
            way,
            el,
            lurer: vils[0],
            waiters: vils[1..].to_vec(),
            wait_at,
            phase: if way == Way::Direct { Phase::Hunt } else { Phase::Throw },
            hp0: e.hp,
            last_pos: e.pos,
            calm: 0,
            unseen_ticks: 0,
            wait_ticks: 0,
            step_cd: 0,
            throw_ordered: false,
            approaching: false,
            hunt_ordered: false,
            gave_up: false,
            holding: false,
            called: Vec::new(),
            cancelling: false,
            drain_ticks: 0,
        })
    }

    pub fn phase_name(&self) -> &'static str {
        match self.phase {
            Phase::Throw => "throw",
            Phase::Lead => "lead",
            Phase::Hunt => "hunt",
        }
    }

    pub fn is_luring(&self) -> bool {
        self.phase != Phase::Hunt
    }

    pub fn is_cancelling(&self) -> bool {
        self.cancelling
    }

    pub fn is_called(&self, v: EntityId) -> bool {
        self.called.contains(&v)
    }

    pub fn lurer_alive(&self, belief: &Belief) -> bool {
        belief.own_entity(self.lurer).is_some_and(|e| e.is_alive())
    }

    pub fn alive_waiter_count(&self, belief: &Belief) -> usize {
        self.waiters
            .iter()
            .filter(|&&v| belief.own_entity(v).is_some_and(|e| e.is_alive()))
            .count()
    }

    pub fn needs_waiters(&self, belief: &Belief) -> bool {
        !self.cancelling
            && belief
                .wildlife_by_id(self.el)
                .is_some_and(|e| e.is_live_wildlife() || ((e.is_carcass || e.is_dying || e.hp <= 0.0) && e.resource_left > 0.0))
    }

    /// Remaining elephant travel distance to `wait_at` (including remaining approach during `Throw`).
    pub fn remaining_dist(&self, _belief: &Belief) -> f32 {
        let el_dist = self.last_pos.distance(self.wait_at);
        match self.phase {
            // The elephant moves only after the throw: its way is from where it stands.
            Phase::Throw | Phase::Lead => el_dist,
            Phase::Hunt => 0.0,
        }
    }

    /// Dynamically recruits an additional waiter/butcher, issuing its current phase order.
    pub fn add_waiter(&mut self, ctx: &mut Ctx, belief: &Belief, v: EntityId) -> bool {
        if v == self.lurer || self.waiters.contains(&v) {
            return false;
        }
        self.waiters.push(v);
        if !self.called.contains(&v) {
            self.called.push(v);
        }
        if self.phase == Phase::Hunt {
            if belief.wildlife_by_id(self.el).is_some_and(|e| e.visible_now) {
                ctx.emit(Command::Gather { units: vec![v], target: self.el });
            } else {
                ctx.emit(Command::Move { units: vec![v], target: self.last_pos });
            }
        } else {
            let target = self.slot(v);
            ctx.emit(Command::Move { units: vec![v], target });
        }
        true
    }

    /// Registers a waiter whose initial command is handled externally (e.g. joining a carcass).
    pub fn add_waiter_passive(&mut self, v: EntityId) {
        if v != self.lurer && !self.waiters.contains(&v) {
            self.waiters.push(v);
            if !self.called.contains(&v) {
                self.called.push(v);
            }
        }
    }

    pub fn units(&self) -> Vec<EntityId> {
        std::iter::once(self.lurer).filter(|_| !self.lurer_out).chain(self.waiters.iter().copied()).collect()
    }

    /// While the lurer walks out (before the spear, the user): a nearer drop site, even one
    /// just placed, becomes the lure's home; after the spear the home stays fixed.
    fn replan(&mut self, ctx: &mut Ctx, belief: &Belief, el_pos: Vec2) {
        let Some((site, path, len)) = crate::envs::hunt_one::drop_route_opt(ctx.world, el_pos, true) else { return };
        if site == self.site || len + 2.0 >= self.route_len(el_pos) {
            return;
        }
        let Some(d) = belief.own_entity(site) else { return };
        let end = path.last().copied().unwrap_or(el_pos);
        let wait_at = open_tile_near(ctx.world, end + (end - d.pos).normalize_or_zero());
        let (fw, fh) = d.kind.footprint();
        let half = fw.max(fh) as f32 * 0.5;
        self.site = site;
        self.site_pos = d.pos;
        self.site_half = half;
        self.wait_at = wait_at;
        self.route = std::iter::once(el_pos).chain(path.iter().copied()).collect();
        self.route_k = 0;
        self.stand_at = None;
        let called: Vec<EntityId> = self.called.iter().copied().filter(|v| self.waiters.contains(v)).collect();
        self.to_slots(ctx, &called);
    }

    /// The spot `dist` along the route from its start (the elephant).
    fn route_point(&self, w: &World, dist: f32) -> Vec2 {
        let mut left = dist;
        for q in self.route.windows(2) {
            let l = q[0].distance(q[1]);
            if l >= left {
                return open_tile_near(w, q[0] + (q[1] - q[0]) / l.max(1e-3) * left);
            }
            left -= l;
        }
        self.route.last().copied().unwrap_or(self.wait_at)
    }

    /// The elephant's way home along the current route from `el_pos`.
    fn route_len(&self, el_pos: Vec2) -> f32 {
        let mut at = el_pos;
        let mut len = 0.0;
        for &p in self.route.iter().skip(1) {
            len += at.distance(p);
            at = p;
        }
        len
    }

    /// The row spot of waiter `v` (by its place in `waiters`).
    fn slot(&self, _v: EntityId) -> Vec2 {
        self.wait_at
    }

    /// Sends each of `vs` to its own row spot.
    fn to_slots(&self, ctx: &mut Ctx, vs: &[EntityId]) -> bool {
        let mut ok = false;
        for &v in vs {
            ok |= ctx.emit(Command::Move { units: vec![v], target: self.slot(v) });
        }
        ok
    }

    fn alive(&self, belief: &Belief) -> Vec<EntityId> {
        self.units()
            .into_iter()
            .filter(|&v| belief.own_entity(v).is_some_and(|e| e.is_alive()))
            .collect()
    }

    fn lead_back(&self, w: &World, from_el: Vec2) -> Vec2 {
        let dir = (self.wait_at - from_el).normalize_or_zero();
        open_tile_near(w, self.wait_at + dir * 2.5)
    }

    /// Where the lurer walks while leading: the first route node `CARROT` tiles on from its
    /// spot on the route (the segment index only moves forward, so no back and forth);
    /// near home, round to the far side of the drop site (the elephant has to walk round
    /// the building while the butchers throw).
    fn carrot(&mut self, w: &World, lurer: Vec2, el: Vec2) -> Vec2 {
        if lurer.distance(self.site_pos) <= self.site_half + 2.5 || lurer.distance(self.wait_at) <= 2.0 {
            // Home: on past the lure spot, away from the elephant (no circling, the user).
            let b = self.lead_back(w, el);
            return if self.safe(lurer, b, el) { b } else { self.flee_spot(w, lurer, el) };
        }
        let n = self.route.len();
        // The nearest segment from `route_k` on, within reach (no jump far down the route).
        let mut best = (f32::INFINITY, self.route_k);
        for k in self.route_k..n.saturating_sub(1) {
            let (a, b) = (self.route[k], self.route[k + 1]);
            let ab = b - a;
            let t = if ab.length_squared() > 0.0 { ((lurer - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
            let d = (a + ab * t).distance(lurer);
            if d < best.0 - 0.01 {
                best = (d, k);
            }
            if a.distance(lurer) > best.0 + 8.0 && k > self.route_k + 2 {
                break;
            }
        }
        self.route_k = best.1;
        let mut left = CARROT;
        let mut at = lurer;
        for &p in &self.route[(self.route_k + 1).min(n)..] {
            left -= at.distance(p);
            at = p;
            if left <= 0.0 {
                return p;
            }
        }
        let b = self.lead_back(w, el);
        if self.safe(lurer, b, el) { b } else { self.flee_spot(w, lurer, el) }
    }

    /// A walk `from` → `to` keeps out of the elephant's reach and ends further from it.
    fn safe(&self, from: Vec2, to: Vec2, el: Vec2) -> bool {
        to.distance(el) >= from.distance(el) + 0.5 && seg_gap(from, to, el) >= SAFE_GAP.min(from.distance(el) - 0.2)
    }

    /// A spot at least 3 tiles further from the elephant: the best of `step_away` steps
    /// of 2.5 and 4 tiles (a building or trees may block one side).
    fn flee_spot(&self, w: &World, from: Vec2, el: Vec2) -> Vec2 {
        let away = (from - el).normalize_or(Vec2::X);
        let mut best = (from, from.distance(el));
        for len in [4.0f32, 2.5] {
            for deg in [0.0f32, 35.0, -35.0, 70.0, -70.0, 110.0, -110.0] {
                let p = open_tile_near(w, from + Vec2::from_angle(deg.to_radians()).rotate(away) * len);
                if p.distance(from) <= len + 1.0 && p.distance(el) > best.1 + 0.3 {
                    best = (p, p.distance(el));
                }
            }
        }
        best.0
    }

    /// Sends each waiter to `wait_at` only once the elephant's remaining distance matches
    /// (becomes `<=`) that individual waiter's distance to `wait_at`.
    fn call(&mut self, ctx: &mut Ctx, belief: &Belief, units: &[EntityId]) {
        let rem = self.remaining_dist(belief);
        let go: Vec<EntityId> = self
            .waiters
            .iter()
            .copied()
            .filter(|v| units.contains(v) && !self.called.contains(v))
            .filter(|&v| belief.own_entity(v).is_some_and(|u| rem <= u.pos.distance(self.wait_at) + BUTCHER_LEAD))
            .collect();
        if !go.is_empty() && self.to_slots(ctx, &go) {
            self.called.extend(go);
        }
        let stalled: Vec<EntityId> = self
            .called
            .iter()
            .copied()
            .filter(|v| units.contains(v))
            .filter(|&v| {
                belief
                    .own_entity(v)
                    .is_some_and(|u| matches!(u.state, EntityState::Idle) && u.pos.distance(self.slot(v)) > 1.0)
            })
            .collect();
        if !stalled.is_empty() {
            self.to_slots(ctx, &stalled);
        }
    }

    fn all_hunt(&mut self, ctx: &mut Ctx, visible_now: bool, units: &[EntityId]) -> Status {
        self.phase = Phase::Hunt;
        for &v in units {
            if v != self.lurer && !self.called.contains(&v) {
                self.called.push(v);
            }
        }
        // The lurer is the one it is after: it keeps running (the Hunt phase dodge).
        let go: Vec<EntityId> = units.iter().copied().filter(|&v| v != self.lurer).collect();
        if visible_now {
            if ctx.emit(Command::Gather { units: go, target: self.el }) {
                self.hunt_ordered = true;
            }
        } else {
            ctx.emit(Command::Move { units: go, target: self.last_pos });
        }
        Status::Running
    }

    fn finish(&mut self, ctx: &mut Ctx, units: &[EntityId]) -> Status {
        // Stop them, else the engine sends them on to the next animal.
        ctx.emit(Command::Stop { units: units.to_vec() });
        Status::Done
    }
}

impl Skill for ElephantHunt {
    fn step(&mut self, ctx: &mut Ctx, belief: &Belief) -> Status {
        let units = self.alive(belief);
        if units.is_empty() {
            return Status::Failed;
        }
        if self.cancelling {
            return if drain_cargo(ctx, belief, &units, &mut self.drain_ticks) {
                self.waiters.clear();
                Status::Cancelled
            } else {
                Status::Running
            };
        }

        let Some(e) = belief.wildlife_by_id(self.el) else {
            return if drain_cargo(ctx, belief, &units, &mut self.drain_ticks) {
                if self.phase == Phase::Hunt || self.hunt_ordered {
                    Status::Done
                } else {
                    Status::Failed
                }
            } else {
                Status::Running
            };
        };

        let carrying = units
            .iter()
            .any(|&v| belief.own_entity(v).is_some_and(|u| u.carry_amount > 0.0));

        if e.is_carcass || e.is_dying || e.hp <= 0.0 {
            if !self.lurer_out && !self.waiters.is_empty() {
                self.lurer_out = true;
                ctx.emit(Command::Stop { units: vec![self.lurer] });
            }
            if e.visible_now {
                self.last_pos = e.pos;
                self.unseen_ticks = 0;
            }
            // The drop site is still a foundation: build it first, then the meat (the user).
            if e.resource_left > 0.0
                && let Some(d) = belief.own_entity(self.site).filter(|d| !d.is_completed)
            {
                let free: Vec<EntityId> = units
                    .iter()
                    .copied()
                    .filter(|&v| {
                        belief.own_entity(v).is_some_and(|u| {
                            !self.building.contains(&v) || matches!(u.state, EntityState::Idle)
                        })
                    })
                    .collect();
                if !free.is_empty() && ctx.emit(Command::RepairOrBuild { builders: free.clone(), target: d.id }) {
                    self.building.extend(free);
                    self.hunt_ordered = false;
                }
                return Status::Running;
            }
            // Every idle one goes back to the meat, a part load in hand too (one that stepped
            // back from the elephant with meat stood there till the carcass was empty).
            if e.resource_left > 0.0 {
                if e.visible_now {
                    if !self.hunt_ordered {
                        if ctx.emit(Command::Gather { units: units.clone(), target: self.el }) {
                            self.hunt_ordered = true;
                        }
                    } else {
                        let idle: Vec<EntityId> = units
                            .iter()
                            .copied()
                            .filter(|&v| {
                                belief
                                    .own_entity(v)
                                    .is_some_and(|u| matches!(u.state, EntityState::Idle))
                            })
                            .collect();
                        if !idle.is_empty() {
                            ctx.emit(Command::Gather { units: idle, target: self.el });
                        }
                    }
                } else {
                    let idle: Vec<EntityId> = units
                        .iter()
                        .copied()
                        .filter(|&v| {
                            belief
                                .own_entity(v)
                                .is_some_and(|u| matches!(u.state, EntityState::Idle))
                        })
                        .collect();
                    if !idle.is_empty() {
                        ctx.emit(Command::Move { units: idle, target: self.last_pos });
                    }
                }
                return Status::Running;
            }
            if carrying {
                return if drain_cargo(ctx, belief, &units, &mut self.drain_ticks) {
                    Status::Done
                } else {
                    Status::Running
                };
            }
            return self.finish(ctx, &units);
        }

        let (el_pos, visible_now, el_hp, el_aggro) = (e.pos, e.visible_now, e.hp, e.aggro);
        if visible_now {
            self.last_pos = el_pos;
            self.unseen_ticks = 0;
        } else {
            self.unseen_ticks += 1;
        }

        if self.phase != Phase::Hunt {
            self.call(ctx, belief, &units);
        }
        self.step_cd = self.step_cd.saturating_sub(1);

        match self.phase {
            Phase::Throw => {
                if !self.throw_ordered && ctx.world.tick % aoe_core::types::TICK_RATE as u64 == 0 {
                    self.replan(ctx, belief, el_pos);
                }
                // Throw only once every butcher can reach the lure spot by the time the
                // elephant does (a drop site near the elephant, butchers far off): else the
                // lurer waits out of reach while `call` brings them in.
                let el_dist = self.last_pos.distance(self.wait_at);
                // The user: all 5 butchers must be `BUTCHER_LEAD` nearer home than the
                // elephant before the spear (the far ones walk in meanwhile).
                let team: Vec<_> = self
                    .team
                    .iter()
                    .chain(self.waiters.iter())
                    .filter_map(|&v| belief.own_entity(v))
                    .filter(|u| u.is_alive())
                    .collect();
                let mut ids: Vec<EntityId> = team.iter().map(|u| u.id).collect();
                ids.sort();
                ids.dedup();
                // 5 from `AgeUp`; a hunt given its butchers up front (tests) waits for those.
                let need = if self.team.is_empty() { self.waiters.len() } else { 5 };
                let team_ready = ids.len() >= need
                    && team.iter().all(|u| {
                        let d = u.pos.distance(self.wait_at);
                        d + BUTCHER_LEAD <= el_dist + 0.5 || d <= 1.5
                    });
                // Near the target already (the user): no lure, everyone kills it here once
                // the 5 are in.
                if el_dist <= NEAR_HOME && (team_ready || self.wait_ticks >= 60 * aoe_core::types::TICK_RATE as u32) {
                    return self.all_hunt(ctx, visible_now, &units);
                }
                let throw_now =
                    self.throw_ordered || team_ready || self.wait_ticks >= 90 * aoe_core::types::TICK_RATE as u32;
                // The lurer throws from between the elephant and the target, a spear's range
                // out (the user): it then runs straight home, never past the elephant.
                // A fixed spot on the shortest way home, `STAND` along it from the elephant
                // (the user); the lead home then follows that same way (`carrot`).
                if !self.throw_ordered && self.route.first().is_some_and(|r| r.distance(self.last_pos) > 2.0) {
                    if let Some((_, path, _)) = crate::envs::hunt_one::drop_route_opt(ctx.world, self.last_pos, true) {
                        self.route = std::iter::once(self.last_pos).chain(path.iter().copied()).collect();
                        self.route_k = 0;
                        self.stand_at = None;
                    }
                }
                // Picked once (a free tile can change as units walk over it).
                let stand = match self.stand_at {
                    Some(p) => p,
                    None => {
                        let p = self.route_point(ctx.world, STAND);
                        self.stand_at = Some(p);
                        p
                    }
                };
                let lurer = belief.own_entity(self.lurer);
                // There: within a spear's range and on the target's side of it (the exact
                // tile may be taken).
                // The spot itself, or as near as the walk got (it may be taken or cut off):
                // stopped, within reach of a throw and on the target's side.
                let at_stand = lurer.is_some_and(|l| {
                    l.pos.distance(stand) <= 1.0
                        || (matches!(l.state, EntityState::Idle)
                            && (l.pos.distance(stand) <= 2.5
                                || (l.pos.distance(self.last_pos) <= STAND + 1.5
                                    && l.pos.distance(self.wait_at) < el_dist)))
                });
                let throwing = lurer.is_some_and(|u| matches!(u.state, EntityState::Gather { target, .. } if target == self.el));
                if !self.throw_ordered {
                    self.wait_ticks += 1;
                }
                if at_stand && !visible_now && self.last_pos.distance(stand) > 2.0 {
                    // Out of sight from there (it can only be thrown at when seen): the
                    // spot moves a tile nearer, still on the way home.
                    let p = open_tile_near(ctx.world, stand + (self.last_pos - stand).normalize_or_zero());
                    self.stand_at = Some(p);
                    ctx.emit(Command::Move { units: vec![self.lurer], target: p });
                    self.lead_target = Some(p);
                } else if at_stand && throw_now && el_dist > NEAR_HOME {
                    self.holding = false;
                    if !self.throw_ordered || !throwing {
                        if ctx.emit(Command::Gather { units: vec![self.lurer], target: self.el }) {
                            self.throw_ordered = true;
                            self.approaching = false;
                        }
                    }
                } else if at_stand && !self.throw_ordered {
                    // Wait there, out of its reach, for the butchers.
                    if !self.holding {
                        self.holding = true;
                        ctx.emit(Command::Stop { units: vec![self.lurer] });
                    }
                } else if !self.throw_ordered {
                    self.holding = false;
                    let moved = self.lead_target.is_none_or(|t| t.distance(stand) > 1.0);
                    let idle = lurer.is_some_and(|u| matches!(u.state, EntityState::Idle));
                    if (moved || idle || !self.approaching)
                        && ctx.emit(Command::Move { units: vec![self.lurer], target: stand })
                    {
                        self.approaching = true;
                        self.lead_target = Some(stand);
                    }
                }

                // Wear it down first (the user, as AoE players do): after the first hit the
                // lurer keeps throwing while the elephant is still `WEAR_SAFE` away, and leads
                // only once it comes nearer (or is down to `WEAR_MIN_HP`, not to die out there).
                let wearing = visible_now
                    && el_hp < self.hp0
                    && el_hp > WEAR_MIN_HP
                    && belief.own_entity(self.lurer).is_some_and(|l| l.pos.distance(el_pos) >= WEAR_SAFE);
                if wearing {
                    if belief.own_entity(self.lurer).is_some_and(|u| matches!(u.state, EntityState::Idle)) {
                        ctx.emit(Command::Gather { units: vec![self.lurer], target: self.el });
                    }
                } else if visible_now && el_hp < self.hp0 {
                    self.phase = Phase::Lead;
                    self.wait_ticks = 0;
                    self.holding = false;
                    self.stall_pos = el_pos;
                    self.stall_ticks = 0;
                    let lp = belief.own_entity(self.lurer).map_or(self.wait_at, |l| l.pos);
                    let target = self.carrot(ctx.world, lp, el_pos);
                    if ctx.emit(Command::Move { units: vec![self.lurer], target }) {
                        self.lead_target = Some(target);
                    }
                } else if !units.contains(&self.lurer) {
                    return self.all_hunt(ctx, visible_now, &units);
                }
            }
            Phase::Lead => {
                if !units.contains(&self.lurer) {
                    return self.all_hunt(ctx, visible_now, &units);
                }
                let tick = aoe_core::types::TICK_RATE as u32;
                let alive_waiters: Vec<EntityId> = self.waiters.iter().copied().filter(|v| units.contains(v)).collect();
                // Kill at home (the user): the elephant is at `wait_at`, the butchers came
                // in ~3 tiles ahead of it: all throw at once, no waiting.
                // The lurer reaches the butchers (the user): throw now, wherever (else they
                // block its way and the elephant catches it).
                let met = belief.own_entity(self.lurer).is_some_and(|l| {
                    alive_waiters
                        .iter()
                        .filter(|v| self.called.contains(v))
                        .filter_map(|&v| belief.own_entity(v))
                        // Only butchers already home (the user): one still on its way does
                        // not start the kill far out.
                        .filter(|u| u.pos.distance(self.wait_at) <= AT_HOME)
                        .any(|u| u.pos.distance(l.pos) <= MEET_DIST)
                });
                if visible_now && (met || el_pos.distance(self.wait_at) <= KILL_DIST) {
                    let late: Vec<EntityId> =
                        alive_waiters.iter().copied().filter(|v| !self.called.contains(v)).collect();
                    if !late.is_empty() && self.to_slots(ctx, &late) {
                        self.called.extend(late);
                    }
                    return self.all_hunt(ctx, visible_now, &units);
                }
                let vil_los = ctx.world.stats_for(belief.player).get(UnitKind::Villager).los;
                let hold_gap = vil_los - HOLD_MARGIN;
                if let Some(l) = belief.own_entity(self.lurer) {
                    let gap = l.pos.distance(self.last_pos);
                    let idle = matches!(l.state, EntityState::Idle);
                    let closing = gap < self.gap_then - 0.1;
                    if ctx.world.tick % 15 == 0 {
                        self.gap_then = gap;
                    }
                    if !visible_now && self.unseen_ticks >= tick {
                        // Lost sight of it: walk back toward where it was seen.
                        self.holding = false;
                        if self.step_cd == 0 || idle {
                            ctx.emit(Command::Move { units: vec![self.lurer], target: self.last_pos });
                            self.lead_target = None;
                            self.step_cd = tick;
                        }
                    } else if !self.holding && gap >= hold_gap && !closing {
                        // Far ahead: wait for it (never when it is within reach).
                        self.holding = true;
                        ctx.emit(Command::Stop { units: vec![self.lurer] });
                    } else if self.holding && gap > hold_gap - RESUME && !closing {
                        // Keep waiting.
                    } else {
                        let target = self.carrot(ctx.world, l.pos, self.last_pos);
                        let moved = self.lead_target.is_none_or(|t| t.distance(target) > 1.0);
                        if self.holding || idle || (moved && self.step_cd == 0) {
                            self.holding = false;
                            if ctx.emit(Command::Move { units: vec![self.lurer], target }) {
                                self.lead_target = Some(target);
                                self.step_cd = 5;
                            }
                        }
                    }
                }
                // Only a seen elephant after no one has given up (unseen: the lurer goes back).
                let calm_now = visible_now && el_aggro.is_none();
                self.calm = if calm_now { self.calm + 1 } else { 0 };
                if self.calm >= tick {
                    self.gave_up = true;
                    return self.all_hunt(ctx, visible_now, &units);
                }
            }
            Phase::Hunt => {
                // The one the elephant is after steps back while it is in reach; the others
                // throw (it turns on whoever hit it last).
                // The user: whoever it is after keeps running; the moment it turns on someone
                // else, the one it left throws again.
                let switched = self.last_aggro != el_aggro;
                if switched {
                    if let Some(p) = self.last_aggro
                        && units.contains(&p)
                        && visible_now
                    {
                        ctx.emit(Command::Gather { units: vec![p], target: self.el });
                    }
                    self.last_aggro = el_aggro;
                }
                if let Some(t) = el_aggro
                    && units.contains(&t)
                    && let Some(u) = belief.own_entity(t)
                    && (switched || self.step_cd == 0 || matches!(u.state, EntityState::Idle))
                {
                    let target = self.flee_spot(ctx.world, u.pos, el_pos);
                    ctx.emit(Command::Move { units: vec![t], target });
                    self.step_cd = 10;
                    self.hunt_ordered = true;
                }
                // The lurer runs while the elephant is after it, and throws as soon as it
                // turns on someone else (the user); the others throw again only once well out
                // of its reach.
                let lurer = self.lurer;
                if el_aggro == Some(lurer) {
                    self.lurer_throw = false;
                } else if visible_now && !self.lurer_throw && units.contains(&lurer) {
                    if ctx.emit(Command::Gather { units: vec![lurer], target: self.el }) {
                        self.lurer_throw = true;
                    }
                }
                let chased_near = |v: EntityId| Some(v) == el_aggro;
                if visible_now {
                    if !self.hunt_ordered {
                        let go: Vec<EntityId> = units.iter().copied().filter(|&v| !chased_near(v)).collect();
                        if ctx.emit(Command::Gather { units: go, target: self.el }) {
                            self.hunt_ordered = true;
                        }
                    } else {
                        let idle: Vec<EntityId> = units
                            .iter()
                            .copied()
                            .filter(|&v| !chased_near(v))
                            .filter(|&v| belief.own_entity(v).is_some_and(|u| matches!(u.state, EntityState::Idle)))
                            .collect();
                        if !idle.is_empty() {
                            ctx.emit(Command::Gather { units: idle, target: self.el });
                        }
                    }
                } else {
                    let idle: Vec<EntityId> = units
                        .iter()
                        .copied()
                        .filter(|&v| belief.own_entity(v).is_some_and(|u| matches!(u.state, EntityState::Idle)))
                        .collect();
                    if !idle.is_empty() {
                        ctx.emit(Command::Move { units: idle, target: self.last_pos });
                    }
                }
            }
        }
        Status::Running
    }

    fn cancel(&mut self, ctx: &mut Ctx, belief: &Belief) -> Status {
        self.cancelling = true;
        self.step(ctx, belief)
    }

    fn value(&self, belief: &Belief) -> f32 {
        if self.cancelling {
            return 0.0;
        }
        belief
            .wildlife_by_id(self.el)
            .map_or(0.0, |e| if e.is_carcass { e.resource_left } else if e.is_live_wildlife() { 300.0 } else { 0.0 })
    }

    fn units(&self) -> Vec<EntityId> {
        self.units()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envs::hunt::template;
    use crate::skills::{EmitStats, P1};
    use aoe_core::PlayerId;
    use aoe_core::fog::SightArea;

    struct Setup {
        w: World,
        belief: Belief,
        el: EntityId,
        lurer: EntityId,
        /// Farthest from `wait_at` first.
        waiters: Vec<EntityId>,
    }

    /// TC map, an elephant ~20 tiles out, the lurer by the TC and 4 waiters at staggered
    /// distances (≈16, 12, 8, 4 tiles) from the lure spot, off the lure line.
    fn setup(seed: u64) -> Setup {
        let mut w = template(seed, None);
        w.retain_entities(|e| !(e.owner == P1 && e.kind == UnitKind::Villager));
        let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().pos;
        let (mw, mh) = (w.map.width as f32, w.map.height as f32);
        let inside = |p: Vec2| p.clamp(Vec2::splat(4.0), Vec2::new(mw - 4.0, mh - 4.0));
        let to_mid = (Vec2::new(mw, mh) * 0.5 - tc).normalize_or_zero();
        let at = open_tile_near(&w, inside(tc + to_mid * 20.0));
        let el = w.spawn_entity(PlayerId::GAIA, UnitKind::Elephant, at, 0, 1.0, (at.x as i32, at.y as i32));
        let lp = open_tile_near(&w, tc + to_mid * 3.0);
        let lurer = w.spawn_entity(P1, UnitKind::Villager, lp, 0, 1.0, (lp.x as i32, lp.y as i32));
        let scout = SightArea::Circle { player: P1.0, x: at.x as i32, y: at.y as i32, r: 5 };
        w.fog.explore(scout);
        let mut belief = Belief::new(&w, P1);
        w.fog.unexplore(scout);
        belief.update(&w);
        let wait_at = ElephantHunt::new(&w, &belief, el, &[lurer], Way::Lure).unwrap().wait_at;
        // Waiters off the lure line, on the side away from the elephant.
        let side = Vec2::new(-to_mid.y, to_mid.x);
        let back = -to_mid;
        let mut waiters = Vec::new();
        for d in [16.0f32, 12.0, 8.0, 4.0] {
            let p = open_tile_near(&w, inside(wait_at + (side * 0.8 + back * 0.6).normalize() * d));
            waiters.push(w.spawn_entity(P1, UnitKind::Villager, p, 0, 1.0, (p.x as i32, p.y as i32)));
        }
        w.step(&[]);
        belief.update(&w);
        waiters.sort_by(|a, b| {
            let d = |v: &EntityId| w.entity(*v).unwrap().pos.distance(wait_at);
            d(b).total_cmp(&d(a))
        });
        Setup { w, belief, el, lurer, waiters }
    }

    fn dead(w: &World, vs: &[EntityId]) -> usize {
        vs.iter().filter(|&&v| w.entity(v).is_none_or(|e| e.is_dying() || e.hp <= 0.0)).count()
    }

    #[test]
    fn lure_calls_waiters_individually_at_matching_distance() {
        let Setup { mut w, mut belief, el, lurer, waiters } = setup(1);
        let mut vils = vec![lurer];
        vils.extend(&waiters);
        let mut sk = ElephantHunt::new(&w, &belief, el, &vils, Way::Lure).unwrap();
        let wait_at = sk.wait_at;
        let start: Vec<Vec2> = waiters.iter().map(|&v| w.entity(v).unwrap().pos).collect();
        let hp0 = w.entity(el).unwrap().hp;
        let food0 = w.player(P1).resources.food;
        let mut call_tick = [u32::MAX; 4];
        let (mut cmds, mut stats) = (Vec::new(), EmitStats::default());
        let mut status = Status::Running;
        for f in 0..30 * 360u32 {
            let now = std::mem::take(&mut cmds);
            w.step(&now);
            belief.update(&w);
            let mut ctx = Ctx::new(&mut w, P1, &mut cmds, &mut stats);
            status = sk.step(&mut ctx, &belief);
            for (i, &v) in waiters.iter().enumerate() {
                let pos = w.entity(v).unwrap().pos;
                if call_tick[i] == u32::MAX {
                    if sk.is_called(v) {
                        call_tick[i] = f;
                        let el_hp = w.entity(el).map_or(0.0, |e| e.hp);
                        assert!(el_hp < hp0, "waiter {i} called before the elephant was hit");
                        let d_vil = pos.distance(wait_at);
                        let d_el = belief.wildlife_by_id(el).map_or(0.0, |e| e.pos.distance(wait_at));
                        assert!(
                            d_el <= d_vil + BUTCHER_LEAD + 0.15,
                            "waiter {i} called early: d_el {d_el:.2} > d_vil {d_vil:.2} + {BUTCHER_LEAD}"
                        );
                        if d_vil > 3.0 {
                            assert!(
                                d_el >= d_vil + BUTCHER_LEAD - 0.5,
                                "waiter {i} called late: d_el {d_el:.2} << d_vil {d_vil:.2} + {BUTCHER_LEAD}"
                            );
                        }
                    } else {
                        assert!(pos.distance(start[i]) < 0.05, "uncalled waiter {i} moved");
                    }
                }
            }
            if status != Status::Running {
                break;
            }
        }
        assert_eq!(status, Status::Done);
        assert!(call_tick.windows(2).all(|p| p[0] < p[1]), "call order {call_tick:?}");
        assert_eq!(dead(&w, &vils), 0);
        let got = w.player(P1).resources.food - food0; assert!(got >= 250.0, "food {got}");
        assert_eq!(stats.blocked_policy, 0);
    }

    #[test]
    fn lure_dynamic_waiter_recruitment_kills_and_butchers_cleanly() {
        let Setup { mut w, mut belief, el, lurer, waiters } = setup(2);
        let mut sk = ElephantHunt::new(&w, &belief, el, &[lurer], Way::Lure).unwrap();
        let wait_at = sk.wait_at;
        let food0 = w.player(P1).resources.food;
        let mut order = Vec::new();
        let (mut cmds, mut stats) = (Vec::new(), EmitStats::default());
        let mut status = Status::Running;
        for _ in 0..30 * 360u32 {
            let now = std::mem::take(&mut cmds);
            w.step(&now);
            belief.update(&w);
            let mut ctx = Ctx::new(&mut w, P1, &mut cmds, &mut stats);
            if sk.needs_waiters(&belief) {
                let rem = sk.remaining_dist(&belief);
                for &v in &waiters {
                    if !sk.waiters.contains(&v)
                        && belief.own_entity(v).is_some_and(|u| rem <= u.pos.distance(wait_at))
                        && sk.add_waiter(&mut ctx, &belief, v)
                    {
                        order.push(v);
                    }
                }
            }
            status = sk.step(&mut ctx, &belief);
            if status != Status::Running {
                break;
            }
        }
        assert_eq!(status, Status::Done);
        assert_eq!(order, waiters, "recruited farthest first");
        let mut all = vec![lurer];
        all.extend(&waiters);
        assert_eq!(dead(&w, &all), 0);
        let got = w.player(P1).resources.food - food0; assert!(got >= 250.0, "food {got}");
        assert_eq!(stats.blocked_policy, 0);
    }
}
