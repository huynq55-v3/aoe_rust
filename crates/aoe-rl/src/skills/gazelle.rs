//! `SănHươu` (docs/HIERARCHY_DRAFT.md, RL_DESIGN §7.0d): villagers hunt a herd of gazelles
//! with the push script and planner of `envs::hunt_group` (`HuntCtl`, the same code the env
//! runs). Each villager takes the live gazelle of the herd no one hunts that is nearest the
//! TC; when its job ends (carcass delivered, lost, left) it takes the next; when none is
//! left it is free. Done when every villager is free.
//!
//! `InPlace` instead: all villagers on one gazelle at a time, shot where it stands.
//!
//! Up to `hunt_group::SLOTS` (4) villagers per instance (`Push`). Measured by `bin/bench_gazelle.rs`.

use super::{Cmds, P1, Status};
use crate::envs::hunt_group::{HuntCtl, HuntEnd};
use aoe_core::{EntityId, UnitKind, World};
use glam::Vec2;

/// Gazelles chained to `first` with gaps of at most `gap` tiles.
pub fn herd(w: &World, first: EntityId, gap: f32) -> Vec<EntityId> {
    let all: Vec<(EntityId, Vec2)> = w.entities.iter().filter(|e| e.kind == UnitKind::Gazelle && !e.is_dying() && !e.is_carcass && e.hp > 0.0).map(|e| (e.id, e.pos)).collect();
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

/// How the herd is hunted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HuntWay {
    /// Each villager pushes its own gazelle home (the planner), then shoots it.
    Push,
    /// All villagers shoot the same gazelle where it stands (way A of
    /// `tests/hunt_strategies.rs`: one carcass rotting at a time), and carry it home.
    InPlace,
}

pub struct GazelleHunt {
    pub way: HuntWay,
    ctl: HuntCtl,
    /// `InPlace`: the villagers and the gazelle they are on.
    group: Vec<EntityId>,
    prey: Option<EntityId>,
    carry: Vec<f32>,
    got: f32,
    pub herd: Vec<EntityId>,
    /// Gazelles already hunted or given up (lost / left).
    done: Vec<EntityId>,
    /// Villagers with nothing left to hunt (handed back to the caller).
    pub free: Vec<EntityId>,
    home: Vec2,
    pub ends: Vec<HuntEnd>,
}

impl GazelleHunt {
    /// `vils`: at most 4. `herd`: the gazelles to hunt.
    pub fn new(w: &World, vils: &[EntityId], herd: Vec<EntityId>, way: HuntWay) -> Self {
        let home = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).map_or(Vec2::ZERO, |e| e.pos);
        let mut me = Self { way, ctl: HuntCtl::new(w), group: Vec::new(), prey: None, carry: Vec::new(), got: 0.0, herd, done: Vec::new(), free: Vec::new(), home, ends: Vec::new() };
        for &v in vils {
            me.join(w, v);
        }
        me
    }

    pub fn delivered(&self) -> f32 {
        match self.way {
            HuntWay::Push => self.ctl.delivered(),
            HuntWay::InPlace => self.got,
        }
    }

    /// Villagers hunting now.
    pub fn hunters(&self) -> Vec<EntityId> {
        match self.way {
            HuntWay::Push => self.ctl.hunting().into_iter().map(|h| h.0).collect(),
            HuntWay::InPlace => self.group.clone(),
        }
    }

    /// `InPlace`: the live gazelle of the herd nearest the group (or home).
    fn next_prey(&self, w: &World) -> Option<EntityId> {
        let at = self.group.iter().filter_map(|&v| w.entity(v)).map(|v| v.pos).next().unwrap_or(self.home);
        self.herd
            .iter()
            .filter(|g| !self.done.contains(g))
            .filter_map(|&g| w.entity(g).filter(|e| !e.is_dying() && !e.is_carcass && e.hp > 0.0))
            .min_by(|a, b| a.pos.distance(at).total_cmp(&b.pos.distance(at)))
            .map(|e| e.id)
    }

    fn tick_in_place(&mut self, w: &World, out: &mut Cmds) -> Status {
        // Deliveries: a load goes down only at a drop.
        for (i, &v) in self.group.iter().enumerate() {
            let c = w.entity(v).filter(|e| !e.is_dying()).map_or(0.0, |e| e.carry_amount);
            if c < self.carry[i] && w.entity(v).is_some_and(|e| !e.is_dying()) {
                self.got += self.carry[i] - c;
            }
            self.carry[i] = c;
        }
        let alive: Vec<bool> = self.group.iter().map(|&v| w.entity(v).is_some_and(|e| !e.is_dying() && e.hp > 0.0)).collect();
        let mut k = 0;
        self.group.retain(|_| {
            k += 1;
            alive[k - 1]
        });
        let mut k = 0;
        self.carry.retain(|_| {
            k += 1;
            alive[k - 1]
        });
        if self.group.is_empty() {
            return Status::Done;
        }
        // The prey is eaten up (or gone): the next one; none left: done once nothing is carried.
        let empty = self.prey.is_none_or(|g| w.entity(g).is_none_or(|e| (e.is_carcass || e.is_dying() || e.hp <= 0.0) && e.resource_left <= 0.0));
        if empty {
            if let Some(g) = self.prey.take() {
                self.done.push(g);
                self.ends.push(HuntEnd::Finished);
            }
            self.prey = self.next_prey(w);
            match self.prey {
                Some(g) => out.push((P1, aoe_core::Command::Gather { units: self.group.clone(), target: g })),
                None => {
                    if self.group.iter().any(|&v| w.entity(v).is_some_and(|e| e.carry_amount > 0.0)) {
                        return Status::Running;
                    }
                    out.push((P1, aoe_core::Command::Stop { units: self.group.clone() }));
                    self.free.extend(self.group.drain(..));
                    self.carry.clear();
                    return Status::Done;
                }
            }
        }
        // A villager the engine sent elsewhere (other food) or left idle: back to the prey.
        let g = self.prey.unwrap();
        let off: Vec<EntityId> = self
            .group
            .iter()
            .copied()
            .filter(|&v| {
                w.entity(v).is_some_and(|e| match &e.state {
                    aoe_core::EntityState::Idle => true,
                    aoe_core::EntityState::Gather { target, .. } => *target != g,
                    _ => false,
                })
            })
            .collect();
        if !off.is_empty() && w.tick % aoe_core::types::TICK_RATE as u64 == 0 {
            out.push((P1, aoe_core::Command::Gather { units: off, target: g }));
        }
        Status::Running
    }

    /// The next gazelle for `v`, or `v` is free.
    fn give(&mut self, w: &World, v: EntityId) {
        let taken: Vec<EntityId> = self.ctl.hunting().into_iter().map(|h| h.1).collect();
        let next = self
            .herd
            .iter()
            .copied()
            .filter(|g| !taken.contains(g) && !self.done.contains(g))
            .filter_map(|g| w.entity(g).filter(|e| !e.is_dying() && !e.is_carcass && e.hp > 0.0))
            .min_by(|a, b| a.pos.distance(self.home).total_cmp(&b.pos.distance(self.home)))
            .map(|e| e.id);
        match (next, self.ctl.free_slot()) {
            (Some(g), Some(s)) => self.ctl.assign(w, s, v, g),
            _ => self.free.push(v),
        }
    }

    /// Whether a gazelle of the herd is left for another hunter.
    pub fn has_prey(&self, w: &World) -> bool {
        if self.way == HuntWay::InPlace {
            return self.prey.is_some() || self.next_prey(w).is_some();
        }
        let taken: Vec<EntityId> = self.ctl.hunting().into_iter().map(|h| h.1).collect();
        self.herd.iter().any(|g| !taken.contains(g) && !self.done.contains(g) && w.entity(*g).is_some_and(|e| !e.is_dying() && !e.is_carcass && e.hp > 0.0))
    }

    /// Another villager joins (takes the next gazelle, or is free at once).
    pub fn join(&mut self, w: &World, v: EntityId) {
        match self.way {
            HuntWay::Push => self.give(w, v),
            HuntWay::InPlace => {
                self.group.push(v);
                self.carry.push(0.0);
            }
        }
    }

    /// Once a frame.
    pub fn tick(&mut self, w: &mut World, out: &mut Cmds) -> Status {
        if self.way == HuntWay::InPlace {
            return self.tick_in_place(w, out);
        }
        let ended = self.ctl.tick(w, out);
        for (_, v, g, why) in ended {
            self.ends.push(why);
            self.done.push(g);
            if why != HuntEnd::Dead {
                self.give(w, v);
            }
        }
        if self.ctl.hunting().is_empty() { Status::Done } else { Status::Running }
    }
}
