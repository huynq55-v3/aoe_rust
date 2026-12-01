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
//!   cluster nearest the TC (≈20–23 food per villager-minute) while it has a bush per
//!   forager; then gazelles (`skills::gazelle`, ≈13–19), up to 4 hunters per herd (a herd:
//!   gazelles within twice their sight of each other); then berries again; an elephant lured
//!   home (16.4) once 5 food villagers are free and nothing else is left; else scouting.
//! * Tool Age buildings: when fewer than two are built, being built, or due from a
//!   gathering group (Granary at the berries, Storage Pit at the forest), one more is built
//!   on its own (a Storage Pit by the nearest known trees, else a Granary, else Barracks).
//! * The Tool Age is clicked as soon as `can_advance_age` allows.
//!
//! Only what P1 has explored is used (objects on explored tiles).

use super::build::Build;
use super::elephant::{ElephantHunt, Way};
use super::gazelle::{GazelleHunt, HuntWay, herd};
use super::harvest::Harvest;
use super::scout::Scout;
use super::{Cmds, P1, Status};
use aoe_core::{Age, Command, EntityId, FogState, UnitKind, World};
use glam::Vec2;

/// Game farther than this from every meat drop gets a pit of its own: the hunt_group
/// measurements (RL_DESIGN §7.0d) lost most beyond herds 20 tiles away.
const FAR: f32 = 20.0;

pub struct AgeUp {
    pub target_vils: usize,
    pub hunt_way: HuntWay,
    tc: EntityId,
    home: Vec2,
    berries: Option<Harvest>,
    /// A second bush cluster with its own Granary (after the first Storage Pit).
    berries2: Option<Harvest>,
    /// A second Storage Pit by far game, built by one woodcutter.
    pit2: Option<Build>,
    /// After Tool Age: the Bronze Age buildings (2 of Market / Archery Range / Stable;
    /// the last two need a Barracks), one at a time by one villager.
    bronze: Option<Build>,
    /// Tick Tool Age was reached, and food then; tick the Bronze buildings were done.
    pub tool_at: Option<u64>,
    pub bronze_at: Option<u64>,
    /// Go on after Tool Age to the Bronze Age buildings (off: the user moved Bronze Age to
    /// a later phase; the script ends at Tool Age).
    pub bronze_prep: bool,
    wood: Option<Harvest>,
    elephant: Option<ElephantHunt>,
    /// One per herd being hunted.
    gazelles: Vec<GazelleHunt>,
    /// Gazelles of every herd ever given to a hunt (not given again: a hunt that ends at
    /// once, e.g. none of it reachable, was started again every frame on map 23).
    hunted_gz: Vec<EntityId>,
    house: Option<Build>,
    /// A Tool Age building no gathering group is going to build (no bushes known for a
    /// Granary, no wood group for a Storage Pit).
    extra: Option<Build>,
    scout: Option<Scout>,
    /// Scouting for food (no bushes or elephants known).
    food_scout: Option<Scout>,
    /// While no bush is known: every free villager looks for one, each in its own sector.
    bush_scouts: Vec<Scout>,
    /// A bush was ever known (the bush search is for the start only).
    bush_found: bool,
    /// Gazelles ever seen (where first seen), and whether an elephant was: the scout goes
    /// on until two herds and an elephant are known (an age 1 of two herds and an elephant).
    seen_gz: Vec<(EntityId, Vec2)>,
    seen_elephant: bool,
    /// The scout found nothing left unexplored.
    explored_all: bool,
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
            hunt_way: HuntWay::Push,
            tc: tc.id,
            home: tc.pos,
            berries: None,
            berries2: None,
            pit2: None,
            bronze: None,
            tool_at: None,
            bronze_at: None,
            bronze_prep: false,
            wood: None,
            elephant: None,
            gazelles: Vec::new(),
            hunted_gz: Vec::new(),
            house: None,
            extra: None,
            scout: None,
            food_scout: None,
            bush_scouts: Vec::new(),
            bush_found: false,
            seen_gz: Vec::new(),
            seen_elephant: false,
            explored_all: false,
            clicked_at: None,
            log: Vec::new(),
        }
    }

    /// What a villager is doing, for replays.
    pub fn job_of(&self, v: EntityId) -> &'static str {
        if self.berries.as_ref().is_some_and(|h| h.vils.contains(&v)) || self.berries2.as_ref().is_some_and(|h| h.vils.contains(&v)) {
            "berries"
        } else if self.wood.as_ref().is_some_and(|h| h.vils.contains(&v)) {
            "wood"
        } else if self.elephant.as_ref().is_some_and(|e| e.units().contains(&v)) {
            "elephant"
        } else if self.house.as_ref().is_some_and(|h| h.vils.contains(&v)) || self.extra.as_ref().is_some_and(|h| h.vils.contains(&v)) || [&self.pit2, &self.bronze].into_iter().flatten().any(|b| b.vils.contains(&v)) {
            "build"
        } else if self.gazelles.iter().any(|g| g.hunters().contains(&v)) {
            "gazelle"
        } else if self.scout.as_ref().is_some_and(|s| s.unit == v) || self.food_scout.as_ref().is_some_and(|s| s.unit == v) || self.bush_scouts.iter().any(|s| s.unit == v) {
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
        if let Some(h) = &self.berries2 {
            b.extend(&h.vils);
        }
        for bd in [&self.pit2, &self.bronze].into_iter().flatten() {
            b.extend(&bd.vils);
        }
        if let Some(h) = &self.berries {
            b.extend(&h.vils);
        }
        if let Some(h) = &self.wood {
            b.extend(&h.vils);
        }
        if let Some(e) = &self.elephant {
            b.extend(e.units());
        }
        for g in &self.gazelles {
            b.extend(g.hunters());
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
        for s in &self.bush_scouts {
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
        // From the Tool Age click on: the Bronze Age buildings still missing.
        if self.bronze_prep && self.clicked_at.is_some() {
            for k in self.bronze_plan(w) {
                need += st.cost(k).wood;
            }
        }
        need - w.player(P1).resources.wood
    }

    fn food_group(&self) -> usize {
        self.berries.as_ref().map_or(0, |h| h.vils.len()) + self.berries2.as_ref().map_or(0, |h| h.vils.len()) + self.gazelles.iter().map(|g| g.hunters().len()).sum::<usize>() + self.elephant.as_ref().map_or(0, |e| e.units().len())
    }

    /// A known live gazelle whose herd no one hunts yet, nearest home.
    /// No hunting before a Storage Pit is up (the user: the pit first, then the game by
    /// it); then the gazelle nearest the pit.
    fn known_herd(&self, w: &World) -> Option<EntityId> {
        self.pit_up(w)?;
        let hunted = &self.hunted_gz;
        w.entities
            .iter()
            .filter(|e| e.kind == UnitKind::Gazelle && !e.is_dying() && !e.is_carcass && e.hp > 0.0 && known(w, e.pos) && !hunted.contains(&e.id))
            .map(|e| (e.id, self.drop_dist(w, e.pos)))
            .filter(|&(_, d)| d <= FAR)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|e| e.0)
    }

    /// A completed Storage Pit (the one nearest home).
    fn pit_up(&self, w: &World) -> Option<Vec2> {
        w.entities
            .iter()
            .filter(|e| e.owner == P1 && e.kind == UnitKind::StoragePit && e.is_completed() && !e.is_dying())
            .min_by(|a, b| a.pos.distance(self.home).total_cmp(&b.pos.distance(self.home)))
            .map(|e| e.pos)
    }

    /// The elephant to lure: none before a Storage Pit is up; then the known one nearest it.
    fn elephant_to_hunt(&self, w: &World) -> Option<EntityId> {
        self.pit_up(w)?;
        w.entities
            .iter()
            .filter(|e| e.kind == UnitKind::Elephant && !e.is_dying() && !e.is_carcass && e.hp > 0.0 && known(w, e.pos))
            .map(|e| (e.id, self.drop_dist(w, e.pos)))
            .filter(|&(_, d)| d <= FAR)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|e| e.0)
    }

    /// A Granary stands, is being built, or is the berries group's site to build.
    fn granary_planned(&self, w: &World) -> bool {
        w.entities.iter().any(|e| e.owner == P1 && e.kind == UnitKind::Granary && !e.is_dying())
            || self.berries.as_ref().is_some_and(|h| h.build)
            || self.extra.as_ref().is_some_and(|b| b.kind == UnitKind::Granary)
    }

    /// Somewhere food takes another villager: a bush without a forager, a new cluster, or
    /// a gazelle no one hunts.
    fn food_room(&self, w: &World) -> bool {
        self.berries.as_ref().map_or(self.known_bush(w).is_some(), |h| h.vils.len() < self.bushes_left(w))
            || self.gazelles.iter().any(|g| g.hunters().len() < crate::envs::hunt_group::SLOTS && g.has_prey(w))
            || self.known_herd(w).is_some()
    }

    /// Live bushes of the cluster being foraged.
    fn bushes_left(&self, w: &World) -> usize {
        self.berries.as_ref().map_or(0, |h| h.sources.iter().filter(|&&b| w.entity(b).is_some_and(|b| b.resource_left > 0.0)).count())
    }

    /// The nearest known bush to home, if any.
    fn known_bush(&self, w: &World) -> Option<EntityId> {
        w.entities
            .iter()
            .filter(|e| e.kind == UnitKind::BerryBush && e.resource_left > 0.0 && known(w, e.pos))
            .filter(|e| self.berries2.as_ref().is_none_or(|h| !h.sources.contains(&e.id)))
            .min_by(|a, b| a.pos.distance(self.home).total_cmp(&b.pos.distance(self.home)))
            .map(|e| e.id)
    }

    /// A known bush of another cluster than the one foraged (none while a second is).
    fn second_bush(&self, w: &World) -> Option<EntityId> {
        let h = self.berries.as_ref()?;
        if self.berries2.is_some() {
            return None;
        }
        w.entities
            .iter()
            .filter(|e| e.kind == UnitKind::BerryBush && e.resource_left > 0.0 && known(w, e.pos) && !h.sources.contains(&e.id))
            .min_by(|a, b| a.pos.distance(self.home).total_cmp(&b.pos.distance(self.home)))
            .map(|e| e.id)
    }

    /// Completed P1 buildings meat is dropped at (the TC, Storage Pits).
    fn meat_drops(&self, w: &World) -> Vec<Vec2> {
        w.entities.iter().filter(|e| e.owner == P1 && e.is_completed() && !e.is_dying() && e.kind.accepts_dropoff(aoe_core::ResourceType::Food, true)).map(|e| e.pos).collect()
    }

    fn drop_dist(&self, w: &World, p: Vec2) -> f32 {
        self.meat_drops(w).iter().map(|q| q.distance(p)).fold(f32::INFINITY, f32::min)
    }

    /// Known live game (a gazelle no hunt was given, an elephant) farther than `FAR` from
    /// every meat drop: the nearest home.
    fn far_game(&self, w: &World) -> Option<Vec2> {
        w.entities
            .iter()
            .filter(|e| (e.kind == UnitKind::Elephant || (e.kind == UnitKind::Gazelle && !self.hunted_gz.contains(&e.id))) && !e.is_dying() && !e.is_carcass && e.hp > 0.0 && known(w, e.pos))
            .filter(|e| self.drop_dist(w, e.pos) > FAR)
            .min_by(|a, b| a.pos.distance(self.home).total_cmp(&b.pos.distance(self.home)))
            .map(|e| e.pos)
    }

    fn known_elephant(&self, w: &World) -> Option<EntityId> {
        w.entities
            .iter()
            .filter(|e| e.kind == UnitKind::Elephant && !e.is_dying() && !e.is_carcass && e.hp > 0.0 && known(w, e.pos))
            .min_by(|a, b| a.pos.distance(self.home).total_cmp(&b.pos.distance(self.home)))
            .map(|e| e.id)
    }

    /// Where woodcutters cut: by the Storage Pit when one stands, else the known tree
    /// nearest the TC (`nearest_tree`: nearest a place wood is dropped).
    fn wood_anchor(&self, w: &World) -> Option<EntityId> {
        self.nearest_tree(w)
    }

    /// Where the Storage Pit goes: the known tree (with a walkable neighbour) nearest the
    /// game nearest home (an elephant or a gazelle), so the pit stands by a forest and
    /// takes the meat too; no game known: the tree nearest the TC.
    fn pit_tree(&self, w: &World) -> Option<EntityId> {
        let game = w
            .entities
            .iter()
            .filter(|e| matches!(e.kind, UnitKind::Gazelle | UnitKind::Elephant) && !e.is_dying() && !e.is_carcass && e.hp > 0.0 && known(w, e.pos))
            .min_by(|a, b| a.pos.distance(self.home).total_cmp(&b.pos.distance(self.home)))
            .map(|e| e.pos);
        match game {
            Some(g) => self.tree_near(w, g),
            None => self.nearest_tree(w),
        }
    }

    /// The known tree (with a walkable neighbour) nearest `g`.
    fn tree_near(&self, w: &World, g: Vec2) -> Option<EntityId> {
        w.entities
            .iter()
            .filter(|e| e.kind == UnitKind::Tree && e.resource_left > 0.0 && known(w, e.pos))
            .filter(|e| {
                let (x, y) = (e.pos.x.floor() as i32, e.pos.y.floor() as i32);
                (-1..=1).any(|dy| (-1..=1).any(|dx| (dx, dy) != (0, 0) && w.map.is_walkable(x + dx, y + dy)))
            })
            .min_by(|a, b| a.pos.distance(g).total_cmp(&b.pos.distance(g)))
            .map(|e| e.id)
    }

    /// The Bronze Age buildings still to be built (none standing or being built): a Market,
    /// then a Stable, with a Barracks before it (the Stable needs one: `probe_age`).
    fn bronze_plan(&self, w: &World) -> Vec<UnitKind> {
        let has = |k: UnitKind| w.entities.iter().any(|e| e.owner == P1 && e.kind == k && !e.is_dying()) || self.bronze.as_ref().is_some_and(|b| b.kind == k);
        let mut plan = Vec::new();
        if !has(UnitKind::Market) {
            plan.push(UnitKind::Market);
        }
        if !has(UnitKind::Stable) && !has(UnitKind::ArcheryRange) {
            if !has(UnitKind::Barracks) {
                plan.push(UnitKind::Barracks);
            }
            plan.push(UnitKind::Stable);
        }
        plan
    }

    /// Two of Market / Archery Range / Stable completed.
    fn bronze_done(&self, w: &World) -> bool {
        w.entities.iter().filter(|e| e.owner == P1 && e.is_completed() && !e.is_dying() && matches!(e.kind, UnitKind::Market | UnitKind::ArcheryRange | UnitKind::Stable)).count() >= 2
    }

    /// Herds among the gazelles ever seen (gaps of at most twice a gazelle's sight).
    fn herds_seen(&self, w: &World) -> usize {
        let gap = 2.0 * w.stats_for(aoe_core::PlayerId::GAIA).get(UnitKind::Gazelle).los;
        let n = self.seen_gz.len();
        let mut herd = vec![usize::MAX; n];
        let mut count = 0;
        for i in 0..n {
            if herd[i] != usize::MAX {
                continue;
            }
            herd[i] = count;
            let mut stack = vec![i];
            while let Some(a) = stack.pop() {
                for b in 0..n {
                    if herd[b] == usize::MAX && self.seen_gz[a].1.distance(self.seen_gz[b].1) <= gap {
                        herd[b] = count;
                        stack.push(b);
                    }
                }
            }
            count += 1;
        }
        count
    }

    /// The known tree (with a walkable neighbour) nearest a place wood is dropped (a
    /// Storage Pit, built or being built, or the TC).
    fn nearest_tree(&self, w: &World) -> Option<EntityId> {
        let drops: Vec<Vec2> = w.entities.iter().filter(|e| e.owner == P1 && !e.is_dying() && e.kind.accepts_dropoff(aoe_core::ResourceType::Wood, false)).map(|e| e.pos).collect();
        let d = |p: Vec2| drops.iter().map(|q| q.distance(p)).fold(f32::INFINITY, f32::min);
        w.entities
            .iter()
            .filter(|e| e.kind == UnitKind::Tree && e.resource_left > 0.0 && known(w, e.pos))
            .filter(|e| {
                let (x, y) = (e.pos.x.floor() as i32, e.pos.y.floor() as i32);
                (-1..=1).any(|dy| (-1..=1).any(|dx| (dx, dy) != (0, 0) && w.map.is_walkable(x + dx, y + dy)))
            })
            .min_by(|a, b| d(a.pos).total_cmp(&d(b.pos)))
            .map(|e| e.id)
    }

    fn note(&mut self, w: &World, s: String) {
        self.log.push(format!("{:.0}s {s}", w.tick as f32 / aoe_core::types::TICK_RATE));
    }

    /// Once a frame. Done when the Tool Age is reached.
    pub fn tick(&mut self, w: &mut World, out: &mut Cmds) -> Status {
        // Gazelle hunts run on the world itself (`HuntCtl` swaps it in).
        for g in &mut self.gazelles {
            g.tick(w, out);
        }
        let w: &World = w;
        let ended: Vec<String> = self.gazelles.iter().filter(|g| g.hunters().is_empty()).map(|g| format!("gazelle hunt over: {:.0} food, jobs {:?}", g.delivered(), g.ends)).collect();
        for e in ended {
            self.note(w, e);
        }
        self.gazelles.retain(|g| !g.hunters().is_empty());
        let p = w.player(P1);
        if p.age >= Age::Tool && self.tool_at.is_none() {
            self.tool_at = Some(w.tick);
            self.note(w, format!("Tool Age reached, food {:.0}", p.resources.food));
        }
        if self.tool_at.is_some() && !self.bronze_prep {
            return Status::Done;
        }
        if self.tool_at.is_some() && self.bronze_plan(w).is_empty() && self.bronze_done(w) {
            self.bronze_at = Some(w.tick);
            self.note(w, format!("Bronze Age buildings done, food {:.0}", p.resources.food));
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
        if self.clicked_at.is_none() && p.age == Age::Stone && w.can_advance_age(P1).is_ok() {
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
        // House: started while the room left is what the TC trains during a house's
        // build (DAT times), plus one, so the TC never waits for room.
        let st = w.stats_for(P1);
        let lead = (st.get(UnitKind::House).build_time_sec / st.get(UnitKind::Villager).train_time_sec.max(1.0)).ceil() as usize + 1;
        if self.house.is_none() && room <= lead.max(queued) && (vils.len() + queued) < self.target_vils && p.resources.can_afford(w.unit_cost(P1, UnitKind::House)) {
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
                self.note(w, format!("house by {v:?} (room {room}, lead {lead})"));
            }
        }
        if let Some(h) = self.house.as_mut()
            && h.tick(w, out) != Status::Running
        {
            self.house = None;
        }
        // What was seen: gazelles, an elephant.
        for e in w.entities.iter().filter(|e| e.kind == UnitKind::Gazelle && !e.is_dying() && known(w, e.pos)) {
            if !self.seen_gz.iter().any(|g| g.0 == e.id) {
                self.seen_gz.push((e.id, e.pos));
            }
        }
        if self.known_elephant(w).is_some() {
            self.seen_elephant = true;
        }
        // Scouting: until a bush, two herds and an elephant are known, or nothing is left
        // unexplored. The scout is a free villager, else a woodcutter.
        let goal = (self.berries.is_some() || self.known_bush(w).is_some()) && self.herds_seen(w) >= 2 && self.seen_elephant;
        let bush = self.berries.is_some() || self.known_bush(w).is_some();
        if self.scout.is_none() && bush && !goal && !self.explored_all && !vils.is_empty() {
            let free = vils.iter().copied().find(|v| !self.busy().contains(v)).or(self.wood.as_ref().and_then(|h| h.vils.first().copied()));
            if let Some(v) = free {
                if let Some(h) = self.wood.as_mut() {
                    h.remove(v);
                }
                self.scout = Some(Scout::new(v, self.home));
                self.note(w, format!("scout {v:?}"));
            }
        }
        let el_known = self.known_elephant(w).is_some();
        let food_room = self.food_room(w);
        if let Some(s) = self.scout.as_mut() {
            let st = s.tick(w, out);
            if st != Status::Running || goal {
                out.push((P1, Command::Stop { units: vec![s.unit] }));
                self.explored_all |= st == Status::Done;
                self.scout = None;
                let what = if goal { "two herds and an elephant known" } else if st == Status::Done { "nothing left to explore" } else { "scout dead" };
                self.note(w, format!("scout over: {what}"));
            }
        }
        if let Some(s) = self.food_scout.as_mut() {
            let st = s.tick(w, out);
            if st != Status::Running || food_room || el_known {
                self.explored_all |= st == Status::Done;
                out.push((P1, Command::Stop { units: vec![s.unit] }));
                self.food_scout = None;
            }
        }
        // The wood group made before a Granary was planned (no pit of its own): once one
        // is, it builds its pit by its trees.
        let granary_paid = w.entities.iter().any(|e| e.owner == P1 && e.kind == UnitKind::Granary && !e.is_dying());
        let mut pit_cost = w.unit_cost(P1, UnitKind::StoragePit);
        if !granary_paid {
            pit_cost.wood += w.unit_cost(P1, UnitKind::Granary).wood;
        }
        if self.granary_planned(w) && p.resources.can_afford(pit_cost) && !w.entities.iter().any(|e| e.owner == P1 && e.kind == UnitKind::StoragePit && !e.is_dying()) && self.extra.as_ref().is_none_or(|b| b.kind != UnitKind::StoragePit) && self.wood.as_ref().is_some_and(|h| !h.build && !h.no_spot && h.site.is_none() && !h.vils.is_empty()) && let Some(t) = self.pit_tree(w) {
            // The wood is there (the first wood is cut by the TC): the woodcutters go to
            // the trees by the game (`pit_tree`) and build the pit there.
            let vils = self.wood.take().unwrap().vils;
            self.wood = Some(Harvest::new(w, &vils, t, true, None));
            self.note(w, "wood site by the trees".into());
        }
        // After the first pit: a second bush cluster known: its own Granary (first, the
        // user's priority), by woodcutters nearest it, as many as it has bushes.
        if self.pit_up(w).is_some() && let Some(b) = self.second_bush(w) && p.resources.can_afford(w.unit_cost(P1, UnitKind::Granary)) && self.wood.as_ref().is_some_and(|h| !h.vils.is_empty()) {
            let n = Harvest::new(w, &[], b, true, None).sources.len();
            let bp = w.entity(b).map_or(self.home, |e| e.pos);
            let mut pick = self.wood.as_ref().unwrap().vils.clone();
            let dist = |v: &EntityId| w.entity(*v).map_or(f32::INFINITY, |u| u.pos.distance(bp));
            pick.sort_by(|a, b| dist(a).total_cmp(&dist(b)));
            pick.truncate(n);
            if let Some(wd) = self.wood.as_mut() {
                for &v in &pick {
                    wd.remove(v);
                }
            }
            self.berries2 = Some(Harvest::new(w, &pick, b, true, None));
            self.note(w, format!("second Granary at a cluster of {n} by {} woodcutters", pick.len()));
        }
        // Then game farther than `FAR` from every meat drop: a second pit by the forest
        // nearest it (the woodcutters move there and build it), unless a second cluster
        // waits for its Granary, or a pit is being built.
        let pit_building = w.entities.iter().any(|e| e.owner == P1 && e.kind == UnitKind::StoragePit && !e.is_completed() && !e.is_dying()) || self.wood.as_ref().is_some_and(|h| h.build && !h.gathering());
        // The second Granary first: while it is not placed yet, its wood is kept.
        let mut pit2_cost = w.unit_cost(P1, UnitKind::StoragePit);
        if self.berries2.as_ref().is_some_and(|h| h.build && h.tile.is_none()) {
            pit2_cost.wood += w.unit_cost(P1, UnitKind::Granary).wood;
        }
        if self.pit2.is_none() && self.pit_up(w).is_some() && !pit_building && self.second_bush(w).is_none() && p.resources.can_afford(pit2_cost) && self.wood.as_ref().is_some_and(|h| !h.vils.is_empty() && h.gathering()) && let Some(g) = self.far_game(w) && let Some(t) = self.tree_near(w, g) {
            // One woodcutter (the nearest) builds it between the forest and the game; the
            // others go on by the pit near home.
            let tp = w.entity(t).map_or(g, |e| e.pos);
            let mut pick = self.wood.as_ref().unwrap().vils.clone();
            let dist = |v: &EntityId| w.entity(*v).map_or(f32::INFINITY, |u| u.pos.distance(g));
            pick.sort_by(|a, b| dist(a).total_cmp(&dist(b)));
            let v = pick[0];
            self.wood.as_mut().unwrap().remove(v);
            self.pit2 = Some(Build::new(&[v], UnitKind::StoragePit, (tp + g) * 0.5, 12));
            self.note(w, format!("second pit by the game at {:.0},{:.0} by {v:?}", g.x, g.y));
        }
        if let Some(b) = self.pit2.as_mut() {
            match b.tick(w, out) {
                Status::Running => {}
                st => {
                    self.note(w, format!("second pit {st:?}"));
                    self.pit2 = None;
                }
            }
        }
        // After Tool Age: the Bronze Age buildings, one at a time, by one villager (a free
        // one, else the woodcutter nearest home).
        if self.tool_at.is_some() && self.bronze.is_none() && let Some(&kind) = self.bronze_plan(w).first() && p.resources.can_afford(w.unit_cost(P1, kind)) {
            let free = vils.iter().copied().find(|v| !self.busy().contains(v));
            let home = self.home;
            let from_wood = self.wood.as_ref().and_then(|h| h.vils.iter().copied().min_by(|a, b| {
                let d = |v: &EntityId| w.entity(*v).map_or(f32::INFINITY, |u| u.pos.distance(home));
                d(a).total_cmp(&d(b))
            }));
            if let Some(v) = free.or(from_wood) {
                if let Some(h) = self.wood.as_mut() {
                    h.remove(v);
                }
                self.bronze = Some(Build::new(&[v], kind, self.home, 12));
                self.note(w, format!("{kind:?} by {v:?}"));
            }
        }
        if let Some(b) = self.bronze.as_mut() {
            match b.tick(w, out) {
                Status::Running => {}
                st => {
                    let k = b.kind;
                    self.note(w, format!("{k:?} {st:?}"));
                    self.bronze = None;
                }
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
            // Granary first: while none is planned, wood is kept for it (the berries' site).
            let mut cost = w.unit_cost(P1, kind);
            // Kept until the Granary is placed (paid for), not only planned.
            let granary_paid = w.entities.iter().any(|e| e.owner == P1 && e.kind == UnitKind::Granary && !e.is_dying());
            if kind != UnitKind::Granary && !granary_paid {
                let g = w.unit_cost(P1, UnitKind::Granary);
                cost.food += g.food;
                cost.wood += g.wood;
                cost.stone += g.stone;
                cost.gold += g.gold;
            }
            // The pit of a wood group is built by the pit rule above (by the game).
            let pit_rule = kind == UnitKind::StoragePit && self.wood.is_some();
            if p.resources.can_afford(cost) && !pit_rule {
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
                    let near = if kind == UnitKind::StoragePit { self.pit_tree(w).and_then(|t| w.entity(t)).map_or(self.home, |t| t.pos) } else { self.home };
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
        if !need_wood && self.food_room(w) && self.wood.as_ref().is_some_and(|h| h.gathering()) && let Some(h) = self.wood.take() {
            out.push((P1, Command::Stop { units: h.vils.clone() }));
            self.note(w, "wood done".into());
        }
        // Wood needed but nobody on it (all went to food): one food villager goes, once a
        // second.
        if need_wood && self.wood.as_ref().is_none_or(|h| h.vils.is_empty()) && self.food_group() >= 2 && w.tick % aoe_core::types::TICK_RATE as u64 == 0 && vils.len() > self.bushes_left(w) + 1 && let Some(t) = self.wood_anchor(w) && let Some(&v) = self.berries.as_ref().and_then(|h| h.vils.first()) {
            self.berries.as_mut().unwrap().remove(v);
            match self.wood.as_mut() {
                Some(h) => h.add(v),
                None => {
                    // No pit of its own: the pit rule moves the group when the pit is paid for.
                    self.wood = Some(Harvest::new(w, &[v], t, false, None));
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
        // A bush ran out: foragers beyond one per bush left go elsewhere (not one carrying).
        let left = self.bushes_left(w);
        if let Some(h) = self.berries.as_mut() && h.gathering() && h.vils.len() > left.max(1) {
            let extra: Vec<EntityId> = h.vils.iter().copied().filter(|&v| w.entity(v).is_some_and(|e| e.carry_amount <= 0.0)).take(h.vils.len() - left.max(1)).collect();
            for &v in &extra {
                h.remove(v);
            }
            if !extra.is_empty() {
                out.push((P1, Command::Stop { units: extra }));
            }
        }
        // No bush known yet: all free villagers look for one, each in its own sector round
        // home (the circle split evenly, again whenever one more joins); a bush seen: all
        // come back (free, so to the berries).
        self.bush_found |= self.berries.is_some() || self.known_bush(w).is_some();
        let no_bush = !self.bush_found && !self.explored_all;
        if no_bush {
            let busy = self.busy();
            let new: Vec<EntityId> = vils.iter().copied().filter(|v| !busy.contains(v)).collect();
            if !new.is_empty() {
                for v in new {
                    self.bush_scouts.push(Scout::new(v, self.home));
                }
                let n = self.bush_scouts.len() as f32;
                let a0 = (w.map.height as f32 * 0.5 - self.home.y).atan2(w.map.width as f32 * 0.5 - self.home.x);
                for (i, s) in self.bush_scouts.iter_mut().enumerate() {
                    s.set_sector(a0 + i as f32 * std::f32::consts::TAU / n, std::f32::consts::PI / n);
                }
                self.note(w, format!("{} villagers look for bushes", self.bush_scouts.len()));
            }
            let mut gone = Vec::new();
            for (i, s) in self.bush_scouts.iter_mut().enumerate() {
                if s.tick(w, out) != Status::Running {
                    gone.push(i);
                }
            }
            for i in gone.into_iter().rev() {
                self.bush_scouts.remove(i);
            }
        } else if !self.bush_scouts.is_empty() {
            let units: Vec<EntityId> = self.bush_scouts.drain(..).map(|s| s.unit).collect();
            out.push((P1, Command::Stop { units }));
        }
        // Free villagers.
        let busy = self.busy();
        for v in vils.iter().copied().filter(|v| !busy.contains(v)) {
            // Wood only where a tree is known (else food, or scouting).
            let can_wood = self.wood.is_some() || self.nearest_tree(w).is_some();
            // Berries first: no wood while a bush has no forager (or no bush is known yet
            // and the map is not all explored).
            let berry_room = self.berries.as_ref().map_or(self.known_bush(w).is_some(), |h| h.vils.len() < self.bushes_left(w));
            let berries_first = berry_room || (self.berries.is_none() && !self.explored_all);
            let to_wood = !berries_first && need_wood && can_wood && self.wood.as_ref().map_or(0, |h| h.vils.len()) < self.food_group().max(1);
            if to_wood {
                match self.wood.as_mut() {
                    Some(h) => h.add(v),
                    None => {
                        if let Some(t) = self.wood_anchor(w) {
                            // No pit of its own: the pit rule moves the group when the pit is paid for.
                            self.wood = Some(Harvest::new(w, &[v], t, false, None));
                            self.note(w, format!("wood by {v:?}"));
                        }
                    }
                }
                continue;
            }
            // Food: berries while the cluster has a bush per forager; then gazelles (up to
            // a hunt's 4 villagers per herd); then berries again; scouting when nothing known.
            let room_berries = self.berries.as_ref().is_some_and(|h| h.vils.len() < self.bushes_left(w));
            let new_berries = self.berries.is_none() && self.known_bush(w).is_some();
            if !room_berries && !new_berries && let Some(g) = self.gazelles.iter_mut().find(|g| g.hunters().len() < crate::envs::hunt_group::SLOTS && g.has_prey(w)) {
                g.join(w, v);
                continue;
            }
            if !room_berries && !new_berries && let Some(first) = self.known_herd(w) {
                let gap = 2.0 * w.stats_for(aoe_core::PlayerId::GAIA).get(UnitKind::Gazelle).los;
                let h = herd(w, first, gap);
                self.hunted_gz.extend(h.iter().copied());
                self.gazelles.push(GazelleHunt::new(w, &[v], h, self.hunt_way));
                self.note(w, format!("gazelles by {v:?}"));
                continue;
            }
            if room_berries && let Some(h) = self.berries.as_mut() {
                h.add(v);
                continue;
            }
            let left2 = self.berries2.as_ref().map_or(0, |h| h.sources.iter().filter(|&&b| w.entity(b).is_some_and(|b| b.resource_left > 0.0)).count());
            if let Some(h) = self.berries2.as_mut() && h.vils.len() < left2 {
                h.add(v);
                continue;
            }
            if self.berries.is_none() && let Some(b) = self.known_bush(w) {
                let has_granary = w.entities.iter().any(|e| e.owner == P1 && e.kind == UnitKind::Granary && !e.is_dying());
                self.berries = Some(Harvest::new(w, &[v], b, !has_granary, None));
                self.note(w, format!("berries by {v:?}"));
                continue;
            }
            // No food place left: one villager scouts for more (no elephant known either),
            // the rest cut wood (where a tree is known).
            let scouting = self.food_scout.is_some() || self.scout.is_some();
            // (Not while food has room: the stop rule would end it at once, every frame.)
            if !scouting && !self.explored_all && self.known_elephant(w).is_none() && !self.food_room(w) {
                self.food_scout = Some(Scout::new(v, self.home));
                self.note(w, format!("food scout {v:?}"));
            } else if can_wood && !berries_first {
                match self.wood.as_mut() {
                    Some(h) => h.add(v),
                    None => {
                        if let Some(t) = self.wood_anchor(w) {
                            // No pit of its own: the pit rule moves the group when the pit is paid for.
                            self.wood = Some(Harvest::new(w, &[v], t, false, None));
                            self.note(w, format!("wood by {v:?} (no food place)"));
                        }
                    }
                }
            }
        }
        if let Some(h) = self.wood.as_mut()
            && !h.vils.is_empty()
        {
            h.tick(w, out);
        }
        if let Some(h) = self.berries2.as_mut()
            && !h.vils.is_empty()
            && h.tick(w, out) == Status::Done
        {
            self.berries2 = None;
            self.note(w, "second berries done".into());
        }
        if let Some(h) = self.berries.as_mut()
            && !h.vils.is_empty()
            && h.tick(w, out) == Status::Done
        {
            // Cluster empty: the villagers are free again (next cluster, or elephants).
            self.berries = None;
            self.note(w, "berries done".into());
        }
        // The pit up and a herd no one hunts: up to a hunt's 4 villagers from the woodcutters
        // start it (free villagers join it below as they come).
        if self.gazelles.is_empty() && let Some(first) = self.known_herd(w) && self.wood.as_ref().is_some_and(|h| !h.vils.is_empty()) {
            let gap = 2.0 * w.stats_for(aoe_core::PlayerId::GAIA).get(UnitKind::Gazelle).los;
            let h = herd(w, first, gap);
            let gp = w.entity(first).map_or(self.home, |e| e.pos);
            let mut pick = self.wood.as_ref().unwrap().vils.clone();
            let dist = |v: &EntityId| w.entity(*v).map_or(f32::INFINITY, |u| u.pos.distance(gp));
            pick.sort_by(|a, b| dist(a).total_cmp(&dist(b)));
            pick.truncate(crate::envs::hunt_group::SLOTS.min(h.len()));
            if let Some(wd) = self.wood.as_mut() {
                for &v in &pick {
                    wd.remove(v);
                }
            }
            self.hunted_gz.extend(h.iter().copied());
            self.note(w, format!("gazelles by {} woodcutters", pick.len()));
            self.gazelles.push(GazelleHunt::new(w, &pick, h, self.hunt_way));
        }
        // A known elephant: 5 villagers lure it home, free ones first, then woodcutters.
        if self.elephant.is_none() && let Some(e) = self.elephant_to_hunt(w) {
            let mut pick: Vec<EntityId> = vils.iter().copied().filter(|v| !self.busy().contains(v)).collect();
            pick.extend(self.wood.as_ref().map_or(vec![], |h| h.vils.clone()));
            // The 5 nearest the elephant; the nearest lures it.
            let ep = w.entity(e).map_or(self.home, |e| e.pos);
            let dist = |v: &EntityId| w.entity(*v).map_or(f32::INFINITY, |u| u.pos.distance(ep));
            pick.sort_by(|a, b| dist(a).total_cmp(&dist(b)));
            pick.truncate(5);
            if pick.len() == 5 && let Some(h) = ElephantHunt::new(w, e, &pick, Way::Lure) {
                if let Some(wd) = self.wood.as_mut() {
                    for &v in &pick {
                        wd.remove(v);
                    }
                }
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
