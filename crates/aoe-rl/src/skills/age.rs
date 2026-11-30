//! `LênĐời2`, scripted (docs/HIERARCHY_DRAFT.md): the time to beat for the RL skill, and
//! its teacher. It calls the other skills:
//!
//! * TC: a villager whenever it is idle, there is room and food, until `target_vils`.
//! * Houses: one at a time when the room left is at most what the TC is making, by one
//!   villager taken from wood (else from food).
//! * Scouting: one start villager scouts until a berry cluster is known (any explored
//!   bush), then joins food.
//! * A free villager goes to wood while the wood still needed (Granary, Storage Pit, the
//!   houses up to `target_vils`, less what is in stock) is more than nothing and wood has
//!   fewer villagers than food; else to food. Wood is cut with a Storage Pit built at the
//!   forest (it is one of the two Tool Age buildings). When no wood is needed any more,
//!   the wood villagers go to food.
//! * Food, by the rates measured (RL_DESIGN §7.0e): berries with a Granary at the
//!   cluster nearest the TC (≈20–23 food per villager-minute) while bushes are left; else
//!   an elephant lured home (16.4) once 5 food villagers are free; else scouting for food.
//! * Tool Age buildings: when fewer than two are built, being built, or due from a
//!   gathering group (Granary at the berries, Storage Pit at the forest), one more is built
//!   on its own (a Storage Pit by the nearest known trees, else a Granary, else Barracks).
//! * The Tool Age is clicked as soon as `can_advance_age` allows.
//!
//! Only what P1 has explored is used (objects on explored tiles).

use super::build::Build;
use super::elephant::{ElephantHunt, Way};
use super::harvest::Harvest;
use super::scout::Scout;
use super::{Cmds, P1, Status};
use aoe_core::{Age, Command, EntityId, FogState, UnitKind, World};
use glam::Vec2;

#[derive(Clone)]
pub struct AgeUp {
    pub target_vils: usize,
    tc: EntityId,
    home: Vec2,
    berries: Option<Harvest>,
    wood: Option<Harvest>,
    elephant: Option<ElephantHunt>,
    house: Option<Build>,
    /// A Tool Age building no gathering group is going to build (no bushes known for a
    /// Granary, no wood group for a Storage Pit).
    extra: Option<Build>,
    scout: Option<Scout>,
    /// Scouting for food (no bushes or elephants known).
    food_scout: Option<Scout>,
    pub clicked_at: Option<u64>,
    pub log: Vec<String>,
}

fn known(w: &World, p: Vec2) -> bool {
    w.view_state(P1, p.x.floor() as i32, p.y.floor() as i32) != FogState::Unexplored
}

impl AgeUp {
    pub fn new(w: &World, target_vils: usize) -> Self {
        let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap();
        Self {
            target_vils,
            tc: tc.id,
            home: tc.pos,
            berries: None,
            wood: None,
            elephant: None,
            house: None,
            extra: None,
            scout: None,
            food_scout: None,
            clicked_at: None,
            log: Vec::new(),
        }
    }

    /// What a villager is doing, for replays.
    pub fn job_of(&self, v: EntityId) -> &'static str {
        if self.berries.as_ref().is_some_and(|h| h.vils.contains(&v)) {
            "berries"
        } else if self.wood.as_ref().is_some_and(|h| h.vils.contains(&v)) {
            "wood"
        } else if self.elephant.as_ref().is_some_and(|e| e.units().contains(&v)) {
            "elephant"
        } else if self.house.as_ref().is_some_and(|h| h.vils.contains(&v)) || self.extra.as_ref().is_some_and(|h| h.vils.contains(&v)) {
            "build"
        } else if self.scout.as_ref().is_some_and(|s| s.unit == v) || self.food_scout.as_ref().is_some_and(|s| s.unit == v) {
            "scout"
        } else {
            "free"
        }
    }

    fn villagers(w: &World) -> Vec<EntityId> {
        w.entities.iter().filter(|e| e.owner == P1 && e.kind == UnitKind::Villager && !e.is_dying() && e.hp > 0.0).map(|e| e.id).collect()
    }

    fn busy(&self) -> Vec<EntityId> {
        let mut b = Vec::new();
        if let Some(h) = &self.berries {
            b.extend(&h.vils);
        }
        if let Some(h) = &self.wood {
            b.extend(&h.vils);
        }
        if let Some(e) = &self.elephant {
            b.extend(e.units());
        }
        if let Some(h) = &self.house {
            b.extend(&h.vils);
        }
        if let Some(h) = &self.extra {
            b.extend(&h.vils);
        }
        if let Some(s) = &self.scout {
            b.push(s.unit);
        }
        if let Some(s) = &self.food_scout {
            b.push(s.unit);
        }
        b
    }

    /// Wood still needed for the plan, less the stock.
    fn wood_needed(&self, w: &World) -> f32 {
        let st = w.stats_for(P1);
        let has = |k: UnitKind| w.entities.iter().any(|e| e.owner == P1 && e.kind == k && !e.is_dying());
        let mut need = 0.0;
        for k in [UnitKind::Granary, UnitKind::StoragePit] {
            if !has(k) {
                need += st.cost(k).wood;
            }
        }
        let cap = w.player(P1).pop_cap as usize;
        let house_room = UnitKind::House.pop_bonus() as usize;
        let houses = self.target_vils.saturating_sub(cap).div_ceil(house_room.max(1));
        need += houses as f32 * st.cost(UnitKind::House).wood;
        need - w.player(P1).resources.wood
    }

    fn food_group(&self) -> usize {
        self.berries.as_ref().map_or(0, |h| h.vils.len())
    }

    /// The nearest known bush to home, if any.
    fn known_bush(&self, w: &World) -> Option<EntityId> {
        w.entities
            .iter()
            .filter(|e| e.kind == UnitKind::BerryBush && e.resource_left > 0.0 && known(w, e.pos))
            .min_by(|a, b| a.pos.distance(self.home).total_cmp(&b.pos.distance(self.home)))
            .map(|e| e.id)
    }

    fn known_elephant(&self, w: &World) -> Option<EntityId> {
        w.entities
            .iter()
            .filter(|e| e.kind == UnitKind::Elephant && !e.is_dying() && !e.is_carcass && e.hp > 0.0 && known(w, e.pos))
            .min_by(|a, b| a.pos.distance(self.home).total_cmp(&b.pos.distance(self.home)))
            .map(|e| e.id)
    }

    fn nearest_tree(&self, w: &World) -> Option<EntityId> {
        w.entities
            .iter()
            .filter(|e| e.kind == UnitKind::Tree && e.resource_left > 0.0 && known(w, e.pos))
            .filter(|e| {
                let (x, y) = (e.pos.x.floor() as i32, e.pos.y.floor() as i32);
                (-1..=1).any(|dy| (-1..=1).any(|dx| (dx, dy) != (0, 0) && w.map.is_walkable(x + dx, y + dy)))
            })
            .min_by(|a, b| a.pos.distance(self.home).total_cmp(&b.pos.distance(self.home)))
            .map(|e| e.id)
    }

    fn note(&mut self, w: &World, s: String) {
        self.log.push(format!("{:.0}s {s}", w.tick as f32 / aoe_core::types::TICK_RATE));
    }

    /// Once a frame. Done when the Tool Age is reached.
    pub fn tick(&mut self, w: &World, out: &mut Cmds) -> Status {
        let p = w.player(P1);
        if p.age >= Age::Tool {
            return Status::Done;
        }
        let vils = Self::villagers(w);
        if vils.is_empty() {
            return Status::Failed;
        }
        if w.tick % (60 * aoe_core::types::TICK_RATE as u64) == 0 {
            let r = p.resources;
            let (b, wd, el) = (self.berries.as_ref().map_or(0, |h| h.vils.len()), self.wood.as_ref().map_or(0, |h| h.vils.len()), self.elephant.is_some());
            let idle = vils.iter().filter(|&&v| w.entity(v).is_some_and(|e| matches!(e.state, aoe_core::EntityState::Idle))).count();
            self.note(w, format!("[food {:.0} wood {:.0} | vils {} pop {}/{} | berries {b} wood {wd} elephant {el} house {} scout {} | idle {idle}]", r.food, r.wood, vils.len(), p.pop, p.pop_cap, self.house.is_some(), self.scout.is_some() || self.food_scout.is_some()));
        }
        // Age.
        if self.clicked_at.is_none() && w.can_advance_age(P1).is_ok() {
            self.clicked_at = Some(w.tick);
            out.push((P1, Command::AdvanceAge { town_center: self.tc }));
            self.note(w, "Tool Age clicked".into());
        }
        // TC.
        let queued = w.entity(self.tc).map_or(0, |t| t.train_queue.len());
        let room = p.pop_cap.saturating_sub(p.pop) as usize;
        let villager_cost = w.unit_cost(P1, UnitKind::Villager);
        if queued == 0 && room > 0 && vils.len() < self.target_vils && p.researching_age.is_none() && p.resources.can_afford(villager_cost) {
            out.push((P1, Command::Train { building: self.tc, kind: UnitKind::Villager }));
        }
        // House.
        if self.house.is_none() && room <= queued.max(1) && (vils.len() + queued) < self.target_vils && p.resources.can_afford(w.unit_cost(P1, UnitKind::House)) {
            let from_wood = self.wood.as_ref().and_then(|h| h.vils.first().copied());
            let from_food = self.berries.as_ref().and_then(|h| h.vils.first().copied());
            let free = vils.iter().copied().find(|v| !self.busy().contains(v));
            if let Some(v) = free.or(from_wood).or(from_food) {
                if let Some(h) = self.wood.as_mut() {
                    h.remove(v);
                }
                if let Some(h) = self.berries.as_mut() {
                    h.remove(v);
                }
                self.house = Some(Build::new(&[v], UnitKind::House, self.home, 12));
                self.note(w, format!("house by {v:?}"));
            }
        }
        if let Some(h) = self.house.as_mut()
            && h.tick(w, out) != Status::Running
        {
            self.house = None;
        }
        // Scouting at the start, until a bush is known.
        if self.scout.is_none() && self.berries.is_none() && self.known_bush(w).is_none() && !vils.is_empty() {
            let free = vils.iter().copied().find(|v| !self.busy().contains(v));
            if let Some(v) = free {
                self.scout = Some(Scout::new(v, self.home));
                self.note(w, format!("scout {v:?}"));
            }
        }
        let (bush_known, el_known) = (self.known_bush(w).is_some(), self.known_elephant(w).is_some());
        if let Some(s) = self.scout.as_mut() {
            let st = s.tick(w, out);
            if st != Status::Running || bush_known {
                out.push((P1, Command::Stop { units: vec![s.unit] }));
                self.scout = None;
            }
        }
        if let Some(s) = self.food_scout.as_mut() {
            let st = s.tick(w, out);
            if st != Status::Running || bush_known || el_known {
                out.push((P1, Command::Stop { units: vec![s.unit] }));
                self.food_scout = None;
            }
        }
        // Tool Age buildings: built or being built, or to be built by a gathering group
        // (its site); when fewer than two, one more is built on its own.
        let qual = |k: UnitKind| matches!(k, UnitKind::Granary | UnitKind::StoragePit | UnitKind::Barracks);
        let mut have: Vec<UnitKind> = w.entities.iter().filter(|e| e.owner == P1 && qual(e.kind) && !e.is_dying()).map(|e| e.kind).collect();
        if self.berries.as_ref().is_some_and(|h| h.build && !h.gathering()) {
            have.push(UnitKind::Granary);
        }
        if self.wood.as_ref().is_some_and(|h| h.build && !h.gathering()) {
            have.push(UnitKind::StoragePit);
        }
        if let Some(b) = &self.extra {
            have.push(b.kind);
        }
        have.dedup();
        if have.len() < 2 && self.extra.is_none() {
            let kind = [UnitKind::StoragePit, UnitKind::Granary, UnitKind::Barracks].into_iter().find(|k| !have.contains(k)).unwrap();
            if p.resources.can_afford(w.unit_cost(P1, kind)) {
                let free = vils.iter().copied().find(|v| !self.busy().contains(v));
                let from = free.or(self.wood.as_ref().and_then(|h| h.vils.first().copied())).or(self.berries.as_ref().and_then(|h| h.vils.first().copied()));
                if let Some(v) = from {
                    if let Some(h) = self.wood.as_mut() {
                        h.remove(v);
                    }
                    if let Some(h) = self.berries.as_mut() {
                        h.remove(v);
                    }
                    // A Storage Pit by the nearest known trees, else by the TC.
                    let near = if kind == UnitKind::StoragePit { self.nearest_tree(w).and_then(|t| w.entity(t)).map_or(self.home, |t| t.pos) } else { self.home };
                    self.extra = Some(Build::new(&[v], kind, near, 12));
                    self.note(w, format!("{kind:?} by {v:?}"));
                }
            }
        }
        if let Some(b) = self.extra.as_mut() {
            match b.tick(w, out) {
                Status::Running => {}
                Status::Done => self.extra = None,
                Status::Failed => {
                    let k = b.kind;
                    self.extra = None;
                    self.note(w, format!("{k:?} failed"));
                }
            }
        }
        // Wood no longer needed (and its site, if any, up): its villagers go to food.
        let need_wood = self.wood_needed(w) > 0.0;
        if !need_wood && self.wood.as_ref().is_some_and(|h| h.gathering()) && let Some(h) = self.wood.take() {
            out.push((P1, Command::Stop { units: h.vils.clone() }));
            self.note(w, "wood done".into());
        }
        // Wood needed but nobody on it (all went to food): one food villager goes, once a
        // second.
        if need_wood && self.wood.as_ref().is_none_or(|h| h.vils.is_empty()) && self.food_group() >= 2 && w.tick % aoe_core::types::TICK_RATE as u64 == 0 && let Some(t) = self.nearest_tree(w) {
            let v = self.berries.as_ref().unwrap().vils[0];
            self.berries.as_mut().unwrap().remove(v);
            match self.wood.as_mut() {
                Some(h) => h.add(v),
                None => {
                    let has_pit = w.entities.iter().any(|e| e.owner == P1 && e.kind == UnitKind::StoragePit && !e.is_dying());
                    self.wood = Some(Harvest::new(w, &[v], t, !has_pit, None));
                }
            }
            self.note(w, format!("wood by {v:?} (from food)"));
        }
        if std::env::var("AGE_DUMP").is_ok_and(|t| t.parse::<u64>().ok() == Some(w.tick / aoe_core::types::TICK_RATE as u64)) && w.tick % aoe_core::types::TICK_RATE as u64 == 0 {
            for &v in &vils {
                let e = w.entity(v).unwrap();
                eprintln!("  {v:?} {:.1?} carry {:.1} {:?}", e.pos, e.carry_amount, e.state);
            }
            if let Some(h) = &self.berries {
                for &b in &h.sources {
                    eprintln!("  bush {b:?} left {:?}", w.entity(b).map(|b| b.resource_left));
                }
            }
        }
        // Free villagers.
        let busy = self.busy();
        for v in vils.iter().copied().filter(|v| !busy.contains(v)) {
            // Wood only where a tree is known (else food, or scouting).
            let can_wood = self.wood.is_some() || self.nearest_tree(w).is_some();
            let to_wood = need_wood && can_wood && self.wood.as_ref().map_or(0, |h| h.vils.len()) < self.food_group().max(1);
            if to_wood || (self.berries.is_none() && self.known_bush(w).is_none() && need_wood && can_wood) {
                match self.wood.as_mut() {
                    Some(h) => h.add(v),
                    None => {
                        if let Some(t) = self.nearest_tree(w) {
                            let has_pit = w.entities.iter().any(|e| e.owner == P1 && e.kind == UnitKind::StoragePit && !e.is_dying());
                            self.wood = Some(Harvest::new(w, &[v], t, !has_pit, None));
                            self.note(w, format!("wood by {v:?}"));
                        }
                    }
                }
                continue;
            }
            match self.berries.as_mut() {
                Some(h) => h.add(v),
                None => {
                    if let Some(b) = self.known_bush(w) {
                        let has_granary = w.entities.iter().any(|e| e.owner == P1 && e.kind == UnitKind::Granary && !e.is_dying());
                        self.berries = Some(Harvest::new(w, &[v], b, !has_granary, None));
                        self.note(w, format!("berries by {v:?}"));
                    } else if self.food_scout.is_none() && self.scout.is_none() {
                        self.food_scout = Some(Scout::new(v, self.home));
                        self.note(w, format!("food scout {v:?}"));
                    }
                }
            }
        }
        if let Some(h) = self.wood.as_mut()
            && !h.vils.is_empty()
        {
            h.tick(w, out);
        }
        if let Some(h) = self.berries.as_mut()
            && !h.vils.is_empty()
            && h.tick(w, out) == Status::Done
        {
            // Cluster empty: the villagers are free again (next cluster, or elephants).
            self.berries = None;
            self.note(w, "berries done".into());
        }
        // No bushes left: 5 food villagers on an elephant.
        if self.berries.is_none() && self.elephant.is_none() {
            let free: Vec<EntityId> = vils.iter().copied().filter(|v| !self.busy().contains(v)).collect();
            if free.len() >= 5
                && let Some(e) = self.known_elephant(w)
                && let Some(h) = ElephantHunt::new(w, e, &free[..5], Way::Lure)
            {
                self.elephant = Some(h);
                self.note(w, "elephant".into());
            }
        }
        if let Some(e) = self.elephant.as_mut()
            && e.tick(w, out) != Status::Running
        {
            self.elephant = None;
        }
        Status::Running
    }
}
