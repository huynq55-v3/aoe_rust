//! Line of sight (`RGE_Visible_Map`, `RGE_Unified_Visible_Map`, `visible.cpp`).
//!
//! Each player keeps a count of the objects that see each tile (`map_offsets`): `0xFF`
//! unexplored, `0` explored and unseen, `n` seen by `n` objects. An object adds its sight
//! when it enters a tile and removes it when it leaves (`explore_terrain` /
//! `unexplore_terrain`), so a tile is seen exactly while some object's shape covers it.
//! The unified map holds, per tile, bit `p` while player `p` sees it and bit `16 + p` once
//! it has explored it; a player's view is that map under its mutual masks (own bits, plus
//! its allies' with allied line of sight).

use crate::config::RevealMode;
use crate::types::PlayerId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum FogState {
    Unexplored = 0,
    Explored = 1,
    Visible = 2,
}

/// `RGE_VIS_UNEXPLORED`.
const UNEXPLORED: u8 = 0xFF;
/// `RGE_VIS_MAX_VIEWERS`.
const MAX_VIEWERS: u8 = 0xF9;
/// `RGE_LOS_MAX_RADIUS`.
pub const LOS_MAX_RADIUS: i32 = 16;

/// `NormalLOS[radius]`: rows `(dy, dx1, dx2)` of the circle-like sight shape.
pub const NORMAL_LOS: [&[(i8, i8, i8)]; 17] = [
    &[(0, 0, 0)],
    &[(-1, -1, 1), (0, -1, 1), (1, -1, 1)],
    &[(-2, -1, 1), (-1, -2, 2), (0, -2, 2), (1, -2, 2), (2, -1, 1)],
    &[(-3, -1, 1), (-2, -2, 2), (-1, -3, 3), (0, -3, 3), (1, -3, 3), (2, -2, 2), (3, -1, 1)],
    &[(-4, -1, 1), (-3, -3, 3), (-2, -3, 3), (-1, -4, 4), (0, -4, 4), (1, -4, 4), (2, -3, 3), (3, -3, 3), (4, -1, 1)],
    &[(-5, -2, 2), (-4, -3, 3), (-3, -4, 4), (-2, -5, 5), (-1, -5, 5), (0, -5, 5), (1, -5, 5), (2, -5, 5), (3, -4, 4), (4, -3, 3), (5, -2, 2)],
    &[(-6, -2, 2), (-5, -4, 4), (-4, -5, 5), (-3, -5, 5), (-2, -6, 6), (-1, -6, 6), (0, -6, 6), (1, -6, 6), (2, -6, 6), (3, -5, 5), (4, -5, 5), (5, -4, 4), (6, -2, 2)],
    &[(-7, -2, 2), (-6, -4, 4), (-5, -5, 5), (-4, -6, 6), (-3, -6, 6), (-2, -7, 7), (-1, -7, 7), (0, -7, 7), (1, -7, 7), (2, -7, 7), (3, -6, 6), (4, -6, 6), (5, -5, 5), (6, -4, 4), (7, -2, 2)],
    &[(-8, -2, 2), (-7, -4, 4), (-6, -5, 5), (-5, -6, 6), (-4, -7, 7), (-3, -7, 7), (-2, -8, 8), (-1, -8, 8), (0, -8, 8), (1, -8, 8), (2, -8, 8), (3, -7, 7), (4, -7, 7), (5, -6, 6), (6, -5, 5), (7, -4, 4), (8, -2, 2)],
    &[(-9, -2, 2), (-8, -5, 5), (-7, -6, 6), (-6, -7, 7), (-5, -8, 8), (-4, -8, 8), (-3, -8, 8), (-2, -9, 9), (-1, -9, 9), (0, -9, 9), (1, -9, 9), (2, -9, 9), (3, -8, 8), (4, -8, 8), (5, -8, 8), (6, -7, 7), (7, -6, 6), (8, -5, 5), (9, -2, 2)],
    &[(-10, -3, 3), (-9, -5, 5), (-8, -6, 6), (-7, -7, 7), (-6, -8, 8), (-5, -9, 9), (-4, -9, 9), (-3, -10, 10), (-2, -10, 10), (-1, -10, 10), (0, -10, 10), (1, -10, 10), (2, -10, 10), (3, -10, 10), (4, -9, 9), (5, -9, 9), (6, -8, 8), (7, -7, 7), (8, -6, 6), (9, -5, 5), (10, -3, 3)],
    &[(-11, -3, 3), (-10, -5, 5), (-9, -7, 7), (-8, -8, 8), (-7, -9, 9), (-6, -9, 9), (-5, -10, 10), (-4, -10, 10), (-3, -11, 11), (-2, -11, 11), (-1, -11, 11), (0, -11, 11), (1, -11, 11), (2, -11, 11), (3, -11, 11), (4, -10, 10), (5, -10, 10), (6, -9, 9), (7, -9, 9), (8, -8, 8), (9, -7, 7), (10, -5, 5), (11, -3, 3)],
    &[(-12, -3, 3), (-11, -5, 5), (-10, -7, 7), (-9, -8, 8), (-8, -9, 9), (-7, -10, 10), (-6, -10, 10), (-5, -11, 11), (-4, -11, 11), (-3, -12, 12), (-2, -12, 12), (-1, -12, 12), (0, -12, 12), (1, -12, 12), (2, -12, 12), (3, -12, 12), (4, -11, 11), (5, -11, 11), (6, -10, 10), (7, -10, 10), (8, -9, 9), (9, -8, 8), (10, -7, 7), (11, -5, 5), (12, -3, 3)],
    &[(-13, -3, 3), (-12, -6, 6), (-11, -7, 7), (-10, -8, 8), (-9, -9, 9), (-8, -10, 10), (-7, -11, 11), (-6, -12, 12), (-5, -12, 12), (-4, -12, 12), (-3, -13, 13), (-2, -13, 13), (-1, -13, 13), (0, -13, 13), (1, -13, 13), (2, -13, 13), (3, -13, 13), (4, -12, 12), (5, -12, 12), (6, -12, 12), (7, -11, 11), (8, -10, 10), (9, -9, 9), (10, -8, 8), (11, -7, 7), (12, -6, 6), (13, -3, 3)],
    &[(-14, -3, 3), (-13, -6, 6), (-12, -8, 8), (-11, -9, 9), (-10, -10, 10), (-9, -11, 11), (-8, -12, 12), (-7, -12, 12), (-6, -13, 13), (-5, -13, 13), (-4, -13, 13), (-3, -14, 14), (-2, -14, 14), (-1, -14, 14), (0, -14, 14), (1, -14, 14), (2, -14, 14), (3, -14, 14), (4, -13, 13), (5, -13, 13), (6, -13, 13), (7, -12, 12), (8, -12, 12), (9, -11, 11), (10, -10, 10), (11, -9, 9), (12, -8, 8), (13, -6, 6), (14, -3, 3)],
    &[(-15, -3, 3), (-14, -6, 6), (-13, -8, 8), (-12, -9, 9), (-11, -10, 10), (-10, -11, 11), (-9, -12, 12), (-8, -13, 13), (-7, -13, 13), (-6, -14, 14), (-5, -14, 14), (-4, -14, 14), (-3, -15, 15), (-2, -15, 15), (-1, -15, 15), (0, -15, 15), (1, -15, 15), (2, -15, 15), (3, -15, 15), (4, -14, 14), (5, -14, 14), (6, -14, 14), (7, -13, 13), (8, -13, 13), (9, -12, 12), (10, -11, 11), (11, -10, 10), (12, -9, 9), (13, -8, 8), (14, -6, 6), (15, -3, 3)],
    &[(-16, -3, 3), (-15, -6, 6), (-14, -8, 8), (-13, -10, 10), (-12, -11, 11), (-11, -12, 12), (-10, -13, 13), (-9, -13, 13), (-8, -14, 14), (-7, -14, 14), (-6, -15, 15), (-5, -15, 15), (-4, -15, 15), (-3, -16, 16), (-2, -16, 16), (-1, -16, 16), (0, -16, 16), (1, -16, 16), (2, -16, 16), (3, -16, 16), (4, -15, 15), (5, -15, 15), (6, -15, 15), (7, -14, 14), (8, -14, 14), (9, -13, 13), (10, -13, 13), (11, -12, 12), (12, -11, 11), (13, -10, 10), (14, -8, 8), (15, -6, 6), (16, -3, 3)],
];

/// The sight an object has added to its player's map, kept so that exactly the same shape
/// is removed later (`explore_terrain` type 0, or `explore_terrain_sq` for type 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SightArea {
    #[default]
    None,
    /// `NormalLOS[r]` around tile `(x, y)`.
    Circle { player: u8, x: i32, y: i32, r: u8 },
    /// The tiles `x1..=x2`, `y1..=y2`.
    Rect { player: u8, x1: i32, y1: i32, x2: i32, y2: i32 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FogOfWar {
    pub width: usize,
    pub height: usize,
    /// `RGE_Visible_Map::map_offsets` per player id.
    counts: Vec<Vec<u8>>,
    /// `unified_map_offsets`.
    unified: Vec<u32>,
    /// `mutualVisibleMask` / `mutualExploredMask` per player id.
    vis_mask: Vec<u32>,
    exp_mask: Vec<u32>,
}

impl FogOfWar {
    /// A map nobody has explored; `Explored` and `AllVisible` start explored for everyone
    /// (`explore_all`).
    pub fn new(width: usize, height: usize, num_players: usize, mode: RevealMode) -> Self {
        let len = width * height;
        let total = num_players.clamp(1, 8) + 1;
        let mut f = Self {
            width,
            height,
            counts: vec![vec![UNEXPLORED; len]; total],
            unified: vec![0; len],
            vis_mask: (0..total).map(|p| 1 << p).collect(),
            exp_mask: (0..total).map(|p| 1 << (16 + p)).collect(),
        };
        if mode != RevealMode::Normal {
            let all: u32 = (0..total).map(|p| 1u32 << (16 + p)).fold(0, |a, b| a | b);
            for p in 0..total {
                f.counts[p].iter_mut().for_each(|c| *c = 0);
            }
            f.unified.iter_mut().for_each(|u| *u = all);
        }
        f
    }

    fn players(&self) -> usize {
        self.counts.len()
    }

    /// `RGE_Game_World::update_mutual_allies`: player `p` also sees what each of `allies`
    /// sees.
    pub fn set_mutual(&mut self, p: usize, allies: impl Iterator<Item = usize>) {
        if p >= self.players() {
            return;
        }
        let (mut v, mut e) = (1u32 << p, 1u32 << (16 + p));
        for q in allies {
            if q < self.players() && q != p {
                v |= 1 << q;
                e |= 1 << (16 + q);
            }
        }
        self.vis_mask[p] = v;
        self.exp_mask[p] = e;
    }

    fn cell(&self, x: i32, y: i32) -> Option<usize> {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return None;
        }
        Some(y as usize * self.width + x as usize)
    }

    /// The unified map value of tile `(x, y)` (0 off the map).
    pub fn unified_at(&self, x: i32, y: i32) -> u32 {
        self.cell(x, y).map_or(0, |i| self.unified[i])
    }

    /// The unified map value of cell `i`.
    pub fn unified_cell(&self, i: usize) -> u32 {
        self.unified.get(i).copied().unwrap_or(0)
    }

    /// The players that see `(x, y)` themselves (low bits of the unified map).
    pub fn seen_bits(&self, x: i32, y: i32) -> u16 {
        self.unified_at(x, y) as u16
    }

    /// `RGE_Visible_Map::get_visible` for player `p`, with its mutual masks.
    pub fn state_at(&self, player: PlayerId, x: i32, y: i32) -> FogState {
        let Some(i) = self.cell(x, y) else { return FogState::Unexplored };
        self.state_cell(player, i)
    }

    fn state_cell(&self, player: PlayerId, i: usize) -> FogState {
        let p = (player.0 as usize).min(self.players() - 1);
        let u = self.unified[i];
        if u & self.vis_mask[p] != 0 {
            FogState::Visible
        } else if u & self.exp_mask[p] != 0 {
            FogState::Explored
        } else {
            FogState::Unexplored
        }
    }

    /// Player `p`'s view of every tile, row by row.
    pub fn grid(&self, player: PlayerId) -> Vec<FogState> {
        let p = (player.0 as usize).min(self.players() - 1);
        let (v, e) = (self.vis_mask[p], self.exp_mask[p]);
        self.unified
            .iter()
            .map(|&u| {
                if u & v != 0 {
                    FogState::Visible
                } else if u & e != 0 {
                    FogState::Explored
                } else {
                    FogState::Unexplored
                }
            })
            .collect()
    }

    /// Writes `player`'s current fog state into `fog` and stamps `tick` into `last_seen`
    /// for every currently visible tile (zero-allocation steady state for `Belief`).
    pub fn write_fog_and_seen(&self, player: PlayerId, all_visible: bool, tick: u32, fog: &mut [FogState], last_seen: &mut [u32]) {
        debug_assert_eq!(fog.len(), self.unified.len());
        debug_assert_eq!(last_seen.len(), self.unified.len());
        if all_visible {
            fog.fill(FogState::Visible);
            last_seen.fill(tick);
            return;
        }
        let p = (player.0 as usize).min(self.players() - 1);
        let (vis, exp) = (self.vis_mask[p], self.exp_mask[p]);
        for ((&u, f), ls) in self.unified.iter().zip(fog.iter_mut()).zip(last_seen.iter_mut()) {
            if u & vis != 0 {
                *f = FogState::Visible;
                *ls = tick;
            } else if u & exp != 0 {
                *f = FogState::Explored;
            } else {
                *f = FogState::Unexplored;
            }
        }
    }

    fn explore_cell(&mut self, p: usize, i: usize) {
        let mut v = self.counts[p][i].wrapping_add(1);
        if v == 0 {
            self.unified[i] |= 1 << (16 + p);
            v = 1;
        }
        if v == 1 {
            self.unified[i] |= 1 << p;
        }
        if v == MAX_VIEWERS + 1 {
            v = MAX_VIEWERS;
        }
        self.counts[p][i] = v;
    }

    fn unexplore_cell(&mut self, p: usize, i: usize) {
        let mut v = self.counts[p][i].wrapping_sub(1);
        if v == 0xFF {
            v = 0;
        }
        if v == 0 {
            self.unified[i] &= !(1 << p);
        }
        self.counts[p][i] = v;
    }

    /// Visits the tiles of `area` (clipped to the map).
    fn for_area(&mut self, area: SightArea, mut f: impl FnMut(&mut Self, usize, usize)) {
        let (w, h) = (self.width as i32, self.height as i32);
        match area {
            SightArea::None => {}
            SightArea::Circle { player, x, y, r } => {
                let p = player as usize;
                if p >= self.players() {
                    return;
                }
                for &(dy, dx1, dx2) in NORMAL_LOS[(r as usize).min(16)] {
                    let ty = y + dy as i32;
                    if ty < 0 || ty >= h {
                        continue;
                    }
                    let (x1, x2) = ((x + dx1 as i32).max(0), (x + dx2 as i32).min(w - 1));
                    for tx in x1..=x2 {
                        f(self, p, (ty * w + tx) as usize);
                    }
                }
            }
            SightArea::Rect { player, x1, y1, x2, y2 } => {
                let p = player as usize;
                if p >= self.players() || x1 >= w || x2 < 0 || y1 >= h || y2 < 0 {
                    return;
                }
                for ty in y1.max(0)..=y2.min(h - 1) {
                    for tx in x1.max(0)..=x2.min(w - 1) {
                        f(self, p, (ty * w + tx) as usize);
                    }
                }
            }
        }
    }

    /// `explore_terrain` / `explore_terrain_sq`: one more viewer on each tile of `area`.
    pub fn explore(&mut self, area: SightArea) {
        self.for_area(area, |f, p, i| f.explore_cell(p, i));
    }

    /// `unexplore_terrain` / `unexplore_terrain_sq`: one viewer fewer; tiles stay explored.
    pub fn unexplore(&mut self, area: SightArea) {
        self.for_area(area, |f, p, i| f.unexplore_cell(p, i));
    }
}

impl FogOfWar {
    /// Player `p` sees cell `i` (with its mutual mask).
    pub fn sees_cell(&self, player: PlayerId, i: usize) -> bool {
        let p = (player.0 as usize).min(self.players() - 1);
        self.unified_cell(i) & self.vis_mask[p] != 0
    }

    /// Player `p` shares the sight of player `q` (itself, or an ally with allied sight).
    pub fn shares(&self, p: PlayerId, q: PlayerId) -> bool {
        let pi = (p.0 as usize).min(self.players() - 1);
        self.vis_mask[pi] & (1 << q.0) != 0
    }
}
