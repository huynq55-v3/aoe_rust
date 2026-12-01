//! `SănVoi`: hunt an elephant with a few villagers (docs/HIERARCHY_DRAFT.md).
//!
//! The user's way: the waiters stand at the edge of the drop site (TC or Storage Pit) the
//! elephant can walk to soonest, on its side; the lurer throws one spear, stops, and walks
//! back past them; the elephant follows (it is slower than a villager and chases whoever
//! hit it); when it comes within its own sight of the waiters, all hunt it. The carcass
//! lies next to the drop site. `Direct` is the plain way for comparing: all walk to it and
//! hunt it where it stands.
//!
//! Measured by `bin/bench_elephant.rs`; the engine side by `bin/probe_elephant.rs`.

use super::{Cmds, P1, Status};
use crate::envs::hunt_one::drop_route;
use aoe_core::{Command, EntityId, PlayerId, UnitKind, World};
use aoe_env::scenario::open_tile_near;
use glam::Vec2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Lure,
    Direct,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The lurer walks up and throws; the waiters go to their spot.
    Throw,
    /// The lurer walks home with the elephant after it.
    Lead,
    /// All hunt it, then cut and carry the meat.
    Hunt,
}

#[derive(Clone)]
pub struct ElephantHunt {
    pub way: Way,
    pub el: EntityId,
    pub lurer: EntityId,
    pub waiters: Vec<EntityId>,
    pub wait_at: Vec2,
    phase: Phase,
    hp0: f32,
    /// Frames in a row the elephant was after no one while being led.
    calm: u32,
    started: bool,
    /// The elephant gave up the chase: hunted where it stands.
    pub gave_up: bool,
    /// The lurer stands, waiting for the elephant to catch up.
    holding: bool,
    /// The waiters go on with what they do (cutting wood) and walk to `wait_at` only when
    /// the elephant is about to get there (the user: they stood idle the whole lure).
    pub call_late: bool,
    called: Vec<EntityId>,
}

impl ElephantHunt {
    /// `vils`: the first is the lurer. None when no drop site can be walked to from it.
    pub fn new(w: &World, el: EntityId, vils: &[EntityId], way: Way) -> Option<Self> {
        let e = w.entity(el)?;
        let (site, path, _) = drop_route(w, e.pos)?;
        let d = w.entity(site)?;
        // The edge of the site on the elephant's walk to it: the last point of the path
        // (next to the building), one tile further out.
        let end = path.last().copied().unwrap_or(e.pos);
        let out = (end - d.pos).normalize_or_zero();
        let wait_at = open_tile_near(w, end + out);
        Some(Self {
            way,
            el,
            lurer: vils[0],
            waiters: vils[1..].to_vec(),
            wait_at,
            phase: if way == Way::Direct { Phase::Hunt } else { Phase::Throw },
            hp0: e.hp,
            calm: 0,
            started: false,
            gave_up: false,
            holding: false,
            call_late: false,
            called: Vec::new(),
        })
    }

    pub fn units(&self) -> Vec<EntityId> {
        std::iter::once(self.lurer).chain(self.waiters.iter().copied()).collect()
    }

    fn alive(&self, w: &World) -> Vec<EntityId> {
        self.units().into_iter().filter(|&v| w.entity(v).is_some_and(|e| !e.is_dying() && e.hp > 0.0)).collect()
    }

    /// Once a frame.
    pub fn tick(&mut self, w: &World, out: &mut Cmds) -> Status {
        let units = self.alive(w);
        if units.is_empty() {
            return Status::Failed;
        }
        let Some(e) = w.entity(self.el) else { return self.finish(w, &units, out) };
        if e.is_carcass || e.is_dying() || e.hp <= 0.0 {
            // Dead: the hunters cut and carry it on their own; done when it is empty and
            // nothing of it is carried.
            if e.resource_left > 0.0 || units.iter().any(|&v| w.entity(v).is_some_and(|v| v.carry_amount > 0.0)) {
                if !self.started {
                    self.started = true;
                    out.push((P1, Command::Gather { units: units.clone(), target: self.el }));
                }
                return Status::Running;
            }
            return self.finish(w, &units, out);
        }
        if self.call_late && self.phase != Phase::Hunt {
            self.call(w, e.pos, &units, out);
        }
        match self.phase {
            Phase::Throw => {
                if !self.started {
                    self.started = true;
                    out.push((P1, Command::Gather { units: vec![self.lurer], target: self.el }));
                    let wait: Vec<EntityId> = self.waiters.iter().copied().filter(|v| units.contains(v)).collect();
                    if !wait.is_empty() && !self.call_late {
                        out.push((P1, Command::Move { units: wait, target: self.wait_at }));
                    }
                }
                if e.hp < self.hp0 {
                    self.phase = Phase::Lead;
                    // Past the waiters, towards the site.
                    let back = self.wait_at + (self.wait_at - e.pos).normalize_or_zero();
                    out.push((P1, Command::Move { units: vec![self.lurer], target: back }));
                } else if !units.contains(&self.lurer) {
                    return self.all_hunt(&units, out);
                }
            }
            Phase::Lead => {
                let sight = w.stats_for(PlayerId::GAIA).get(UnitKind::Elephant).los;
                let near = self.waiters.iter().filter_map(|&v| w.entity(v)).any(|v| v.pos.distance(e.pos) <= sight);
                if near || e.pos.distance(self.wait_at) <= sight {
                    return self.all_hunt(&units, out);
                }
                // The lurer is faster than the elephant: it waits when it is about to leave
                // the elephant's sight (else the elephant gives up and walks home), and goes
                // on once it is a tile closer again.
                if let Some(l) = w.entity(self.lurer).filter(|_| units.contains(&self.lurer)) {
                    let gap = l.pos.distance(e.pos);
                    if !self.holding && gap >= sight - 1.0 {
                        self.holding = true;
                        out.push((P1, Command::Stop { units: vec![self.lurer] }));
                    } else if self.holding && gap <= sight - 2.0 {
                        self.holding = false;
                        let back = self.wait_at + (self.wait_at - e.pos).normalize_or_zero();
                        out.push((P1, Command::Move { units: vec![self.lurer], target: back }));
                    }
                }
                self.calm = if e.wildlife_aggro.is_none() { self.calm + 1 } else { 0 };
                if self.calm >= aoe_core::types::TICK_RATE as u32 {
                    self.gave_up = true;
                    return self.all_hunt(&units, out);
                }
            }
            Phase::Hunt => {
                if !self.started {
                    self.started = true;
                    out.push((P1, Command::Gather { units, target: self.el }));
                }
            }
        }
        Status::Running
    }

    /// Sends each waiter not called yet to `wait_at` once the elephant (walking straight to
    /// it, at its speed) would get there within the waiter's own walk plus 5 s.
    fn call(&mut self, w: &World, el: glam::Vec2, units: &[EntityId], out: &mut Cmds) {
        let vs = w.stats_for(P1).get(UnitKind::Villager).speed.max(0.1);
        let es = w.stats_for(PlayerId::GAIA).get(UnitKind::Elephant).speed.max(0.1);
        let eta_e = el.distance(self.wait_at) / es;
        let go: Vec<EntityId> = self
            .waiters
            .iter()
            .copied()
            .filter(|v| units.contains(v) && !self.called.contains(v))
            .filter(|&v| w.entity(v).is_some_and(|u| eta_e <= u.pos.distance(self.wait_at) / vs + 5.0))
            .collect();
        if !go.is_empty() {
            self.called.extend(go.iter().copied());
            out.push((P1, Command::Move { units: go, target: self.wait_at }));
        }
    }

    fn all_hunt(&mut self, units: &[EntityId], out: &mut Cmds) -> Status {
        self.phase = Phase::Hunt;
        out.push((P1, Command::Gather { units: units.to_vec(), target: self.el }));
        Status::Running
    }

    fn finish(&mut self, _w: &World, units: &[EntityId], out: &mut Cmds) -> Status {
        // Stop them, else the engine sends them on to the next animal.
        out.push((P1, Command::Stop { units: units.to_vec() }));
        Status::Done
    }
}
