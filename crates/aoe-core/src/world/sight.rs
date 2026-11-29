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

impl World {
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

    /// `RGE_Object_List::draw` for another player's object: drawn on a seen tile; on an
    /// explored one by its master's `fog_flag` — 1 always, 2 while not dying (standing
    /// trees), 4 (stumps) always, 0 and 3 never.
    pub fn shown_to(&self, player: PlayerId, idx: usize) -> bool {
        self.entity_shown_to(player, &self.entities[idx])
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
