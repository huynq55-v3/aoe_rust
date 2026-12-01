//! `HáiQuả` / `ChặtGỗ` / mining (docs/HIERARCHY_DRAFT.md): villagers gather one kind of
//! Gaia resource (berry bushes, trees, gold, stone) at one place, with a drop site built
//! there first (`build`: a Granary for bushes, a Storage Pit for the rest) or carrying to
//! the nearest one already there.
//!
//! * The sources: bushes / mines chained to the first one with gaps of at most 3 tiles;
//!   trees, the ones nearest the first until they hold `amount`.
//! * The drop site goes where the walks from the sources to it are shortest in sum (from
//!   each source to the nearest point of the building), among the spots the engine accepts
//!   (`check_build_placement`, which needs part of it explored: picked once the villagers
//!   have seen the place). All the villagers build it, then gather. Until the site can be
//!   paid for, they gather to the nearest site there is.
//! * Trees: the ones a villager can walk up to (a walkable tile next to them), nearest the
//!   first tree, enough for what is still wanted.
//! * An idle villager carrying something drops it at the nearest site that takes it; an
//!   idle empty one goes to the source with the fewest gatherers, nearest the drop site.
//! * Done when `amount` has been delivered, or the sources are empty and nothing is carried.
//!
//! Measured by `bin/bench_harvest.rs`.

use super::{Cmds, P1, Status};
use aoe_core::{Command, EntityId, EntityState, UnitKind, World};
use glam::Vec2;

/// The drop site a villager builds for `kind`.
pub fn site_for(kind: UnitKind) -> UnitKind {
    if kind == UnitKind::BerryBush { UnitKind::Granary } else { UnitKind::StoragePit }
}

/// Sources chained to `first` with gaps of at most `gap` tiles.
pub fn cluster(w: &World, first: EntityId, gap: f32) -> Vec<EntityId> {
    let Some(k) = w.entity(first).map(|e| e.kind) else { return Vec::new() };
    let all: Vec<(EntityId, Vec2)> = w.entities.iter().filter(|e| e.kind == k && e.resource_left > 0.0).map(|e| (e.id, e.pos)).collect();
    let mut out = vec![first];
    let mut i = 0;
    while i < out.len() {
        let p = w.entity(out[i]).map_or(Vec2::ZERO, |e| e.pos);
        for &(id, q) in &all {
            if !out.contains(&id) && p.distance(q) <= gap {
                out.push(id);
            }
        }
        i += 1;
    }
    out
}

/// The trees nearest `first` (it included) until they hold `amount`.
pub fn trees(w: &World, first: EntityId, amount: f32) -> Vec<EntityId> {
    let Some(p) = w.entity(first).map(|e| e.pos) else { return Vec::new() };
    let mut all: Vec<(EntityId, f32, f32)> = w.entities.iter().filter(|e| e.kind == UnitKind::Tree && e.resource_left > 0.0).map(|e| (e.id, e.pos.distance(p), e.resource_left)).collect();
    all.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut out = Vec::new();
    let mut sum = 0.0;
    for (id, _, r) in all {
        if sum >= amount {
            break;
        }
        out.push(id);
        sum += r;
    }
    out
}

fn rect_dist(p: Vec2, tl: (i32, i32), fp: (i32, i32)) -> f32 {
    let lo = Vec2::new(tl.0 as f32, tl.1 as f32);
    let hi = lo + Vec2::new(fp.0 as f32, fp.1 as f32);
    p.distance(p.clamp(lo, hi))
}

/// How far from a source a `site` next to it reaches: its footprint plus a tile.
fn fp_reach(site: UnitKind) -> i32 {
    let fp = site.footprint();
    fp.0.max(fp.1) + 1
}

/// The `site` spot with the shortest walks from `sources`, or None (nothing accepted).
pub fn site_spot(w: &World, site: UnitKind, sources: &[Vec2]) -> Option<(i32, i32)> {
    let fp = site.footprint();
    let c = sources.iter().copied().sum::<Vec2>() / sources.len().max(1) as f32;
    let spread = sources.iter().map(|b| b.distance(c)).fold(0.0f32, f32::max);
    let r = (spread + (fp.0.max(fp.1) as f32) + 2.0).ceil() as i32;
    let mut best: Option<((i32, i32), f32)> = None;
    for dy in -r..=r {
        for dx in -r..=r {
            let tl = (c.x as i32 + dx - fp.0 / 2, c.y as i32 + dy - fp.1 / 2);
            if w.check_build_placement(P1, site, tl) != 0 {
                continue;
            }
            let s: f32 = sources.iter().map(|&b| rect_dist(b, tl, fp)).sum();
            if best.is_none_or(|(_, b)| s < b) {
                best = Some((tl, s));
            }
        }
    }
    best.map(|b| b.0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Walking to the sources until a spot for the drop site is accepted.
    Go,
    Build,
    Gather,
}

#[derive(Clone)]
pub struct Harvest {
    pub vils: Vec<EntityId>,
    pub kind: UnitKind,
    pub sources: Vec<EntityId>,
    pub build: bool,
    pub amount: Option<f32>,
    pub site: Option<EntityId>,
    pub tile: Option<(i32, i32)>,
    phase: Phase,
    sent: bool,
    /// The drop site could not be placed: carried to the nearest one there is.
    pub no_spot: bool,
    pub delivered: f32,
    carry: Vec<f32>,
    /// Frames since the Build command (the foundation appears the next frame when the
    /// engine takes it, `bench_house`).
    since_build: u32,
    /// Sources a villager of the group has stood by (within half its sight).
    visited: Vec<EntityId>,
    /// Where the first source stood (trees are cut from round it; kept, since a tree cut
    /// down leaves the world: looked up, it fell back to (0, 0), the map's corner).
    anchor: Vec2,
}

impl Harvest {
    /// `first`: a source of the kind to gather. `amount`: needed for trees.
    pub fn new(w: &World, vils: &[EntityId], first: EntityId, build: bool, amount: Option<f32>) -> Self {
        let kind = w.entity(first).map_or(UnitKind::BerryBush, |e| e.kind);
        let sources = match (kind, amount) {
            (UnitKind::Tree, Some(a)) => trees(w, first, a),
            (UnitKind::Tree, None) => vec![first],
            _ => cluster(w, first, 3.0),
        };
        Self {
            vils: vils.to_vec(),
            kind,
            sources,
            build,
            amount,
            site: None,
            tile: None,
            phase: if build { Phase::Go } else { Phase::Gather },
            sent: false,
            no_spot: false,
            delivered: 0.0,
            carry: vec![0.0; vils.len()],
            since_build: 0,
            visited: Vec::new(),
            anchor: w.entity(first).map_or(Vec2::ZERO, |e| e.pos),
        }
    }

    /// Another villager joins (it is given a source when idle).
    pub fn add(&mut self, v: EntityId) {
        if !self.vils.contains(&v) {
            self.vils.push(v);
            self.carry.push(0.0);
        }
    }

    /// A villager leaves (the caller gives it its next order).
    pub fn remove(&mut self, v: EntityId) {
        if let Some(i) = self.vils.iter().position(|&u| u == v) {
            self.vils.remove(i);
            self.carry.remove(i);
        }
    }

    /// A group made without a site of its own builds one now (placed by `site_spot`, by
    /// its sources), unless it has one or found no spot before.
    pub fn want_site(&mut self) {
        if !self.build && self.site.is_none() && !self.no_spot {
            self.build = true;
            self.phase = Phase::Go;
            self.sent = false;
        }
    }

    /// True once the drop site is up (or none is to be built).
    pub fn gathering(&self) -> bool {
        self.phase == Phase::Gather
    }

    /// Idle villagers (or ones the engine left gathering nothing) get a source; a loaded
    /// one drops its load first.
    fn assign(&self, w: &World, vils: &[EntityId], pos: &[Vec2], out: &mut Cmds) {
        let res = self.kind.resource_yield();
        let c = pos.iter().copied().sum::<Vec2>() / pos.len().max(1) as f32;
        let drop = res.and_then(|r| drop_site(w, r, c)).and_then(|d| w.entity(d)).map_or(c, |d| d.pos);
        // Sources picked this frame count as taken.
        let mut picked: Vec<EntityId> = Vec::new();
        for &v in vils {
            let e = w.entity(v).unwrap();
            // Idle, or left by the engine gathering nothing (its own search for the
            // next source found none it could reach: target 0 for good).
            let lost = match &e.state {
                EntityState::Idle => true,
                EntityState::Gather { target, .. } => w.entity(*target).is_none_or(|t| t.resource_left <= 0.0 || t.is_dying()),
                _ => false,
            };
            if !lost {
                continue;
            }
            if e.carry_amount > 0.0 {
                if let Some(d) = e.carry_type.and_then(|r| drop_site(w, r, e.pos)) {
                    out.push((P1, Command::DropOff { units: vec![v], dropoff: d }));
                }
                continue;
            }
            let on = |b: EntityId| {
                picked.iter().filter(|&&p| p == b).count()
                    + vils.iter().filter(|&&u| matches!(w.entity(u).map(|u| &u.state), Some(EntityState::Gather { target, .. }) if *target == b)).count()
            };
            let pick = self.open_sources(w, vils.len()).into_iter().min_by(|a, b| (on(a.id), a.pos.distance(drop)).partial_cmp(&(on(b.id), b.pos.distance(drop))).unwrap());
            if let Some(b) = pick.map(|b| b.id) {
                picked.push(b);
                out.push((P1, Command::Gather { units: vec![v], target: b }));
            }
        }
    }

    fn live<'a>(&'a self, w: &'a World) -> impl Iterator<Item = &'a aoe_core::Entity> + 'a {
        self.sources.iter().filter_map(|&b| w.entity(b)).filter(|b| b.resource_left > 0.0 && !b.is_dying())
    }

    /// Where a villager can go next: for bushes and mines the live sources; for trees the
    /// live trees with a walkable tile next to them (a tree inside the forest cannot be
    /// reached until the ones round it are cut), nearest the first tree first, as many as
    /// hold what is still wanted (at least one per villager).
    fn open_sources<'a>(&'a self, w: &'a World, n: usize) -> Vec<&'a aoe_core::Entity> {
        if self.kind != UnitKind::Tree {
            return self.live(w).collect();
        }
        let anchor = self.anchor;
        let mut all: Vec<&aoe_core::Entity> = w
            .entities
            .iter()
            .filter(|e| e.kind == UnitKind::Tree && e.resource_left > 0.0 && !e.is_dying())
            .filter(|e| {
                let (x, y) = (e.pos.x.floor() as i32, e.pos.y.floor() as i32);
                (-1..=1).any(|dy| (-1..=1).any(|dx| (dx, dy) != (0, 0) && w.map.is_walkable(x + dx, y + dy)))
            })
            .collect();
        all.sort_by(|a, b| a.pos.distance(anchor).total_cmp(&b.pos.distance(anchor)));
        // No amount: one tree per villager at a time.
        let want = self.amount.map_or(0.0, |a| a - self.delivered);
        let mut sum = 0.0;
        let mut out = Vec::new();
        for e in all {
            if sum >= want && out.len() >= n {
                break;
            }
            sum += e.resource_left;
            out.push(e);
        }
        out
    }

    /// Once a frame.
    pub fn tick(&mut self, w: &World, out: &mut Cmds) -> Status {
        // Deliveries: a villager's load goes down only when it drops it.
        for (i, &v) in self.vils.iter().enumerate() {
            let c = w.entity(v).filter(|e| !e.is_dying()).map_or(0.0, |e| e.carry_amount);
            if c < self.carry[i] && w.entity(v).is_some_and(|e| !e.is_dying()) {
                self.delivered += self.carry[i] - c;
            }
            self.carry[i] = c;
        }
        let vils: Vec<EntityId> = self.vils.iter().copied().filter(|&v| w.entity(v).is_some_and(|e| !e.is_dying() && e.hp > 0.0)).collect();
        if vils.is_empty() {
            return Status::Failed;
        }
        let pos: Vec<Vec2> = self.open_sources(w, vils.len()).iter().map(|b| b.pos).collect();
        let carrying = vils.iter().any(|&v| w.entity(v).is_some_and(|e| e.carry_amount > 0.0));
        let enough = self.amount.is_some_and(|a| self.delivered >= a);
        if (self.phase == Phase::Gather && enough) || (pos.is_empty() && !carrying && self.phase != Phase::Build) {
            out.push((P1, Command::Stop { units: vils }));
            return Status::Done;
        }
        let site = site_for(self.kind);
        match self.phase {
            Phase::Go => {
                // No wood for the site yet: gather to the nearest site there is meanwhile.
                if !w.player(P1).resources.can_afford(w.unit_cost(P1, site)) {
                    self.assign(w, &vils, &pos, out);
                    return Status::Running;
                }
                // Placed once the ground round every source (as far as a site next to it
                // could reach) is explored, so the spot can be next to them (map 8: bushes
                // on a slope, the only flat ground on their far side).
                // Or once every source has had a villager by it (ground behind obstacles
                // or at the map's edge may never be seen).
                let sight = w.stats_for(P1).get(UnitKind::Villager).los;
                let srcs: Vec<(EntityId, Vec2)> = self.open_sources(w, vils.len()).iter().map(|b| (b.id, b.pos)).collect();
                for (id, p) in srcs {
                    if !self.visited.contains(&id) && vils.iter().filter_map(|&v| w.entity(v)).any(|v| v.pos.distance(p) <= sight * 0.5) {
                        self.visited.push(id);
                    }
                }
                let all_visited = self.open_sources(w, vils.len()).iter().all(|b| self.visited.contains(&b.id));
                let reach = fp_reach(site);
                let there = all_visited || pos.iter().all(|b| {
                    let (bx, by) = (b.x.floor() as i32, b.y.floor() as i32);
                    (-reach..=reach).all(|dy| (-reach..=reach).all(|dx| !w.map.is_in_bounds(bx + dx, by + dy) || w.view_state(P1, bx + dx, by + dy) != aoe_core::FogState::Unexplored))
                });
                // Or a spot already seen right by a source (a tile from it).
                let spot = site_spot(w, site, &pos);
                let by = spot.is_some_and(|tl| pos.iter().any(|&b| rect_dist(b, tl, site.footprint()) <= 1.0));
                // (Bushes only: by trees the spot is placed at once, as before; the trees
                // cut change all the time, so "all visited" never holds there.)
                if self.kind == UnitKind::BerryBush && !there && !by {
                    // Meanwhile they gather (so they walk to the sources).
                    self.assign(w, &vils, &pos, out);
                    return Status::Running;
                }
                if let Some(tl) = spot {
                    self.tile = Some(tl);
                    self.phase = Phase::Build;
                    self.since_build = 0;
                    out.push((P1, Command::Build { builders: vils, kind: site, tile: tl }));
                    return Status::Running;
                }
                let c = pos.iter().copied().sum::<Vec2>() / pos.len().max(1) as f32;
                if !self.sent {
                    self.sent = true;
                    out.push((P1, Command::Move { units: vils.clone(), target: c }));
                }
                // There and still no spot: carry to the nearest site there is.
                if vils.iter().filter_map(|&v| w.entity(v)).any(|v| v.pos.distance(c) < 4.0) {
                    self.no_spot = true;
                    self.phase = Phase::Gather;
                }
            }
            Phase::Build => {
                let tl = self.tile.unwrap();
                let b = w.entities.iter().find(|e| e.owner == P1 && e.kind == site && e.building_tile == tl && !e.is_dying());
                match b {
                    Some(b) if b.is_completed() => {
                        self.site = Some(b.id);
                        self.phase = Phase::Gather;
                    }
                    Some(b) => {
                        // Villagers that joined meanwhile help build.
                        let idle: Vec<EntityId> = vils.iter().copied().filter(|&v| w.entity(v).is_some_and(|e| matches!(e.state, EntityState::Idle))).collect();
                        if !idle.is_empty() && idle.len() < vils.len() {
                            out.push((P1, Command::RepairOrBuild { builders: idle, target: b.id }));
                        }
                    }
                    None => {
                        // The engine did not take it (no wood, or the spot was taken): a
                        // second without a foundation, place again.
                        self.since_build += 1;
                        if self.since_build > aoe_core::types::TICK_RATE as u32 {
                            self.phase = Phase::Go;
                            self.sent = false;
                        }
                    }
                }
            }
            Phase::Gather => self.assign(w, &vils, &pos, out),
        }
        Status::Running
    }
}

/// The nearest completed P1 building that takes `res` (not hunted meat).
pub fn drop_site(w: &World, res: aoe_core::ResourceType, p: Vec2) -> Option<EntityId> {
    w.entities
        .iter()
        .filter(|e| e.owner == P1 && e.kind.accepts_dropoff(res, false) && e.is_completed() && !e.is_dying())
        .min_by(|a, b| a.pos.distance(p).total_cmp(&b.pos.distance(p)))
        .map(|e| e.id)
}
