//! `XâyNhà` and other single buildings (docs/HIERARCHY_DRAFT.md): villagers build one
//! building of a kind near a point (a House near the TC).
//!
//! The spot: among those the engine accepts (`check_build_placement`), the nearest the
//! builders' mean position whose one-tile border is all walkable and unbuilt (no walls of
//! houses that shut lanes) and which keeps one free tile from every drop site and Gaia
//! resource (the lanes the gatherers walk). Searched within `reach` tiles of `near`.
//! Done when the building is complete.

use super::{Cmds, P1, Status};
use aoe_core::{Command, EntityId, EntityState, UnitKind, World};
use glam::Vec2;

fn border_free(w: &World, kind: UnitKind, tl: (i32, i32)) -> bool {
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
    // One free tile from drop sites and Gaia resources.
    let lo = Vec2::new(tl.0 as f32 - 1.0, tl.1 as f32 - 1.0);
    let hi = Vec2::new((tl.0 + fw) as f32 + 1.0, (tl.1 + fh) as f32 + 1.0);
    !w.entities.iter().any(|e| {
        let lane = (e.owner == P1 && matches!(e.kind, UnitKind::TownCenter | UnitKind::Granary | UnitKind::StoragePit)) || e.kind.is_gaia_resource();
        if !lane || e.is_dying() {
            return false;
        }
        let (ew, eh) = if e.kind.is_building() { e.kind.footprint() } else { (1, 1) };
        let (elo, ehi) = (e.pos - Vec2::new(ew as f32, eh as f32) * 0.5, e.pos + Vec2::new(ew as f32, eh as f32) * 0.5);
        // Rectangles [lo, hi] (the building with its free tile) and the object overlap.
        elo.x < hi.x && ehi.x > lo.x && elo.y < hi.y && ehi.y > lo.y
    })
}

/// The spot for `kind` near `near` for builders standing at `from`.
pub fn spot(w: &World, kind: UnitKind, near: Vec2, reach: i32, from: Vec2) -> Option<(i32, i32)> {
    let (fw, fh) = kind.footprint();
    let mut best: Option<((i32, i32), f32)> = None;
    for dy in -reach..=reach {
        for dx in -reach..=reach {
            let tl = (near.x as i32 + dx - fw / 2, near.y as i32 + dy - fh / 2);
            if w.check_build_placement(P1, kind, tl) != 0 || !border_free(w, kind, tl) {
                continue;
            }
            let c = Vec2::new(tl.0 as f32 + fw as f32 * 0.5, tl.1 as f32 + fh as f32 * 0.5);
            let d = c.distance(from);
            if best.is_none_or(|(_, b)| d < b) {
                best = Some((tl, d));
            }
        }
    }
    best.map(|b| b.0)
}

#[derive(Clone)]
pub struct Build {
    pub vils: Vec<EntityId>,
    pub kind: UnitKind,
    pub near: Vec2,
    pub reach: i32,
    pub tile: Option<(i32, i32)>,
    pub building: Option<EntityId>,
    tries: u32,
    since_build: u32,
}

impl Build {
    pub fn new(vils: &[EntityId], kind: UnitKind, near: Vec2, reach: i32) -> Self {
        Self { vils: vils.to_vec(), kind, near, reach, tile: None, building: None, tries: 0, since_build: 0 }
    }

    /// Once a frame.
    pub fn tick(&mut self, w: &World, out: &mut Cmds) -> Status {
        let vils: Vec<EntityId> = self.vils.iter().copied().filter(|&v| w.entity(v).is_some_and(|e| !e.is_dying() && e.hp > 0.0)).collect();
        if vils.is_empty() {
            return Status::Failed;
        }
        if let Some(tl) = self.tile {
            let b = w.entities.iter().find(|e| e.owner == P1 && e.kind == self.kind && e.building_tile == tl && !e.is_dying());
            match b {
                Some(b) if b.is_completed() => {
                    self.building = Some(b.id);
                    out.push((P1, Command::Stop { units: vils }));
                    return Status::Done;
                }
                Some(b) => {
                    self.building = Some(b.id);
                    // A builder the engine dropped from the job goes back to it.
                    let idle: Vec<EntityId> = vils.iter().copied().filter(|&v| w.entity(v).is_some_and(|e| matches!(e.state, EntityState::Idle))).collect();
                    if !idle.is_empty() {
                        out.push((P1, Command::RepairOrBuild { builders: idle, target: b.id }));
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
        if !w.player(P1).resources.can_afford(w.unit_cost(P1, self.kind)) {
            return Status::Failed;
        }
        self.tries += 1;
        if self.tries > 3 {
            return Status::Failed;
        }
        let from = vils.iter().filter_map(|&v| w.entity(v)).map(|v| v.pos).sum::<Vec2>() / vils.len() as f32;
        let Some(tl) = spot(w, self.kind, self.near, self.reach, from) else { return Status::Failed };
        self.tile = Some(tl);
        self.since_build = 0;
        out.push((P1, Command::Build { builders: vils, kind: self.kind, tile: tl }));
        Status::Running
    }
}
