//! Line of sight per object and the fog ghosts (`RGE_Static_Object::explore_terrain`,
//! `RGE_Doppleganger_Creator`, `RGE_Doppleganger_Object`, `dpl_obj.cpp`).

use super::*;
use crate::fog::SightArea;

/// `RGE_Doppleganger_Object`: what player `viewer` remembers of an object it stopped
/// seeing. It goes when the viewer (or an ally sharing sight) sees its tile again.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ghost {
    pub viewer: PlayerId,
    /// The object as it was when the ghost was made.
    pub obj: ObservedEntity,
    tile: usize,
    last: u32,
}

/// `RGE_Doppleganger_Creator` entry: the object's tile and its unified value last check.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct DopCheck {
    id: EntityId,
    owner: PlayerId,
    tile: usize,
    last: u32,
}

/// `MASTER_OBJECT_FLARE`.
const MASTER_FLARE: i16 = 112;
/// `MASTER_OBJECT_TOWN_CENTER1`.
const MASTER_TOWN_CENTER: i16 = 109;

/// A flare (`MASTER_OBJECT_FLARE`, hp 0, los 1): it sees `NormalLOS[1]` from its creation;
/// on its first update it dies (footprint sight), on the next it is removed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Flare {
    area: SightArea,
    pos: Vec2,
    age: u8,
}

impl World {
    /// `make_new_object(MASTER_OBJECT_FLARE)` for `player` at `pos`.
    pub(super) fn make_flare(&mut self, player: PlayerId, pos: Vec2) {
        if player.is_gaia() || player.0 as usize >= self.players.len() {
            return;
        }
        let los = self
            .tech
            .get(player.0 as usize)
            .and_then(|t| t.master(MASTER_FLARE))
            .map_or(1.0, |m| m.los) as i32;
        let area = if los > 0 {
            SightArea::Circle { player: player.0, x: pos.x as i32, y: pos.y as i32, r: los.min(16) as u8 }
        } else {
            SightArea::None
        };
        self.fog.explore(area);
        self.flares.push(Flare { area, pos, age: 0 });
    }

    fn update_flares(&mut self) {
        let mut flares = std::mem::take(&mut self.flares);
        flares.retain_mut(|f| {
            f.age += 1;
            match f.age {
                1 => true,
                2 => {
                    // DYING: the circle goes, the footprint rectangle comes.
                    let SightArea::Circle { player, .. } = f.area else { return true };
                    let (rx, ry) = self
                        .tech
                        .get(player as usize)
                        .and_then(|t| t.master(MASTER_FLARE))
                        .map_or((1.0, 1.0), |m| m.collision_size);
                    self.fog.unexplore(f.area);
                    f.area = SightArea::Rect {
                        player,
                        x1: (f.pos.x - rx) as i32,
                        y1: (f.pos.y - ry) as i32,
                        x2: (f.pos.x + rx - 0.01) as i32,
                        y2: (f.pos.y + ry - 0.01) as i32,
                    };
                    self.fog.explore(f.area);
                    true
                }
                _ => {
                    self.fog.unexplore(f.area);
                    false
                }
            }
        });
        self.flares = flares;
    }

    /// `TRIBE_Combat_Object::attack`: a unit with a missile starting an attack on a
    /// player's object gives that player a flare where the attacker stands.
    pub(super) fn attack_flare(&mut self, idx: usize, target: EntityId) {
        let Some(t_owner) = self.entity(target).map(|t| t.owner) else { return };
        if t_owner.is_gaia() {
            return;
        }
        let e = &self.entities[idx];
        let missile = self
            .tech
            .get(e.owner.0 as usize)
            .and_then(|t| t.master(Self::master_id(e)))
            .is_some_and(|m| m.combat_ext.missile_id >= 0);
        if missile {
            let pos = e.pos;
            self.make_flare(t_owner, pos);
        }
    }

    /// The allies part of `TRIBE_Player::random_start`: each ally explores (and at once
    /// unexplores) the player's town center sight, so the area shows explored, and gets a
    /// flare at the player's view location (the town center).
    pub(super) fn reveal_start_to_allies(&mut self) {
        let n = self.players.len();
        for p in 1..n {
            let pid = PlayerId(p as u8);
            let Some(tc) = self
                .entities
                .iter()
                .position(|e| e.owner == pid && Self::master_id(e) == MASTER_TOWN_CENTER)
                .or_else(|| self.entities.iter().position(|e| e.owner == pid))
            else {
                continue;
            };
            let (pos, kind) = (self.entities[tc].pos, self.entities[tc].kind);
            let los = self.stats_for(pid).get(kind).los as i32;
            for i in 1..n {
                let ally = PlayerId(i as u8);
                if i == p || !self.is_ally(pid, ally) {
                    continue;
                }
                if los > 0 {
                    let area = SightArea::Circle { player: i as u8, x: pos.x as i32, y: pos.y as i32, r: los.min(16) as u8 };
                    self.fog.explore(area);
                    self.fog.unexplore(area);
                }
                self.make_flare(ally, pos);
            }
        }
    }

    fn master_flags(&self, idx: usize) -> (u8, u8) {
        self.master_flags_of(&self.entities[idx])
    }

    fn master_flags_of(&self, e: &Entity) -> (u8, u8) {
        self.tech
            .get(e.owner.0 as usize)
            .and_then(|t| t.master(Self::master_id(e)))
            .map_or((0, 0), |m| (m.static_ext.fog_flag, m.static_ext.create_doppleganger_on_death))
    }

    fn tile_cell(&self, pos: Vec2) -> usize {
        let (w, h) = (self.map.width as i32, self.map.height as i32);
        let (x, y) = ((pos.x as i32).clamp(0, w - 1), (pos.y as i32).clamp(0, h - 1));
        (y * w + x) as usize
    }

    /// The sight the object adds now: none for Gaia (its map is unused here) or `los < 1`;
    /// the footprint rectangle for a foundation and for a dying object (`explore_type` 1);
    /// else `NormalLOS[(int) los]` around its tile.
    fn sight_area(&self, idx: usize) -> SightArea {
        let e = &self.entities[idx];
        if e.owner.is_gaia() {
            return SightArea::None;
        }
        let r = self.stats_for(e.owner).get(e.kind).los as i32;
        if r <= 0 {
            return SightArea::None;
        }
        let player = e.owner.0;
        if e.is_dying() || !e.is_completed() {
            let (rx, ry) = self
                .tech
                .get(player as usize)
                .and_then(|t| t.master(Self::master_id(e)))
                .map_or((0.0, 0.0), |m| m.collision_size);
            if rx <= 0.0 || ry <= 0.0 {
                return SightArea::None;
            }
            return SightArea::Rect {
                player,
                x1: (e.pos.x - rx) as i32,
                y1: (e.pos.y - ry) as i32,
                x2: (e.pos.x + rx - 0.01) as i32,
                y2: (e.pos.y + ry - 0.01) as i32,
            };
        }
        SightArea::Circle { player, x: e.pos.x as i32, y: e.pos.y as i32, r: r.min(crate::fog::LOS_MAX_RADIUS) as u8 }
    }

    /// Moves the object's sight to what it should be now (`new_location`,
    /// `set_object_state`, `change_ownership`, a line-of-sight upgrade).
    pub(super) fn sync_sight(&mut self, idx: usize) {
        let want = self.sight_area(idx);
        let have = self.entities[idx].sight;
        if want != have {
            self.fog.unexplore(have);
            self.fog.explore(want);
            self.entities[idx].sight = want;
        }
    }

    /// The object leaves the game (`PENDING_REMOVAL`): its sight goes, a resource with
    /// `create_doppleganger_on_death` 1 leaves a ghost for each player that explored its
    /// tile but does not see it (`remove_visible_resource`), and its ghost check ends.
    pub(super) fn drop_sight(&mut self, idx: usize) {
        let have = std::mem::take(&mut self.entities[idx].sight);
        self.fog.unexplore(have);
        if self.master_flags(idx).1 == 1 {
            self.ghosts_for_unseen(idx);
        }
        let id = self.entities[idx].id;
        self.dop_checks.retain(|c| c.id != id);
    }

    /// `create_doppleganger_when_dying` (a felled tree: `create_doppleganger_on_death` 2):
    /// a ghost for each player that explored the tile but does not see it, and a ghost
    /// check from now on.
    pub(super) fn sight_on_dying(&mut self, idx: usize) {
        if self.master_flags(idx).1 != 2 {
            return;
        }
        self.ghosts_for_unseen(idx);
        self.add_dop_check(idx);
    }

    fn ghosts_for_unseen(&mut self, idx: usize) {
        let pos = self.entities[idx].pos;
        let v = self.fog.unified_at(pos.x as i32, pos.y as i32);
        for p in 1..self.players.len().min(16) {
            if v & (1 << (16 + p)) != 0 && v & (1 << p) == 0 {
                self.make_ghost(PlayerId(p as u8), idx);
            }
        }
    }

    /// `add_doppleganger_check` (every building, from its creation).
    pub(super) fn add_dop_check(&mut self, idx: usize) {
        let e = &self.entities[idx];
        if self.dop_checks.iter().any(|c| c.id == e.id) {
            return;
        }
        let tile = self.tile_cell(e.pos);
        let c = DopCheck { id: e.id, owner: e.owner, tile, last: self.fog.unified_cell(tile) };
        self.dop_checks.push(c);
    }

    fn make_ghost(&mut self, viewer: PlayerId, idx: usize) {
        let tile = self.tile_cell(self.entities[idx].pos);
        let obj = self.observed(&self.entities[idx]);
        self.ghosts.push(Ghost { viewer, obj, tile, last: self.fog.unified_cell(tile) });
    }

    /// Once a step: the mutual masks (`update_mutual_allies`: allies with the Writing
    /// attribute share sight), every object's sight, then `update_dopplegangers`.
    pub(super) fn update_sight(&mut self) {
        let n = self.players.len().min(9);
        for p in 1..n {
            let pid = PlayerId(p as u8);
            let shares = self.tech.get(p).is_some_and(|t| t.attribute(crate::tech::attr::ALLIED_LOS) > 0.0);
            let allies: Vec<usize> = if shares {
                (1..n).filter(|&q| q != p && self.is_ally(pid, PlayerId(q as u8))).collect()
            } else {
                Vec::new()
            };
            self.fog.set_mutual(p, allies.into_iter());
        }
        self.update_flares();
        for idx in 0..self.entities.len() {
            self.sync_sight(idx);
        }
        self.update_ghosts();
    }

    /// `RGE_Doppleganger_Object::update` then `perform_doppleganger_checks`.
    fn update_ghosts(&mut self) {
        let fog = &self.fog;
        self.ghosts.retain_mut(|g| {
            let cur = fog.unified_cell(g.tile);
            if cur == g.last {
                return true;
            }
            g.last = cur;
            !fog.sees_cell(g.viewer, g.tile)
        });
        let mut made = Vec::new();
        let mut gone = None;
        for c in &mut self.dop_checks {
            let cur = self.fog.unified_cell(c.tile);
            if cur == c.last {
                continue;
            }
            match self.id_to_index.get(&c.id) {
                Some(&idx) => {
                    // Players that saw the tile last check and do not now.
                    let mut mask = ((c.last ^ cur) >> 1) & (c.last >> 1) & 0x7fff;
                    let mut p = 1;
                    while mask != 0 {
                        if mask & 1 == 1 && p != c.owner.0 as usize {
                            made.push((PlayerId(p as u8), idx));
                        }
                        p += 1;
                        mask >>= 1;
                    }
                }
                None => gone = Some(c.id),
            }
            c.last = cur;
        }
        if let Some(id) = gone {
            self.dop_checks.retain(|c| c.id != id);
        }
        for (p, idx) in made {
            self.make_ghost(p, idx);
        }
    }

    pub(super) fn observed(&self, e: &Entity) -> ObservedEntity {
        ObservedEntity {
            id: e.id,
            owner: e.owner,
            kind: e.kind,
            pos: e.pos,
            hp: e.hp,
            max_hp: e.max_hp,
            is_completed: e.is_completed(),
            is_idle: e.is_idle(),
            carry_type: e.carry_type,
            carry_amount: e.carry_amount,
            resource_left: e.resource_left,
        }
    }

    /// What `player` sees of tile `(x, y)`: everything when the map is shown all visible.
    pub fn view_state(&self, player: PlayerId, x: i32, y: i32) -> FogState {
        if self.config.reveal_mode == RevealMode::AllVisible {
            FogState::Visible
        } else {
            self.fog.state_at(player, x, y)
        }
    }

    /// Syncs `player`'s tile visibility and last-seen tick buffers without allocating.
    pub fn sync_belief_fog(&self, player: PlayerId, fog: &mut [FogState], last_seen: &mut [u32]) {
        self.fog.write_fog_and_seen(
            player,
            self.config.reveal_mode == RevealMode::AllVisible,
            self.tick as u32,
            fog,
            last_seen,
        );
    }

    /// `RGE_Object_List::draw` for another player's object: drawn on a seen tile; on an
    /// explored one by its master's `fog_flag` — 1 always, 2 while not dying (standing
    /// trees), 4 (stumps) always, 0 and 3 never.
    pub fn shown_to(&self, player: PlayerId, idx: usize) -> bool {
        self.entity_shown_to(player, &self.entities[idx])
    }

    /// Master `fog_flag` for `e` (cached by `Belief` so explored entities need no repeated table lookup).
    #[inline]
    pub fn entity_fog_flag(&self, e: &Entity) -> u8 {
        self.master_flags_of(e).0
    }

    /// `shown_to` for an entity reference.
    pub fn entity_shown_to(&self, player: PlayerId, e: &Entity) -> bool {
        match self.view_state(player, e.pos.x as i32, e.pos.y as i32) {
            FogState::Visible => true,
            FogState::Unexplored => false,
            FogState::Explored => match self.master_flags_of(e).0 {
                1 | 4 => true,
                2 => !e.is_dying() && !e.is_felled,
                _ => false,
            },
        }
    }

    /// The ghosts `player` sees: its own and those of allies it shares sight with, on
    /// tiles it does not see (`fog_flag` 3).
    pub fn ghosts_seen_by(&self, player: PlayerId) -> impl Iterator<Item = &Ghost> {
        let all = self.config.reveal_mode == RevealMode::AllVisible;
        self.ghosts.iter().filter(move |g| {
            !all && self.fog.shares(player, g.viewer)
                && self.fog.state_at(player, g.obj.pos.x as i32, g.obj.pos.y as i32) == FogState::Explored
        })
    }

    /// Whether `player` sees a ghost of object `id`.
    pub fn has_ghost(&self, player: PlayerId, id: EntityId) -> bool {
        self.ghosts_seen_by(player).any(|g| g.obj.id == id)
    }
}
