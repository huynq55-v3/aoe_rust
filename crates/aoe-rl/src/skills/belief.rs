//! Shared per-player fog-of-war belief state (`docs/HIERARCHY_DRAFT.md`).
//!
//! Tracks only information player `P` can observe from the engine:
//! - per-tile [`FogState`] and last-seen visible tick;
//! - `P`'s own units, buildings, economy, and age state;
//! - remembered Gaia trees, mines/bushes, wildlife, enemy buildings (including
//!   `RGE_Doppleganger_Object` ghosts from `World::ghosts_seen_by`), and enemy units.
//!
//! Objects hidden in fog retain their last-seen attributes (position, resource remaining,
//! HP) until the player sees their last-seen tile again (`FogState::Visible`). Stale
//! memories whose last-seen tile is currently `Visible` and empty are forgotten.

use aoe_core::{
    Age, Entity, EntityId, EntityState, FogState, ObservedEntity, PlayerId, ResourceType, Resources,
    UnitKind, World,
};
use glam::Vec2;

/// Sentinel stored in [`Belief`] when a tile has never been [`FogState::Visible`].
pub const NEVER_SEEN: u32 = u32::MAX;

/// What player `P` currently knows or remembers about a non-owned object.
#[derive(Debug, Clone)]
pub struct SeenObject {
    pub id: EntityId,
    pub owner: PlayerId,
    pub kind: UnitKind,
    pub pos: Vec2,
    pub hp: f32,
    pub max_hp: f32,
    pub resource_left: f32,
    pub is_carcass: bool,
    pub is_completed: bool,
    pub is_dying: bool,
    pub shown_now: bool,
    pub visible_now: bool,
    pub is_ghost: bool,
    pub last_seen_tick: u64,
    pub aggro: Option<EntityId>,
    fog_flag: u8,
    stamp: u64,
}

impl SeenObject {
    #[inline]
    pub fn is_live_resource(&self) -> bool {
        !self.is_dying && self.resource_left > 0.0
    }

    #[inline]
    pub fn is_live_wildlife(&self) -> bool {
        self.kind.is_wildlife() && !self.is_dying && !self.is_carcass && self.hp > 0.0
    }
}

/// Snapshot of one of the player's own entities (always up to date).
#[derive(Debug, Clone)]
pub struct OwnEntity {
    pub id: EntityId,
    pub kind: UnitKind,
    pub pos: Vec2,
    pub hp: f32,
    pub max_hp: f32,
    pub is_completed: bool,
    pub is_dying: bool,
    pub building_tile: (i32, i32),
    pub carry_type: Option<ResourceType>,
    pub carry_amount: f32,
    pub carry_from_hunt: bool,
    pub state: EntityState,
    pub train_queue_len: usize,
    /// A gatherer with nothing left nearby, waiting to look again (`act_gath.cpp` state 3:
    /// stands for 10 s at a time): as good as idle.
    pub searching: bool,
}

impl OwnEntity {
    #[inline]
    pub fn is_alive(&self) -> bool {
        !self.is_dying && self.hp > 0.0
    }
}

/// Dense O(1) indexed table of [`SeenObject`]s keyed by `EntityId`.
#[derive(Debug, Clone, Default)]
struct SeenTable {
    items: Vec<SeenObject>,
    by_id: Vec<u32>,
}

impl SeenTable {
    #[inline]
    fn get(&self, id: EntityId) -> Option<&SeenObject> {
        let idx = *self.by_id.get(id.0 as usize)?;
        (idx != u32::MAX).then(|| &self.items[idx as usize])
    }

    #[inline]
    fn ensure_id(&mut self, id: EntityId) {
        let k = id.0 as usize;
        if k >= self.by_id.len() {
            self.by_id.resize(k + 1, u32::MAX);
        }
    }

    fn upsert_from_visible(&mut self, w: &World, e: &Entity, tick: u64, stamp: u64) {
        self.ensure_id(e.id);
        let slot = self.by_id[e.id.0 as usize];
        if slot != u32::MAX {
            let item = &mut self.items[slot as usize];
            item.owner = e.owner;
            item.kind = e.kind;
            item.pos = e.pos;
            item.hp = e.hp;
            item.max_hp = e.max_hp;
            item.resource_left = e.resource_left;
            item.is_carcass = e.is_carcass;
            item.is_completed = e.is_completed();
            item.is_dying = e.is_dying();
            item.aggro = e.wildlife_aggro;
            item.last_seen_tick = tick;
            item.shown_now = true;
            item.visible_now = true;
            item.is_ghost = false;
            item.stamp = stamp;
            return;
        }
        let fog_flag = w.entity_fog_flag(e);
        let idx = self.items.len() as u32;
        self.by_id[e.id.0 as usize] = idx;
        self.items.push(SeenObject {
            id: e.id,
            owner: e.owner,
            kind: e.kind,
            pos: e.pos,
            hp: e.hp,
            max_hp: e.max_hp,
            resource_left: e.resource_left,
            is_carcass: e.is_carcass,
            is_completed: e.is_completed(),
            is_dying: e.is_dying(),
            shown_now: true,
            visible_now: true,
            is_ghost: false,
            last_seen_tick: tick,
            aggro: e.wildlife_aggro,
            fog_flag,
            stamp,
        });
    }

    fn upsert_from_explored(&mut self, w: &World, e: &Entity, tick: u64, stamp: u64) {
        let k = e.id.0 as usize;
        let slot = self.by_id.get(k).copied().unwrap_or(u32::MAX);
        if slot != u32::MAX {
            let item = &mut self.items[slot as usize];
            let shown = match item.fog_flag {
                1 | 4 => true,
                2 => !e.is_dying() && !e.is_felled,
                _ => false,
            };
            if shown {
                item.shown_now = true;
                item.visible_now = false;
                item.is_ghost = false;
                item.stamp = stamp;
            }
            return;
        }
        let fog_flag = w.entity_fog_flag(e);
        let shown = match fog_flag {
            1 | 4 => true,
            2 => !e.is_dying() && !e.is_felled,
            _ => false,
        };
        if !shown {
            return;
        }
        self.ensure_id(e.id);
        let idx = self.items.len() as u32;
        self.by_id[k] = idx;
        self.items.push(SeenObject {
            id: e.id,
            owner: e.owner,
            kind: e.kind,
            pos: e.pos,
            hp: e.hp,
            max_hp: e.max_hp,
            resource_left: e.resource_left,
            is_carcass: e.is_carcass,
            is_completed: e.is_completed(),
            is_dying: e.is_dying(),
            shown_now: true,
            visible_now: false,
            is_ghost: false,
            last_seen_tick: tick,
            aggro: None,
            fog_flag,
            stamp,
        });
    }

    fn upsert_from_ghost(&mut self, g: &ObservedEntity, tick: u64, stamp: u64) {
        self.ensure_id(g.id);
        let slot = self.by_id[g.id.0 as usize];
        if slot != u32::MAX {
            let item = &mut self.items[slot as usize];
            item.owner = g.owner;
            item.kind = g.kind;
            item.pos = g.pos;
            item.hp = g.hp;
            item.max_hp = g.max_hp;
            item.resource_left = g.resource_left;
            item.is_completed = g.is_completed;
            item.is_dying = false;
            item.shown_now = false;
            item.visible_now = false;
            item.is_ghost = true;
            item.aggro = None;
            item.fog_flag = 3;
            item.stamp = stamp;
            return;
        }
        let idx = self.items.len() as u32;
        self.by_id[g.id.0 as usize] = idx;
        self.items.push(SeenObject {
            id: g.id,
            owner: g.owner,
            kind: g.kind,
            pos: g.pos,
            hp: g.hp,
            max_hp: g.max_hp,
            resource_left: g.resource_left,
            is_carcass: false,
            is_completed: g.is_completed,
            is_dying: false,
            shown_now: false,
            visible_now: false,
            is_ghost: true,
            last_seen_tick: tick,
            aggro: None,
            fog_flag: 3,
            stamp,
        });
    }

    fn reconcile_unseen(&mut self, fog: &[FogState], width: usize, height: usize, stamp: u64, mobile: bool) {
        let mut i = 0;
        while i < self.items.len() {
            if self.items[i].stamp == stamp {
                i += 1;
                continue;
            }
            let p = self.items[i].pos;
            let (cx, cy) = (p.x.floor() as i32, p.y.floor() as i32);
            let clear = if mobile {
                all_neighbors_visible(fog, width, height, cx, cy)
            } else {
                fog_at_slice(fog, width, height, cx, cy) == FogState::Visible
            };
            if clear {
                let removed = self.items.swap_remove(i);
                self.by_id[removed.id.0 as usize] = u32::MAX;
                if i < self.items.len() {
                    let moved_id = self.items[i].id.0 as usize;
                    self.by_id[moved_id] = i as u32;
                }
            } else {
                let item = &mut self.items[i];
                item.shown_now = false;
                item.visible_now = false;
                item.is_ghost = false;
                item.aggro = None;
                i += 1;
            }
        }
    }
}

#[inline]
fn fog_at_slice(fog: &[FogState], width: usize, height: usize, x: i32, y: i32) -> FogState {
    if x < 0 || y < 0 || x as usize >= width || y as usize >= height {
        FogState::Unexplored
    } else {
        fog[y as usize * width + x as usize]
    }
}

#[inline]
fn all_neighbors_visible(fog: &[FogState], width: usize, height: usize, x: i32, y: i32) -> bool {
    let (w, h) = (width as i32, height as i32);
    for dy in -1..=1 {
        let ny = y + dy;
        if ny < 0 || ny >= h {
            continue;
        }
        let row = ny as usize * width;
        for dx in -1..=1 {
            let nx = x + dx;
            if nx >= 0 && nx < w && fog[row + nx as usize] != FogState::Visible {
                return false;
            }
        }
    }
    true
}

/// Shared fog-respecting memory map for one player.
#[derive(Debug, Clone)]
pub struct Belief {
    pub player: PlayerId,
    pub tick: u64,
    pub width: usize,
    pub height: usize,
    pub fog: Vec<FogState>,
    last_seen: Vec<u32>,
    pub resources_stock: Resources,
    pub age: Age,
    pub researching_age: Option<Age>,
    pub pop: u16,
    pub pop_cap: u16,
    pub gathered: Resources,
    own: Vec<OwnEntity>,
    own_by_id: Vec<u32>,
    trees: SeenTable,
    resources: SeenTable,
    wildlife: SeenTable,
    enemy_buildings: SeenTable,
    enemy_units: SeenTable,
    seq: u64,
}

impl Belief {
    /// Creates and immediately populates a [`Belief`] from the initial `World`.
    pub fn new(w: &World, player: PlayerId) -> Self {
        let len = w.map.width * w.map.height;
        let mut b = Self {
            player,
            tick: w.tick,
            width: w.map.width,
            height: w.map.height,
            fog: vec![FogState::Unexplored; len],
            last_seen: vec![NEVER_SEEN; len],
            resources_stock: Resources::default(),
            age: Age::Stone,
            researching_age: None,
            pop: 0,
            pop_cap: 0,
            gathered: Resources::default(),
            own: Vec::new(),
            own_by_id: Vec::new(),
            trees: SeenTable::default(),
            resources: SeenTable::default(),
            wildlife: SeenTable::default(),
            enemy_buildings: SeenTable::default(),
            enemy_units: SeenTable::default(),
            seq: 0,
        };
        b.update(w);
        b
    }

    /// Synchronizes belief with what `self.player` can currently see in `w`.
    pub fn update(&mut self, w: &World) {
        debug_assert_eq!(self.width, w.map.width);
        debug_assert_eq!(self.height, w.map.height);
        self.seq += 1;
        self.tick = w.tick;

        let p = w.player(self.player);
        self.resources_stock = p.resources;
        self.age = p.age;
        self.researching_age = p.researching_age;
        self.pop = p.pop;
        self.pop_cap = p.pop_cap;
        self.gathered = p.stats.gathered;

        w.sync_belief_fog(self.player, &mut self.fog, &mut self.last_seen);

        for e in &self.own {
            let k = e.id.0 as usize;
            if k < self.own_by_id.len() {
                self.own_by_id[k] = u32::MAX;
            }
        }
        self.own.clear();

        let stamp = self.seq;
        let tick = w.tick;
        for e in &w.entities {
            if e.owner == self.player {
                let k = e.id.0 as usize;
                if k >= self.own_by_id.len() {
                    self.own_by_id.resize(k + 1, u32::MAX);
                }
                self.own_by_id[k] = self.own.len() as u32;
                self.own.push(OwnEntity {
                    id: e.id,
                    kind: e.kind,
                    pos: e.pos,
                    hp: e.hp,
                    max_hp: e.max_hp,
                    is_completed: e.is_completed(),
                    is_dying: e.is_dying(),
                    building_tile: e.building_tile,
                    carry_type: e.carry_type,
                    carry_amount: e.carry_amount,
                    carry_from_hunt: e.carry_from_hunt,
                    state: e.state.clone(),
                    train_queue_len: e.train_queue.len(),
                    searching: matches!(e.state, EntityState::Gather { .. }) && e.gather_phase == aoe_core::GatherPhase::Searching,
                });
                continue;
            }
            let f = self.fog_at_pos(e.pos);
            if f == FogState::Unexplored {
                continue;
            }
            if f == FogState::Visible {
                if e.kind == UnitKind::Tree {
                    self.trees.upsert_from_visible(w, e, tick, stamp);
                } else if e.kind.is_gaia_resource() {
                    self.resources.upsert_from_visible(w, e, tick, stamp);
                } else if e.kind.is_wildlife() {
                    self.wildlife.upsert_from_visible(w, e, tick, stamp);
                } else if !e.owner.is_gaia() {
                    if e.kind.is_building() {
                        self.enemy_buildings.upsert_from_visible(w, e, tick, stamp);
                    } else {
                        self.enemy_units.upsert_from_visible(w, e, tick, stamp);
                    }
                }
            } else {
                // Explored fog: wildlife & mobile units have fog_flag 0, buildings use doppleganger ghosts.
                if e.kind == UnitKind::Tree {
                    self.trees.upsert_from_explored(w, e, tick, stamp);
                } else if e.kind.is_gaia_resource() {
                    self.resources.upsert_from_explored(w, e, tick, stamp);
                }
            }
        }

        for g in w.ghosts_seen_by(self.player) {
            if g.obj.owner == self.player {
                continue;
            }
            if g.obj.kind == UnitKind::Tree {
                self.trees.upsert_from_ghost(&g.obj, tick, stamp);
            } else if g.obj.kind.is_gaia_resource() {
                self.resources.upsert_from_ghost(&g.obj, tick, stamp);
            } else if !g.obj.owner.is_gaia() && g.obj.kind.is_building() {
                self.enemy_buildings.upsert_from_ghost(&g.obj, tick, stamp);
            }
        }

        self.trees.reconcile_unseen(&self.fog, self.width, self.height, stamp, false);
        self.resources.reconcile_unseen(&self.fog, self.width, self.height, stamp, false);
        self.wildlife.reconcile_unseen(&self.fog, self.width, self.height, stamp, true);
        self.enemy_buildings.reconcile_unseen(&self.fog, self.width, self.height, stamp, false);
        self.enemy_units.reconcile_unseen(&self.fog, self.width, self.height, stamp, true);
    }

    #[inline]
    pub fn in_bounds(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && (x as usize) < self.width && (y as usize) < self.height
    }

    #[inline]
    pub fn fog_at(&self, x: i32, y: i32) -> FogState {
        fog_at_slice(&self.fog, self.width, self.height, x, y)
    }

    #[inline]
    pub fn fog_at_pos(&self, p: Vec2) -> FogState {
        self.fog_at(p.x.floor() as i32, p.y.floor() as i32)
    }

    #[inline]
    pub fn is_explored(&self, x: i32, y: i32) -> bool {
        self.fog_at(x, y) != FogState::Unexplored
    }

    #[inline]
    pub fn is_visible(&self, x: i32, y: i32) -> bool {
        self.fog_at(x, y) == FogState::Visible
    }

    /// Tick when tile `(x, y)` was last [`FogState::Visible`], or `None` if never seen.
    #[inline]
    pub fn last_seen_at(&self, x: i32, y: i32) -> Option<u64> {
        if !self.in_bounds(x, y) {
            return None;
        }
        let t = self.last_seen[y as usize * self.width + x as usize];
        (t != NEVER_SEEN).then_some(t as u64)
    }

    /// Ticks elapsed since tile `(x, y)` was last [`FogState::Visible`], or `None` if never seen.
    #[inline]
    pub fn tile_age(&self, x: i32, y: i32) -> Option<u64> {
        self.last_seen_at(x, y).map(|t| self.tick.saturating_sub(t))
    }

    /// Fraction of map tiles currently [`FogState::Unexplored`] (`0.0..=1.0`).
    pub fn unexplored_fraction(&self) -> f32 {
        if self.fog.is_empty() {
            return 0.0;
        }
        let n = self.fog.iter().filter(|&&f| f == FogState::Unexplored).count();
        n as f32 / self.fog.len() as f32
    }

    #[inline]
    pub fn own_entity(&self, id: EntityId) -> Option<&OwnEntity> {
        let idx = *self.own_by_id.get(id.0 as usize)?;
        (idx != u32::MAX).then(|| &self.own[idx as usize])
    }

    #[inline]
    pub fn own_entities(&self) -> &[OwnEntity] {
        &self.own
    }

    pub fn own_villagers(&self) -> impl Iterator<Item = &OwnEntity> {
        self.own.iter().filter(|e| e.kind == UnitKind::Villager && e.is_alive())
    }

    pub fn own_buildings(&self) -> impl Iterator<Item = &OwnEntity> {
        self.own.iter().filter(|e| e.kind.is_building() && !e.is_dying)
    }

    /// Nearest completed own building that accepts `res` (`from_hunt` applies for meat).
    pub fn own_drop_site(&self, res: ResourceType, from_hunt: bool, near: Vec2) -> Option<EntityId> {
        self.own_buildings()
            .filter(|e| e.is_completed && e.kind.accepts_dropoff(res, from_hunt))
            .min_by(|a, b| a.pos.distance(near).total_cmp(&b.pos.distance(near)))
            .map(|e| e.id)
    }

    #[inline]
    pub fn tree(&self, id: EntityId) -> Option<&SeenObject> {
        self.trees.get(id)
    }

    #[inline]
    pub fn resource(&self, id: EntityId) -> Option<&SeenObject> {
        self.resources.get(id)
    }

    #[inline]
    pub fn wildlife_by_id(&self, id: EntityId) -> Option<&SeenObject> {
        self.wildlife.get(id)
    }

    #[inline]
    pub fn enemy_building(&self, id: EntityId) -> Option<&SeenObject> {
        self.enemy_buildings.get(id)
    }

    #[inline]
    pub fn enemy_unit(&self, id: EntityId) -> Option<&SeenObject> {
        self.enemy_units.get(id)
    }

    /// Looks up any remembered/visible non-owned object by id.
    pub fn object(&self, id: EntityId) -> Option<&SeenObject> {
        self.trees
            .get(id)
            .or_else(|| self.resources.get(id))
            .or_else(|| self.wildlife.get(id))
            .or_else(|| self.enemy_buildings.get(id))
            .or_else(|| self.enemy_units.get(id))
    }

    #[inline]
    pub fn trees(&self) -> &[SeenObject] {
        &self.trees.items
    }

    #[inline]
    pub fn resources(&self) -> &[SeenObject] {
        &self.resources.items
    }

    #[inline]
    pub fn wildlife(&self) -> &[SeenObject] {
        &self.wildlife.items
    }

    #[inline]
    pub fn enemy_buildings(&self) -> &[SeenObject] {
        &self.enemy_buildings.items
    }

    #[inline]
    pub fn enemy_units(&self) -> &[SeenObject] {
        &self.enemy_units.items
    }

    pub fn live_trees(&self) -> impl Iterator<Item = &SeenObject> {
        self.trees.items.iter().filter(|o| o.is_live_resource())
    }

    pub fn live_resources(&self, kind: UnitKind) -> impl Iterator<Item = &SeenObject> {
        self.resources.items.iter().filter(move |o| o.kind == kind && o.is_live_resource())
    }

    pub fn live_wildlife(&self, kind: UnitKind) -> impl Iterator<Item = &SeenObject> {
        self.wildlife.items.iter().filter(move |o| o.kind == kind && o.is_live_wildlife())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envs::hunt::template;
    use crate::skills::P1;
    use aoe_core::Command;
    use aoe_env::scenario::open_tile_near;

    const P2: PlayerId = PlayerId(2);

    #[test]
    fn belief_tracks_fog_and_last_seen_tick() {
        let mut w = template(1, None);
        let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().pos;
        let center = Vec2::new(w.map.width as f32 * 0.5, w.map.height as f32 * 0.5);
        let dir = (center - tc).normalize_or_zero();
        let mut b = Belief::new(&w, P1);

        let p = open_tile_near(&w, tc + dir * 18.0);
        let (tx, ty) = (p.x.floor() as i32, p.y.floor() as i32);
        assert_eq!(b.fog_at(tx, ty), FogState::Unexplored);
        assert_eq!(b.last_seen_at(tx, ty), None);
        assert!(b.unexplored_fraction() > 0.5);

        let vil_id = w.spawn_entity(P1, UnitKind::Villager, p, 0, 1.0, (tx, ty));
        w.step(&[]);
        b.update(&w);
        assert!(b.is_visible(tx, ty), "spawned villager should see tile ({tx}, {ty})");
        let saw_tick = w.tick;
        assert_eq!(b.tile_age(tx, ty), Some(0));

        let away = open_tile_near(&w, tc + dir * 4.0);
        w.step(&[(P1, Command::Move { units: vec![vil_id], target: away })]);
        let mut explored_again = false;
        for _ in 0..30 * 30 {
            w.step(&[]);
            b.update(&w);
            if b.fog_at(tx, ty) == FogState::Explored {
                explored_again = true;
                let ls = b.last_seen_at(tx, ty).unwrap();
                assert!(ls >= saw_tick);
                assert_eq!(b.tile_age(tx, ty), Some(w.tick - ls));
                break;
            }
        }
        assert!(explored_again, "tile should fall back to Explored fog once villager walks away");
    }

    #[test]
    fn belief_remembers_wildlife_in_fog_and_forgets_when_tile_reseen_empty() {
        let mut w = template(1, None);
        let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().pos;
        let center = Vec2::new(w.map.width as f32 * 0.5, w.map.height as f32 * 0.5);
        let dir = (center - tc).normalize_or_zero();

        let p_obs = open_tile_near(&w, tc + dir * 20.0);
        let vil_id = w.spawn_entity(P1, UnitKind::Villager, p_obs, 0, 1.0, (p_obs.x as i32, p_obs.y as i32));
        let gz_pos = open_tile_near(&w, p_obs + Vec2::new(1.5, 0.0));
        let gz_id = w.spawn_entity(PlayerId::GAIA, UnitKind::Gazelle, gz_pos, 0, 1.0, (gz_pos.x as i32, gz_pos.y as i32));
        w.step(&[]);
        let mut b = Belief::new(&w, P1);
        let seen = b.wildlife_by_id(gz_id).expect("visible gazelle must be in belief");
        assert!(seen.visible_now);
        let initial_gz_pos = seen.pos;

        // Retreat back toward TC so gz_pos becomes Explored fog; move the gazelle far away in fog.
        let away = open_tile_near(&w, tc + dir * 4.0);
        w.step(&[(P1, Command::Move { units: vec![vil_id], target: away })]);
        for _ in 0..30 * 30 {
            w.step(&[]);
            b.update(&w);
            if b.fog_at_pos(initial_gz_pos) == FogState::Explored {
                break;
            }
        }
        assert_eq!(b.fog_at_pos(initial_gz_pos), FogState::Explored);
        let hidden_dest = open_tile_near(&w, p_obs + dir * 14.0);
        w.entities.iter_mut().find(|e| e.id == gz_id).unwrap().pos = hidden_dest;
        w.step(&[]);
        b.update(&w);

        let mem_pos = {
            let mem = b.wildlife_by_id(gz_id).expect("gazelle moved in fog must stay remembered at stale pos");
            assert!(!mem.visible_now);
            assert!(!mem.shown_now);
            assert!(mem.pos.distance(hidden_dest) > 4.0, "memory should retain old pos, not cheat hidden_dest");
            mem.pos
        };

        // Walk back to old mem_pos: 3x3 neighborhood becomes Visible and empty -> stale memory is forgotten!
        w.step(&[(P1, Command::Move { units: vec![vil_id], target: mem_pos })]);
        for _ in 0..30 * 30 {
            w.step(&[]);
            b.update(&w);
            if b.wildlife_by_id(gz_id).is_none() {
                break;
            }
        }
        assert_eq!(b.fog_at_pos(mem_pos), FogState::Visible);
        assert!(b.wildlife_by_id(gz_id).is_none(), "stale wildlife memory should clear when its old tile neighborhood is Visible");
    }

    #[test]
    fn belief_keeps_wildlife_memory_when_it_steps_across_los_edge() {
        let mut w = template(1, None);
        let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().pos;
        let center = Vec2::new(w.map.width as f32 * 0.5, w.map.height as f32 * 0.5);
        let dir = (center - tc).normalize_or_zero();

        let scout_pos = open_tile_near(&w, tc + dir * 20.0);
        let scout_id = w.spawn_entity(P1, UnitKind::Villager, scout_pos, 0, 1.0, (scout_pos.x as i32, scout_pos.y as i32));
        w.step(&[]);

        // Find a tile just inside the stationary scout's LOS that has a neighbor outside LOS (Explored/Unexplored).
        let mut edge_tile = None;
        let mut outside_tile = None;
        'search: for dy in -5..=5 {
            for dx in -5..=5 {
                let x = scout_pos.x.floor() as i32 + dx;
                let y = scout_pos.y.floor() as i32 + dy;
                if w.view_state(P1, x, y) != FogState::Visible || !w.map.is_walkable(x, y) {
                    continue;
                }
                for (ox, oy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let (nx, ny) = (x + ox, y + oy);
                    if w.map.is_walkable(nx, ny) && w.view_state(P1, nx, ny) != FogState::Visible {
                        edge_tile = Some((x, y));
                        outside_tile = Some((nx, ny));
                        break 'search;
                    }
                }
            }
        }
        let (ex, ey) = edge_tile.expect("should find LOS boundary tile around stationary villager");
        let (ox, oy) = outside_tile.unwrap();
        let gz_id = w.spawn_entity(
            PlayerId::GAIA,
            UnitKind::Gazelle,
            Vec2::new(ex as f32 + 0.5, ey as f32 + 0.5),
            0,
            1.0,
            (ex, ey),
        );
        let mut b = Belief::new(&w, P1);
        assert!(b.wildlife_by_id(gz_id).is_some_and(|o| o.visible_now));

        // Gazelle steps 1 tile across the LOS edge while scout stays stationary.
        w.entities.iter_mut().find(|e| e.id == gz_id).unwrap().pos = Vec2::new(ox as f32 + 0.5, oy as f32 + 0.5);
        b.update(&w);
        let mem = b.wildlife_by_id(gz_id).expect("gazelle stepping across LOS edge must stay remembered");
        assert!(!mem.visible_now);
        assert_eq!(b.fog_at(ex, ey), FogState::Visible);

        // Advance scout to edge_tile so the full 3x3 neighborhood is Visible; push gazelle into deep fog.
        let deep = open_tile_near(&w, scout_pos + dir * 18.0);
        w.entities.iter_mut().find(|e| e.id == gz_id).unwrap().pos = deep;
        w.step(&[(P1, Command::Move { units: vec![scout_id], target: Vec2::new(ex as f32 + 0.5, ey as f32 + 0.5) })]);
        for _ in 0..30 * 15 {
            w.step(&[]);
            b.update(&w);
            if b.wildlife_by_id(gz_id).is_none() {
                break;
            }
        }
        assert!(b.wildlife_by_id(gz_id).is_none(), "once scout clears 3x3 neighborhood of last-seen pos, memory should clear");
    }

    #[test]
    fn belief_tracks_enemy_building_ghost_and_clears_when_destroyed() {
        let mut w = template(1, None);
        let mut b = Belief::new(&w, P1);
        let enemy_tc = w.entities.iter().find(|e| e.owner == P2 && e.kind == UnitKind::TownCenter).unwrap();
        let (e_id, e_pos) = (enemy_tc.id, enemy_tc.pos);
        assert!(b.enemy_building(e_id).is_none(), "unexplored enemy TC must be unknown");

        let center = Vec2::new(w.map.width as f32 * 0.5, w.map.height as f32 * 0.5);
        let dir = (center - e_pos).normalize_or_zero();
        let view_pt = open_tile_near(&w, e_pos + dir * 3.0);
        let scout_id = w.spawn_entity(P1, UnitKind::Villager, view_pt, 0, 1.0, (view_pt.x as i32, view_pt.y as i32));
        w.step(&[]);
        b.update(&w);
        let seen = b.enemy_building(e_id).expect("scout should see enemy TC");
        assert!(seen.visible_now);
        assert!(!seen.is_ghost);

        // Walk away so enemy TC enters Explored fog -> tracked via doppleganger ghost!
        let away = open_tile_near(&w, e_pos + dir * 14.0);
        w.step(&[(P1, Command::Move { units: vec![scout_id], target: away })]);
        for _ in 0..30 * 30 {
            w.step(&[]);
            b.update(&w);
            if b.fog_at_pos(e_pos) == FogState::Explored {
                break;
            }
        }
        assert_eq!(b.fog_at_pos(e_pos), FogState::Explored);
        let ghost = b.enemy_building(e_id).expect("enemy TC must persist as doppleganger ghost in fog");
        assert!(!ghost.visible_now);
        assert!(!ghost.shown_now);
        assert!(ghost.is_ghost);

        // Destroy enemy TC while in fog: ghost still stays remembered until we scout again.
        w.retain_entities(|e| e.id != e_id);
        w.step(&[]);
        b.update(&w);
        assert!(b.enemy_building(e_id).is_some(), "ghost must remain until its tile is re-seen");

        // Scout returns and sees the tile is empty -> memory cleared.
        w.step(&[(P1, Command::Move { units: vec![scout_id], target: view_pt })]);
        for _ in 0..30 * 30 {
            w.step(&[]);
            b.update(&w);
            if b.fog_at_pos(e_pos) == FogState::Visible {
                break;
            }
        }
        assert_eq!(b.fog_at_pos(e_pos), FogState::Visible);
        assert!(b.enemy_building(e_id).is_none(), "destroyed enemy building must vanish from belief once re-seen");
    }
}
