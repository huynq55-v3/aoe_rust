//! Boolean action checks for RL action masks (docs/RL_DESIGN.md §3.4).
//!
//! Each `check_*` mirrors the conditions under which `World::apply_command` acts on the
//! matching `Command`, without allocating:
//!   * `engine`: `apply_command` would change the world (pay, queue, give an order...).
//!   * `policy`: extra restrictions for learning agents only. Kept separate so tests can
//!     verify `engine` against the real command handler:
//!       - attack / gather: the target is currently shown to the player (no fog cheating);
//!       - train: room under the pop cap now, and no switch of unit type while a queue
//!         exists (the engine empties the queue with a refund, which a policy can churn);
//!       - build: at least one valid builder, and the footprint is explored.
//!
//! An action is allowed in a mask when `engine && policy`. Keep these in sync with
//! `apply_command`; `tests/mask.rs` fuzzes them against it.

use super::World;
use crate::command::Command;
use crate::fog::FogState;
use crate::types::{Age, EntityId, PlayerId, ResourceType, UnitKind};
use crate::world::TrainJobKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Check {
    pub engine: bool,
    pub policy: bool,
}

impl Check {
    pub const NO: Check = Check { engine: false, policy: false };

    #[inline]
    pub fn allowed(self) -> bool {
        self.engine && self.policy
    }
}

impl World {
    #[inline]
    fn own_unit_ok(&self, player: PlayerId, uid: EntityId, villager_only: bool) -> bool {
        self.entity_index(uid).is_some_and(|i| {
            let e = &self.entities[i];
            e.owner == player
                && !e.is_dying()
                && if villager_only { e.kind == UnitKind::Villager } else { e.kind.is_mobile() }
        })
    }

    #[inline]
    fn any_own_unit(&self, player: PlayerId, units: &[EntityId], villager_only: bool) -> bool {
        units.iter().any(|&u| self.own_unit_ok(player, u, villager_only))
    }

    /// `Command::Move` / `Command::AttackMove` (`issue_group_move`).
    pub fn check_move(&self, player: PlayerId, units: &[EntityId]) -> Check {
        let ok = self.any_own_unit(player, units, false);
        Check { engine: ok, policy: true }
    }

    /// `Command::AttackUnit`.
    pub fn check_attack(&self, player: PlayerId, units: &[EntityId], target: EntityId) -> Check {
        let Some(t_idx) = self.entity_index(target) else { return Check::NO };
        let t = &self.entities[t_idx];
        let t_owner = t.owner;
        let engine = t.is_alive_combat_target()
            && t_owner != player
            && (!t_owner.is_gaia() || t.kind.is_wildlife())
            && (t_owner.is_gaia() || self.is_hostile(player, t_owner))
            && !(self.config.bronze_age_combat_only
                && !t_owner.is_gaia()
                && self.player(player).age < Age::Bronze)
            && self.any_own_unit(player, units, false);
        Check { engine, policy: self.shown_to(player, t_idx) }
    }

    /// `Command::Gather`.
    pub fn check_gather(&self, player: PlayerId, units: &[EntityId], target: EntityId) -> Check {
        let Some(t_idx) = self.entity_index(target) else { return Check::NO };
        let t = &self.entities[t_idx];
        let harvestable = !t.is_dying()
            && t.kind.resource_yield().is_some()
            && (t.resource_left > 0.0 || t.kind.is_wildlife())
            && (!t.kind.is_building()
                || (t.kind == UnitKind::Farm && t.owner == player && t.is_completed()));
        let engine = harvestable && self.any_own_unit(player, units, true);
        Check { engine, policy: t.owner == player || self.shown_to(player, t_idx) }
    }

    /// `Command::Train`.
    pub fn check_train(&self, player: PlayerId, building: EntityId, kind: UnitKind) -> Check {
        if kind.is_building() {
            return Check::NO;
        }
        let Some(b_idx) = self.entity_index(building) else { return Check::NO };
        let b = &self.entities[b_idx];
        if b.owner != player
            || !b.is_completed()
            || b.is_dying()
            || !self.can_train_at(player, kind, b.kind)
            || b.train_queue.iter().any(|j| !matches!(j.kind, TrainJobKind::Unit(_)))
        {
            return Check::NO;
        }
        let switch = b
            .train_queue
            .back()
            .is_some_and(|j| !matches!(j.kind, TrainJobKind::Unit(k) if k == kind));
        let afford = self.player(player).resources.can_afford(self.unit_cost(player, kind));
        // Switching empties the queue (a change) even when the new unit is then unaffordable.
        let engine = switch || afford;
        let p = self.player(player);
        let policy = !switch && afford && p.pop < p.pop_cap;
        Check { engine, policy }
    }

    /// `Command::Build`.
    pub fn check_build(&self, player: PlayerId, builders: &[EntityId], kind: UnitKind, tile: (i32, i32)) -> Check {
        let engine = self.can_build(player, kind).is_ok() && self.check_build_placement(player, kind, tile) == 0;
        if !engine {
            return Check::NO;
        }
        let (fw, fh) = kind.footprint();
        let explored = (0..fh).all(|dy| {
            (0..fw).all(|dx| self.view_state(player, tile.0 + dx, tile.1 + dy) != FogState::Unexplored)
        });
        Check { engine, policy: explored && self.any_own_unit(player, builders, true) }
    }

    /// `Command::AdvanceAge`.
    pub fn check_advance_age(&self, player: PlayerId, town_center: EntityId) -> Check {
        let Some(b_idx) = self.entity_index(town_center) else { return Check::NO };
        let b = &self.entities[b_idx];
        if b.owner != player
            || b.kind != UnitKind::TownCenter
            || !b.is_completed()
            || b.is_dying()
            || b.train_queue.len() >= 8
        {
            return Check::NO;
        }
        let Ok(next) = self.can_advance_age(player) else { return Check::NO };
        let engine = match self.age_tech_id(player, next).filter(|_| self.has_tech_tree()) {
            Some(t) => self.research_blocker(player, town_center, t).is_none(),
            None => true,
        };
        Check { engine, policy: true }
    }

    /// `Command::Research`.
    pub fn check_research(&self, player: PlayerId, building: EntityId, tech: u16) -> Check {
        let tech = tech as usize;
        if tech >= self.techs().len() {
            return Check::NO;
        }
        let engine = self.research_blocker(player, building, tech).is_none()
            && self.player(player).resources.can_afford(self.tech_cost(tech));
        Check { engine, policy: true }
    }

    /// `Command::Tribute`. Engine: something would move. Policy: the full amount plus the
    /// fee is in stock (the engine would otherwise send everything at a loss).
    pub fn check_tribute(&self, player: PlayerId, to: PlayerId, res: ResourceType, amount: f32) -> Check {
        match self.tribute_amounts(player, to, res, amount) {
            None => Check::NO,
            Some((give, _)) => Check { engine: true, policy: give >= amount },
        }
    }

    /// Dispatch for the commands RL agents use. Others return `None` (not masked).
    pub fn check_command(&self, player: PlayerId, cmd: &Command) -> Option<Check> {
        Some(match cmd {
            Command::Move { units, .. } | Command::AttackMove { units, .. } => self.check_move(player, units),
            Command::AttackUnit { units, target } => self.check_attack(player, units, *target),
            Command::Gather { units, target } => self.check_gather(player, units, *target),
            Command::Train { building, kind } => self.check_train(player, *building, *kind),
            Command::Build { builders, kind, tile } => self.check_build(player, builders, *kind, *tile),
            Command::AdvanceAge { town_center } => self.check_advance_age(player, *town_center),
            Command::Research { building, tech } => self.check_research(player, *building, *tech),
            Command::Tribute { to, resource, amount } => self.check_tribute(player, *to, *resource, *amount),
            _ => return None,
        })
    }
}
