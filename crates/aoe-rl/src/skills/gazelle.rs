//! `SănHươu` (docs/HIERARCHY_DRAFT.md, RL_DESIGN §7.0d): villagers hunt a herd of gazelles
//! with the push script and planner of `envs::hunt_group` (`HuntCtl`) or `InPlace`.
//!
//! Reads only [`Belief`], routes every emitted command (including `HuntCtl` commands)
//! through [`Ctx::emit`], and drops off carried meat cleanly before releasing units on
//! completion or [`Skill::cancel`].

use super::{Belief, Ctx, Skill, Status, drain_cargo};
use crate::envs::hunt_group::{HuntCtl, HuntEnd};
use aoe_core::{Command, EntityId, EntityState, UnitKind, World};
use glam::Vec2;

/// Gazelles known in `belief` chained to `first` with gaps of at most `gap` tiles.
pub fn herd(belief: &Belief, first: EntityId, gap: f32) -> Vec<EntityId> {
    let all: Vec<(EntityId, Vec2)> = belief
        .live_wildlife(UnitKind::Gazelle)
        .map(|e| (e.id, e.pos))
        .collect();
    let mut out = vec![first];
    let mut i = 0;
    while i < out.len() {
        let p = belief.wildlife_by_id(out[i]).map_or(Vec2::ZERO, |e| e.pos);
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
    /// All villagers shoot the same gazelle where it stands, then carry it home.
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
    /// Villagers with nothing left to hunt (already empty & stopped).
    pub free: Vec<EntityId>,
    home: Vec2,
    pub ends: Vec<HuntEnd>,
    /// Villagers finishing cargo drop-off before moving to `free` / completing cancel.
    draining: Vec<EntityId>,
    drain_ticks: u32,
    cancelling: bool,
}

impl GazelleHunt {
    /// `vils`: at most 4. `herd`: the gazelles to hunt.
    pub fn new(w: &World, belief: &Belief, vils: &[EntityId], herd: Vec<EntityId>, way: HuntWay) -> Self {
        let home = belief
            .own_buildings()
            .find(|e| e.kind == UnitKind::TownCenter)
            .map_or(Vec2::ZERO, |e| e.pos);
        let mut me = Self {
            way,
            ctl: HuntCtl::new(w),
            group: Vec::new(),
            prey: None,
            carry: Vec::new(),
            got: 0.0,
            herd,
            done: Vec::new(),
            free: Vec::new(),
            home,
            ends: Vec::new(),
            draining: Vec::new(),
            drain_ticks: 0,
            cancelling: false,
        };
        for &v in vils {
            me.join(belief, v);
        }
        me
    }

    pub fn delivered(&self) -> f32 {
        match self.way {
            HuntWay::Push => self.ctl.delivered(),
            HuntWay::InPlace => self.got,
        }
    }

    /// Villagers currently owned by this hunt (including those draining cargo before release).
    pub fn hunters(&self) -> Vec<EntityId> {
        let mut out = match self.way {
            HuntWay::Push => self.ctl.hunting().into_iter().map(|h| h.0).collect(),
            HuntWay::InPlace => self.group.clone(),
        };
        for &v in &self.draining {
            if !out.contains(&v) {
                out.push(v);
            }
        }
        out
    }

    /// `InPlace`: the live gazelle of the herd nearest the group (or home).
    fn next_prey(&self, belief: &Belief) -> Option<EntityId> {
        let at = self
            .group
            .iter()
            .filter_map(|&v| belief.own_entity(v))
            .map(|v| v.pos)
            .next()
            .unwrap_or(self.home);
        self.herd
            .iter()
            .filter(|g| !self.done.contains(g))
            .filter_map(|&g| belief.wildlife_by_id(g).filter(|e| e.is_live_wildlife()))
            .min_by(|a, b| a.pos.distance(at).total_cmp(&b.pos.distance(at)))
            .map(|e| e.id)
    }

    fn tick_in_place(&mut self, ctx: &mut Ctx, belief: &Belief) -> Status {
        // Deliveries: a load goes down only at a drop.
        for (i, &v) in self.group.iter().enumerate() {
            let c = belief
                .own_entity(v)
                .filter(|e| !e.is_dying)
                .map_or(0.0, |e| e.carry_amount);
            if c < self.carry[i] && belief.own_entity(v).is_some_and(|e| !e.is_dying) {
                self.got += self.carry[i] - c;
            }
            self.carry[i] = c;
        }
        let alive: Vec<bool> = self
            .group
            .iter()
            .map(|&v| belief.own_entity(v).is_some_and(|e| e.is_alive()))
            .collect();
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
        // Prey depleted or vanished from sight: pick next; none left -> drain cargo & Done.
        let empty = self.prey.is_none_or(|g| {
            belief
                .wildlife_by_id(g)
                .is_none_or(|e| (e.is_carcass || e.is_dying || e.hp <= 0.0) && e.resource_left <= 0.0)
        });
        if empty {
            if let Some(g) = self.prey.take() {
                self.done.push(g);
                self.ends.push(HuntEnd::Finished);
            }
            self.prey = self.next_prey(belief);
            match self.prey {
                Some(g) => {
                    if let Some(o) = belief.wildlife_by_id(g) {
                        if o.visible_now {
                            ctx.emit(Command::Gather { units: self.group.clone(), target: g });
                        } else {
                            ctx.emit(Command::Move { units: self.group.clone(), target: o.pos });
                        }
                    }
                    return Status::Running;
                }
                None => {
                    if drain_cargo(ctx, belief, &self.group, &mut self.drain_ticks) {
                        self.free.extend(self.group.drain(..));
                        self.carry.clear();
                        return Status::Done;
                    }
                    return Status::Running;
                }
            }
        }
        // Re-task idle or off-target villagers once per second.
        let g = self.prey.unwrap();
        let Some(po) = belief.wildlife_by_id(g) else {
            return Status::Running;
        };
        let off: Vec<EntityId> = self
            .group
            .iter()
            .copied()
            .filter(|&v| {
                belief.own_entity(v).is_some_and(|e| match &e.state {
                    EntityState::Idle => true,
                    EntityState::Gather { target, .. } => *target != g,
                    _ => false,
                })
            })
            .collect();
        if !off.is_empty() && belief.tick % aoe_core::types::TICK_RATE as u64 == 0 {
            if po.visible_now {
                ctx.emit(Command::Gather { units: off, target: g });
            } else {
                let idle: Vec<EntityId> = off
                    .into_iter()
                    .filter(|&v| belief.own_entity(v).is_some_and(|e| matches!(e.state, EntityState::Idle)))
                    .collect();
                if !idle.is_empty() {
                    ctx.emit(Command::Move { units: idle, target: po.pos });
                }
            }
        }
        Status::Running
    }

    /// The next gazelle for `v`, or drain cargo before moving `v` to `free`.
    fn give(&mut self, belief: &Belief, v: EntityId) {
        let taken: Vec<EntityId> = self.ctl.hunting().into_iter().map(|h| h.1).collect();
        let next = self
            .herd
            .iter()
            .copied()
            .filter(|g| !taken.contains(g) && !self.done.contains(g))
            .filter_map(|g| belief.wildlife_by_id(g).filter(|e| e.is_live_wildlife()))
            .min_by(|a, b| a.pos.distance(self.home).total_cmp(&b.pos.distance(self.home)))
            .map(|e| (e.id, e.pos));
        match (next, self.ctl.free_slot()) {
            (Some((g, gp)), Some(s)) => self.ctl.assign_at(s, v, g, gp),
            _ => {
                if belief.own_entity(v).is_some_and(|u| u.is_alive() && u.carry_amount > 0.0) {
                    if !self.draining.contains(&v) {
                        self.draining.push(v);
                    }
                } else {
                    self.free.push(v);
                }
            }
        }
    }

    /// Whether a live gazelle of the herd is left in `belief` for another hunter.
    pub fn has_prey(&self, belief: &Belief) -> bool {
        if self.cancelling {
            return false;
        }
        if self.way == HuntWay::InPlace {
            return self.prey.is_some() || self.next_prey(belief).is_some();
        }
        let taken: Vec<EntityId> = self.ctl.hunting().into_iter().map(|h| h.1).collect();
        self.herd.iter().any(|g| {
            !taken.contains(g)
                && !self.done.contains(g)
                && belief.wildlife_by_id(*g).is_some_and(|e| e.is_live_wildlife())
        })
    }

    /// Another villager joins (takes the next gazelle, or is queued for release).
    pub fn join(&mut self, belief: &Belief, v: EntityId) {
        match self.way {
            HuntWay::Push => self.give(belief, v),
            HuntWay::InPlace => {
                self.group.push(v);
                self.carry.push(0.0);
            }
        }
    }
}

impl Skill for GazelleHunt {
    fn step(&mut self, ctx: &mut Ctx, belief: &Belief) -> Status {
        if self.cancelling {
            return if drain_cargo(ctx, belief, &self.draining, &mut self.drain_ticks) {
                self.free.extend(self.draining.drain(..));
                Status::Cancelled
            } else {
                Status::Running
            };
        }

        if !self.draining.is_empty() && drain_cargo(ctx, belief, &self.draining, &mut self.drain_ticks) {
            self.free.extend(self.draining.drain(..));
            self.drain_ticks = 0;
        }

        if self.way == HuntWay::InPlace {
            return self.tick_in_place(ctx, belief);
        }

        let mut raw = Vec::new();
        let ended = self.ctl.tick(ctx.world, &mut raw);
        for (_, cmd) in raw {
            ctx.emit(cmd);
        }
        for (_, v, g, why) in ended {
            self.ends.push(why);
            self.done.push(g);
            if why != HuntEnd::Dead {
                self.give(belief, v);
            }
        }
        if self.ctl.hunting().is_empty() && self.draining.is_empty() {
            Status::Done
        } else {
            Status::Running
        }
    }

    fn cancel(&mut self, ctx: &mut Ctx, belief: &Belief) -> Status {
        if !self.cancelling {
            self.cancelling = true;
            let active: Vec<EntityId> = match self.way {
                HuntWay::Push => self.ctl.take_hunters(),
                HuntWay::InPlace => self.group.drain(..).collect(),
            };
            for v in active {
                if !self.draining.contains(&v) {
                    self.draining.push(v);
                }
            }
            self.carry.clear();
            self.prey = None;
        }
        self.step(ctx, belief)
    }

    fn value(&self, belief: &Belief) -> f32 {
        if self.cancelling {
            return 0.0;
        }
        self.herd
            .iter()
            .filter(|g| !self.done.contains(g))
            .filter_map(|&g| belief.wildlife_by_id(g))
            .map(|e| {
                if e.is_carcass {
                    e.resource_left
                } else if e.is_live_wildlife() {
                    150.0
                } else {
                    0.0
                }
            })
            .sum()
    }

    fn units(&self) -> Vec<EntityId> {
        self.hunters()
    }
}
