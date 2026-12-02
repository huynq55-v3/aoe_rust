//! `HáiQuả` / `ChặtGỗ` / mining (docs/HIERARCHY_DRAFT.md): villagers gather one kind of
//! Gaia resource (berry bushes, trees, gold, stone) at one place, with a drop site built
//! there first (`build`: a Granary for bushes, a Storage Pit for the rest) or carrying to
//! the nearest one already there.
//!
//! Reads only [`Belief`], emits commands exclusively via [`Ctx::emit`], and supports
//! graceful cancellation/release (dropping off cargo before releasing units).

use super::belief::SeenObject;
use super::{Belief, Ctx, Skill, Status, drain_cargo};
use aoe_core::{Command, EntityId, EntityState, ResourceType, UnitKind, World};
use glam::Vec2;

/// The drop site a villager builds for `kind`.
pub fn site_for(kind: UnitKind) -> UnitKind {
    if kind == UnitKind::BerryBush { UnitKind::Granary } else { UnitKind::StoragePit }
}

/// Sources known in `belief` chained to `first` with gaps of at most `gap` tiles.
pub fn cluster(belief: &Belief, first: EntityId, gap: f32) -> Vec<EntityId> {
    let Some(obj) = belief.object(first) else { return Vec::new() };
    let k = obj.kind;
    let all: Vec<(EntityId, Vec2)> = if k == UnitKind::Tree {
        belief.live_trees().map(|e| (e.id, e.pos)).collect()
    } else {
        belief.live_resources(k).map(|e| (e.id, e.pos)).collect()
    };
    let mut out = vec![first];
    let mut i = 0;
    while i < out.len() {
        let p = belief.object(out[i]).map_or(Vec2::ZERO, |e| e.pos);
        for &(id, q) in &all {
            if !out.contains(&id) && p.distance(q) <= gap {
                out.push(id);
            }
        }
        i += 1;
    }
    out
}

/// Known trees in `belief` nearest `first` (it included) until they hold `amount`.
pub fn trees(belief: &Belief, first: EntityId, amount: f32) -> Vec<EntityId> {
    let Some(p) = belief.tree(first).map(|e| e.pos) else { return Vec::new() };
    let mut all: Vec<(EntityId, f32, f32)> = belief
        .live_trees()
        .map(|e| (e.id, e.pos.distance(p), e.resource_left))
        .collect();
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

/// The `site` spot (explored & valid placement) with the shortest walks from `sources`.
pub fn site_spot(w: &World, belief: &Belief, site: UnitKind, sources: &[Vec2]) -> Option<(i32, i32)> {
    let fp = site.footprint();
    let c = sources.iter().copied().sum::<Vec2>() / sources.len().max(1) as f32;
    let spread = sources.iter().map(|b| b.distance(c)).fold(0.0f32, f32::max);
    let r = (spread + (fp.0.max(fp.1) as f32) + 2.0).ceil() as i32;
    let mut best: Option<((i32, i32), f32)> = None;
    for dy in -r..=r {
        for dx in -r..=r {
            let tl = (c.x as i32 + dx - fp.0 / 2, c.y as i32 + dy - fp.1 / 2);
            let explored = (0..fp.1).all(|oy| (0..fp.0).all(|ox| belief.is_explored(tl.0 + ox, tl.1 + oy)));
            if !explored || w.check_build_placement(belief.player, site, tl) != 0 {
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
    /// down leaves the world).
    anchor: Vec2,
    /// Villagers being withdrawn gracefully (dropping off cargo before full release).
    releasing: Vec<(EntityId, u32)>,
    seen_resources_len: usize,
    cancelling: bool,
    drain_ticks: u32,
}

impl Harvest {
    /// `first`: a source of the kind to gather. `amount`: needed for trees.
    pub fn new(belief: &Belief, vils: &[EntityId], first: EntityId, build: bool, amount: Option<f32>) -> Self {
        let obj = belief.object(first);
        let kind = obj.map_or(UnitKind::BerryBush, |e| e.kind);
        let anchor = obj.map_or(Vec2::ZERO, |e| e.pos);
        let sources = match (kind, amount) {
            (UnitKind::Tree, Some(a)) => trees(belief, first, a),
            (UnitKind::Tree, None) => vec![first],
            _ => cluster(belief, first, 3.0),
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
            anchor,
            releasing: Vec::new(),
            seen_resources_len: 0,
            cancelling: false,
            drain_ticks: 0,
        }
    }

    pub fn is_cancelling(&self) -> bool {
        self.cancelling
    }

    /// Incorporates any newly discovered sources chained within 3 tiles of this cluster.
    pub fn expand_cluster(&mut self, belief: &Belief) {
        if self.kind == UnitKind::Tree {
            return;
        }
        let all: Vec<(EntityId, Vec2)> = belief
            .live_resources(self.kind)
            .map(|e| (e.id, e.pos))
            .collect();
        let mut added = true;
        while added {
            added = false;
            for &(id, q) in &all {
                if self.sources.contains(&id) {
                    continue;
                }
                let near = self
                    .sources
                    .iter()
                    .filter_map(|&s| belief.resource(s))
                    .any(|s| s.pos.distance(q) <= 3.0);
                if near {
                    self.sources.push(id);
                    added = true;
                }
            }
        }
    }

    /// Another villager joins (it is given a source when idle).
    pub fn add(&mut self, v: EntityId) {
        self.releasing.retain(|&(u, _)| u != v);
        if !self.vils.contains(&v) {
            self.vils.push(v);
            self.carry.push(0.0);
        }
    }

    /// Immediately removes a villager from ownership (caller takes over directly).
    pub fn remove(&mut self, v: EntityId) {
        if let Some(i) = self.vils.iter().position(|&u| u == v) {
            self.vils.remove(i);
            self.carry.remove(i);
        }
        self.releasing.retain(|&(u, _)| u != v);
    }

    /// Gracefully withdraws `v` from the group: drops off any carried load before
    /// stopping and releasing ownership back to the caller.
    pub fn release(&mut self, v: EntityId) {
        if let Some(i) = self.vils.iter().position(|&u| u == v) {
            self.vils.remove(i);
            self.carry.remove(i);
            if !self.releasing.iter().any(|&(u, _)| u == v) {
                self.releasing.push((v, 0));
            }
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
    fn assign(&self, ctx: &mut Ctx, belief: &Belief, vils: &[EntityId]) {
        let mut lost_empty = Vec::new();
        for &v in vils {
            let Some(e) = belief.own_entity(v) else { continue };
            let lost = match &e.state {
                EntityState::Idle => true,
                EntityState::Gather { target, .. } => belief
                    .object(*target)
                    .is_none_or(|t| t.resource_left <= 0.0 || t.is_dying),
                _ => false,
            };
            if !lost {
                continue;
            }
            if e.carry_amount > 0.0 {
                if let Some(d) = e
                    .carry_type
                    .and_then(|r| belief.own_drop_site(r, e.carry_from_hunt, e.pos))
                {
                    ctx.emit(Command::DropOff { units: vec![v], dropoff: d });
                }
            } else {
                lost_empty.push(v);
            }
        }
        if lost_empty.is_empty() {
            return;
        }
        let open = self.open_sources(ctx.world, belief, vils.len());
        if open.is_empty() {
            return;
        }
        let shown_open: Vec<&SeenObject> = open
            .iter()
            .copied()
            .filter(|b| b.shown_now && !b.is_ghost)
            .collect();
        if shown_open.is_empty() {
            // Target known only via unseen memory: walk closer so sight reveals it before Gather.
            let target = open[0].pos;
            ctx.emit(Command::Move { units: lost_empty, target });
            return;
        }
        let res = self.kind.resource_yield();
        let c = shown_open.iter().map(|b| b.pos).sum::<Vec2>() / shown_open.len() as f32;
        let free_wood = self.kind == UnitKind::Tree && !self.build && self.amount.is_none();
        let drops: Vec<Vec2> = if free_wood {
            belief
                .own_buildings()
                .filter(|e| e.is_completed && e.kind.accepts_dropoff(ResourceType::Wood, false))
                .map(|e| e.pos)
                .collect()
        } else {
            Vec::new()
        };
        let min_drop = |pos: Vec2| -> f32 {
            if drops.is_empty() {
                pos.distance(self.anchor)
            } else {
                drops.iter().map(|&d| d.distance(pos)).fold(f32::INFINITY, f32::min)
            }
        };
        let drop = res
            .and_then(|r| belief.own_drop_site(r, false, c))
            .and_then(|d| belief.own_entity(d))
            .map_or(c, |d| d.pos);
        // Sources picked this frame count as taken.
        let mut picked: Vec<EntityId> = Vec::new();
        for v in lost_empty {
            let v_pos = belief.own_entity(v).map_or(self.anchor, |u| u.pos);
            let on = |b: EntityId| {
                picked.iter().filter(|&&p| p == b).count()
                    + vils
                        .iter()
                        .filter(|&&u| {
                            matches!(
                                belief.own_entity(u).map(|u| &u.state),
                                Some(EntityState::Gather { target, .. }) if *target == b
                            )
                        })
                        .count()
            };
            let score = |b: &SeenObject| -> f32 {
                if free_wood {
                    min_drop(b.pos) + 0.25 * b.pos.distance(v_pos)
                } else {
                    b.pos.distance(drop)
                }
            };
            let pick = shown_open.iter().copied().min_by(|a, b| {
                on(a.id)
                    .cmp(&on(b.id))
                    .then_with(|| score(a).total_cmp(&score(b)))
            });
            if let Some(b) = pick.map(|b| b.id) {
                picked.push(b);
                ctx.emit(Command::Gather { units: vec![v], target: b });
            }
        }
    }

    fn live<'a>(&'a self, belief: &'a Belief) -> impl Iterator<Item = &'a SeenObject> + 'a {
        self.sources
            .iter()
            .filter_map(|&b| belief.object(b))
            .filter(|b| b.is_live_resource())
    }

    /// Cheap check whether any reachable source remains in `belief`.
    fn has_open_source(&self, w: &World, belief: &Belief) -> bool {
        if self.kind != UnitKind::Tree {
            return self.live(belief).next().is_some();
        }
        belief.live_trees().any(|e| {
            let (x, y) = (e.pos.x.floor() as i32, e.pos.y.floor() as i32);
            (-1..=1).any(|dy| (-1..=1).any(|dx| (dx, dy) != (0, 0) && w.map.is_walkable(x + dx, y + dy)))
        })
    }

    /// Where a villager can go next: for bushes and mines the live sources; for trees the
    /// known live trees with a walkable tile next to them, nearest any wood drop site (when
    /// decoupled from a dedicated site) or the anchor tree.
    fn open_sources<'a>(&'a self, w: &World, belief: &'a Belief, n: usize) -> Vec<&'a SeenObject> {
        if self.kind != UnitKind::Tree {
            return self.live(belief).collect();
        }
        let anchor = self.anchor;
        let free_wood = !self.build && self.amount.is_none();
        let drops: Vec<Vec2> = if free_wood {
            belief
                .own_buildings()
                .filter(|e| e.is_completed && e.kind.accepts_dropoff(ResourceType::Wood, false))
                .map(|e| e.pos)
                .collect()
        } else {
            Vec::new()
        };
        let tree_dist = |p: Vec2| -> f32 {
            if !drops.is_empty() {
                drops.iter().map(|&d| d.distance(p)).fold(f32::INFINITY, f32::min)
            } else {
                p.distance(anchor)
            }
        };
        let mut all: Vec<&SeenObject> = belief
            .live_trees()
            .filter(|e| {
                let (x, y) = (e.pos.x.floor() as i32, e.pos.y.floor() as i32);
                (-1..=1).any(|dy| (-1..=1).any(|dx| (dx, dy) != (0, 0) && w.map.is_walkable(x + dx, y + dy)))
            })
            .collect();
        all.sort_by(|a, b| tree_dist(a.pos).total_cmp(&tree_dist(b.pos)));
        let want = self.amount.map_or(0.0, |a| a - self.delivered);
        let need_n = if free_wood { n.max(8) } else { n };
        let mut sum = 0.0;
        let mut out = Vec::new();
        for e in all {
            if sum >= want && out.len() >= need_n {
                break;
            }
            sum += e.resource_left;
            out.push(e);
        }
        out
    }

    fn tick_releasing(&mut self, ctx: &mut Ctx, belief: &Belief) {
        let mut rel = std::mem::take(&mut self.releasing);
        rel.retain_mut(|(v, ticks)| !drain_cargo(ctx, belief, &[*v], ticks));
        self.releasing = rel;
    }
}

impl Skill for Harvest {
    fn step(&mut self, ctx: &mut Ctx, belief: &Belief) -> Status {
        if self.kind != UnitKind::Tree && belief.resources().len() != self.seen_resources_len {
            self.expand_cluster(belief);
            self.seen_resources_len = belief.resources().len();
        }

        // Deliveries: a villager's load goes down only when it drops it.
        for (i, &v) in self.vils.iter().enumerate() {
            if let Some(e) = belief.own_entity(v).filter(|e| !e.is_dying) {
                let c = e.carry_amount;
                if c < self.carry[i] {
                    self.delivered += self.carry[i] - c;
                }
                self.carry[i] = c;
            } else {
                self.carry[i] = 0.0;
            }
        }

        self.tick_releasing(ctx, belief);

        if self.cancelling {
            let mut all = self.vils.clone();
            all.extend(self.releasing.iter().map(|&(v, _)| v));
            return if drain_cargo(ctx, belief, &all, &mut self.drain_ticks) {
                self.vils.clear();
                self.carry.clear();
                self.releasing.clear();
                Status::Cancelled
            } else {
                Status::Running
            };
        }

        if self.vils.is_empty() {
            return if self.releasing.is_empty() {
                Status::Cancelled
            } else {
                Status::Running
            };
        }

        let vils: Vec<EntityId> = self
            .vils
            .iter()
            .copied()
            .filter(|&v| belief.own_entity(v).is_some_and(|e| e.is_alive()))
            .collect();
        if vils.is_empty() {
            return if self.releasing.is_empty() {
                Status::Failed
            } else {
                Status::Running
            };
        }

        let carrying = vils
            .iter()
            .any(|&v| belief.own_entity(v).is_some_and(|e| e.carry_amount > 0.0));
        let enough = self.amount.is_some_and(|a| self.delivered >= a);
        if self.phase == Phase::Gather && enough {
            ctx.emit(Command::Stop { units: vils });
            return if self.releasing.is_empty() {
                Status::Done
            } else {
                Status::Running
            };
        }

        let site = site_for(self.kind);
        match self.phase {
            Phase::Go => {
                if !carrying && !self.has_open_source(ctx.world, belief) {
                    ctx.emit(Command::Stop { units: vils });
                    return if self.releasing.is_empty() {
                        Status::Done
                    } else {
                        Status::Running
                    };
                }
                if !belief.resources_stock.can_afford(ctx.world.unit_cost(belief.player, site)) {
                    self.assign(ctx, belief, &vils);
                    return Status::Running;
                }
                let sight = ctx.world.stats_for(belief.player).get(UnitKind::Villager).los;
                let (pos, srcs): (Vec<Vec2>, Vec<(EntityId, Vec2)>) = {
                    let open = self.open_sources(ctx.world, belief, vils.len());
                    (
                        open.iter().map(|b| b.pos).collect(),
                        open.iter().map(|b| (b.id, b.pos)).collect(),
                    )
                };
                for &(id, p) in &srcs {
                    if !self.visited.contains(&id)
                        && vils
                            .iter()
                            .filter_map(|&v| belief.own_entity(v))
                            .any(|v| v.pos.distance(p) <= sight * 0.5)
                    {
                        self.visited.push(id);
                    }
                }
                let all_visited = srcs.iter().all(|(id, _)| self.visited.contains(id));
                let reach = fp_reach(site);
                let there = all_visited
                    || pos.iter().all(|b| {
                        let (bx, by) = (b.x.floor() as i32, b.y.floor() as i32);
                        (-reach..=reach).all(|dy| {
                            (-reach..=reach).all(|dx| {
                                !belief.in_bounds(bx + dx, by + dy) || belief.is_explored(bx + dx, by + dy)
                            })
                        })
                    });
                let spot = site_spot(ctx.world, belief, site, &pos);
                let by = spot.is_some_and(|tl| pos.iter().any(|&b| rect_dist(b, tl, site.footprint()) <= 1.0));
                if self.kind == UnitKind::BerryBush && !there && !by {
                    self.assign(ctx, belief, &vils);
                    return Status::Running;
                }
                if let Some(tl) = spot {
                    if ctx.emit(Command::Build {
                        builders: vils.clone(),
                        kind: site,
                        tile: tl,
                    }) {
                        self.tile = Some(tl);
                        self.phase = Phase::Build;
                        self.since_build = 0;
                        return Status::Running;
                    }
                }
                let c = pos.iter().copied().sum::<Vec2>() / pos.len().max(1) as f32;
                if !self.sent {
                    self.sent = true;
                    ctx.emit(Command::Move { units: vils.clone(), target: c });
                }
                if vils
                    .iter()
                    .filter_map(|&v| belief.own_entity(v))
                    .any(|v| v.pos.distance(c) < 4.0)
                {
                    self.no_spot = true;
                    self.phase = Phase::Gather;
                }
            }
            Phase::Build => {
                let tl = self.tile.unwrap();
                let b = belief
                    .own_buildings()
                    .find(|e| e.kind == site && e.building_tile == tl);
                match b {
                    Some(b) if b.is_completed => {
                        self.site = Some(b.id);
                        self.phase = Phase::Gather;
                    }
                    Some(b) => {
                        let idle: Vec<EntityId> = vils
                            .iter()
                            .copied()
                            .filter(|&v| {
                                belief.own_entity(v).is_some_and(|e| matches!(e.state, EntityState::Idle))
                            })
                            .collect();
                        if !idle.is_empty() && idle.len() < vils.len() {
                            ctx.emit(Command::RepairOrBuild { builders: idle, target: b.id });
                        }
                    }
                    None => {
                        self.since_build += 1;
                        if self.since_build > aoe_core::types::TICK_RATE as u32 {
                            self.phase = Phase::Go;
                            self.sent = false;
                        }
                    }
                }
            }
            Phase::Gather => {
                if !carrying && !self.has_open_source(ctx.world, belief) {
                    ctx.emit(Command::Stop { units: vils });
                    return if self.releasing.is_empty() {
                        Status::Done
                    } else {
                        Status::Running
                    };
                }
                self.assign(ctx, belief, &vils);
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
        if let Some(a) = self.amount {
            (a - self.delivered).max(0.0)
        } else {
            self.live(belief).map(|o| o.resource_left).sum()
        }
    }

    fn units(&self) -> Vec<EntityId> {
        let mut out = self.vils.clone();
        for &(v, _) in &self.releasing {
            if !out.contains(&v) {
                out.push(v);
            }
        }
        out
    }
}

/// The nearest completed own building in `belief` that takes `res` (not hunted meat).
pub fn drop_site(belief: &Belief, res: ResourceType, p: Vec2) -> Option<EntityId> {
    belief.own_drop_site(res, false, p)
}
