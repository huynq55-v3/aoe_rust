//! `XâyNhà` and other single buildings (docs/HIERARCHY_DRAFT.md): villagers build one
//! building of a kind near a point (a House near the TC).
//!
//! The spot: among those the engine accepts (`check_build_placement` and explored footprint),
//! the nearest the builders' mean position whose one-tile border is all walkable and unbuilt
//! (no walls of houses that shut lanes) and which keeps one free tile from every drop
//! site and known Gaia resource (the lanes the gatherers walk). Searched within `reach`
//! tiles of `near`. Done when the building is complete.

use super::{Belief, Ctx, Skill, Status, drain_cargo};
use aoe_core::{Command, EntityId, EntityState, UnitKind, World};
use glam::Vec2;

fn overlaps_lane(pos: Vec2, kind: UnitKind, lo: Vec2, hi: Vec2) -> bool {
    let (ew, eh) = if kind.is_building() { kind.footprint() } else { (1, 1) };
    let half = Vec2::new(ew as f32, eh as f32) * 0.5;
    let (elo, ehi) = (pos - half, pos + half);
    elo.x < hi.x && ehi.x > lo.x && elo.y < hi.y && ehi.y > lo.y
}

fn border_free(w: &World, belief: &Belief, kind: UnitKind, tl: (i32, i32)) -> bool {
    let (fw, fh) = kind.footprint();
    for y in tl.1 - 1..=tl.1 + fh {
        for x in tl.0 - 1..=tl.0 + fw {
            let inside = x >= tl.0 && x < tl.0 + fw && y >= tl.1 && y < tl.1 + fh;
            if inside {
                continue;
            }
            let ok = w.map.idx(x, y).is_some_and(|k| w.map.is_walkable(x, y) && !w.map.building_occupied[k]);
            if !ok {
                return false;
            }
        }
    }
    // One free tile from own drop sites and known Gaia resources.
    let lo = Vec2::new(tl.0 as f32 - 1.0, tl.1 as f32 - 1.0);
    let hi = Vec2::new((tl.0 + fw) as f32 + 1.0, (tl.1 + fh) as f32 + 1.0);
    let own_block = belief.own_buildings().any(|e| {
        matches!(e.kind, UnitKind::TownCenter | UnitKind::Granary | UnitKind::StoragePit)
            && overlaps_lane(e.pos, e.kind, lo, hi)
    });
    if own_block {
        return false;
    }
    !belief
        .trees()
        .iter()
        .chain(belief.resources())
        .any(|e| !e.is_dying && overlaps_lane(e.pos, e.kind, lo, hi))
}

fn dropsite_border_ok(w: &World, kind: UnitKind, tl: (i32, i32)) -> bool {
    let (fw, fh) = kind.footprint();
    for y in tl.1 - 1..=tl.1 + fh {
        for x in tl.0 - 1..=tl.0 + fw {
            let inside = x >= tl.0 && x < tl.0 + fw && y >= tl.1 && y < tl.1 + fh;
            if !inside
                && w.map
                    .idx(x, y)
                    .is_some_and(|k| w.map.is_walkable(x, y) && !w.map.building_occupied[k])
            {
                return true;
            }
        }
    }
    false
}

#[inline]
fn valid_spot(w: &World, belief: &Belief, kind: UnitKind, is_dropsite: bool, tl: (i32, i32)) -> bool {
    let (fw, fh) = kind.footprint();
    let explored = (0..fh).all(|oy| (0..fw).all(|ox| belief.is_explored(tl.0 + ox, tl.1 + oy)));
    if !explored || w.check_build_placement(belief.player, kind, tl) != 0 {
        return false;
    }
    if is_dropsite {
        dropsite_border_ok(w, kind, tl)
    } else {
        border_free(w, belief, kind, tl)
    }
}

/// Fast existence check matching [`spot_for_building`] (returns `true` on the first valid tile).
pub fn has_spot_for_building(w: &World, belief: &Belief, kind: UnitKind, near: Vec2, reach: i32) -> bool {
    let (fw, fh) = kind.footprint();
    let is_dropsite = matches!(kind, UnitKind::StoragePit | UnitKind::Granary);
    let (bx, by) = (near.x as i32 - fw / 2, near.y as i32 - fh / 2);
    if valid_spot(w, belief, kind, is_dropsite, (bx, by)) {
        return true;
    }
    for dy in (-reach..=reach).step_by(2) {
        for dx in (-reach..=reach).step_by(2) {
            if (dx != 0 || dy != 0) && valid_spot(w, belief, kind, is_dropsite, (bx + dx, by + dy)) {
                return true;
            }
        }
    }
    for dy in -reach..=reach {
        for dx in -reach..=reach {
            let even_step = (dx + reach) % 2 == 0 && (dy + reach) % 2 == 0;
            if !even_step && valid_spot(w, belief, kind, is_dropsite, (bx + dx, by + dy)) {
                return true;
            }
        }
    }
    false
}

/// The spot for `kind` near `near`, ordered by distance to `near` when `pin_to_near` or to `from` otherwise.
pub fn spot_for_building(
    w: &World,
    belief: &Belief,
    kind: UnitKind,
    near: Vec2,
    reach: i32,
    from: Vec2,
    pin_to_near: bool,
) -> Option<(i32, i32)> {
    let (fw, fh) = kind.footprint();
    let is_dropsite = matches!(kind, UnitKind::StoragePit | UnitKind::Granary);
    let mut best: Option<((i32, i32), f32)> = None;
    for dy in -reach..=reach {
        for dx in -reach..=reach {
            let tl = (near.x as i32 + dx - fw / 2, near.y as i32 + dy - fh / 2);
            if !valid_spot(w, belief, kind, is_dropsite, tl) {
                continue;
            }
            let c = Vec2::new(tl.0 as f32 + fw as f32 * 0.5, tl.1 as f32 + fh as f32 * 0.5);
            let d = if pin_to_near { c.distance(near) } else { c.distance(from) };
            if best.is_none_or(|(_, b)| d < b) {
                best = Some((tl, d));
            }
        }
    }
    best.map(|b| b.0)
}

/// Every spot (top-left tile) for `kind` whose centre is within `reach` tiles of `near`.
pub fn valid_spots(w: &World, belief: &Belief, kind: UnitKind, near: Vec2, reach: i32) -> Vec<(i32, i32)> {
    let (fw, fh) = kind.footprint();
    let is_dropsite = matches!(kind, UnitKind::StoragePit | UnitKind::Granary);
    let mut out = Vec::new();
    for dy in -reach..=reach {
        for dx in -reach..=reach {
            let tl = (near.x as i32 + dx - fw / 2, near.y as i32 + dy - fh / 2);
            let c = Vec2::new(tl.0 as f32 + fw as f32 * 0.5, tl.1 as f32 + fh as f32 * 0.5);
            if c.distance(near) <= reach as f32 && valid_spot(w, belief, kind, is_dropsite, tl) {
                out.push(tl);
            }
        }
    }
    out
}

/// The spot for `kind` near `near` for builders standing at `from`.
pub fn spot(w: &World, belief: &Belief, kind: UnitKind, near: Vec2, reach: i32, from: Vec2) -> Option<(i32, i32)> {
    spot_for_building(w, belief, kind, near, reach, from, false)
}

#[derive(Clone)]
pub struct Build {
    pub vils: Vec<EntityId>,
    pub kind: UnitKind,
    pub near: Vec2,
    pub reach: i32,
    pub pin_to_near: bool,
    pub tile: Option<(i32, i32)>,
    pub building: Option<EntityId>,
    tries: u32,
    since_build: u32,
    cancelling: bool,
    drain_ticks: u32,
}

impl Build {
    pub fn new(vils: &[EntityId], kind: UnitKind, near: Vec2, reach: i32) -> Self {
        Self {
            vils: vils.to_vec(),
            kind,
            near,
            reach,
            pin_to_near: false,
            tile: None,
            building: None,
            tries: 0,
            since_build: 0,
            cancelling: false,
            drain_ticks: 0,
        }
    }

    pub fn new_at(vils: &[EntityId], kind: UnitKind, near: Vec2, reach: i32) -> Self {
        let mut b = Self::new(vils, kind, near, reach);
        b.pin_to_near = true;
        b
    }
}

impl Skill for Build {
    fn step(&mut self, ctx: &mut Ctx, belief: &Belief) -> Status {
        let vils: Vec<EntityId> = self
            .vils
            .iter()
            .copied()
            .filter(|&v| belief.own_entity(v).is_some_and(|e| e.is_alive()))
            .collect();
        if vils.is_empty() {
            return Status::Failed;
        }
        if self.cancelling {
            return if drain_cargo(ctx, belief, &vils, &mut self.drain_ticks) {
                self.vils.clear();
                Status::Cancelled
            } else {
                Status::Running
            };
        }

        if let Some(tl) = self.tile {
            let b = belief
                .own_buildings()
                .find(|e| e.kind == self.kind && e.building_tile == tl);
            match b {
                Some(b) if b.is_completed => {
                    self.building = Some(b.id);
                    ctx.emit(Command::Stop { units: vils });
                    return Status::Done;
                }
                Some(b) => {
                    self.building = Some(b.id);
                    // A builder the engine dropped from the job goes back to it.
                    let idle: Vec<EntityId> = vils
                        .iter()
                        .copied()
                        .filter(|&v| belief.own_entity(v).is_some_and(|e| matches!(e.state, EntityState::Idle)))
                        .collect();
                    if !idle.is_empty() {
                        ctx.emit(Command::RepairOrBuild { builders: idle, target: b.id });
                    }
                    return Status::Running;
                }
                None => {
                    // The engine did not take it: a second without a foundation (it appears
                    // the next frame when taken), place again.
                    self.since_build += 1;
                    if self.since_build <= aoe_core::types::TICK_RATE as u32 {
                        return Status::Running;
                    }
                    self.tile = None;
                }
            }
        }

        if !belief.resources_stock.can_afford(ctx.world.unit_cost(belief.player, self.kind)) {
            return Status::Failed;
        }
        self.tries += 1;
        if self.tries > 3 {
            return Status::Failed;
        }
        let from = vils.iter().filter_map(|&v| belief.own_entity(v)).map(|v| v.pos).sum::<Vec2>() / vils.len() as f32;
        let Some(tl) = spot_for_building(ctx.world, belief, self.kind, self.near, self.reach, from, self.pin_to_near) else {
            return Status::Failed;
        };
        if ctx.emit(Command::Build { builders: vils, kind: self.kind, tile: tl }) {
            self.tile = Some(tl);
            self.since_build = 0;
        }
        Status::Running
    }

    fn cancel(&mut self, ctx: &mut Ctx, belief: &Belief) -> Status {
        self.cancelling = true;
        self.step(ctx, belief)
    }

    fn value(&self, _belief: &Belief) -> f32 {
        if self.cancelling { 0.0 } else { 1.0 }
    }

    fn units(&self) -> Vec<EntityId> {
        self.vils.clone()
    }
}
