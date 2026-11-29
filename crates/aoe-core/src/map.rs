use crate::config::{GameConfig, MapType};
use crate::types::{PlayerId, UnitKind};
use glam::Vec2;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use crate::sim::MsvcRand;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TerrainKind {
    Grass,
    Desert,
    Water,
    DeepWater,
    /// DAT terrain 4: walkable ford, drawn with the water tiles (`terrain_to_draw` 1).
    Shallows,
}

impl TerrainKind {
    pub fn dat_terrain_id(self) -> u16 {
        match self {
            TerrainKind::Grass => 0,
            TerrainKind::Water => 1,
            TerrainKind::Desert => 6,
            TerrainKind::DeepWater => 22,
            TerrainKind::Shallows => 1,
        }
    }

    pub fn slp_id(self) -> u32 {
        match self {
            TerrainKind::Grass => 15001,
            TerrainKind::Desert => 15000,
            TerrainKind::Water => 15002,
            TerrainKind::DeepWater => 15003,
            TerrainKind::Shallows => 15002,
        }
    }

    pub fn is_water(self) -> bool {
        matches!(self, TerrainKind::Water | TerrainKind::DeepWater)
    }

    pub fn minimap_rgb(self) -> [u8; 3] {
        match self {
            TerrainKind::Grass => [74, 128, 46],
            TerrainKind::Desert => [186, 152, 92],
            TerrainKind::Water => [38, 92, 168],
            TerrainKind::DeepWater => [22, 60, 128],
            TerrainKind::Shallows => [88, 138, 190],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TileMap {
    pub width: usize,
    pub height: usize,
    pub terrain: Vec<TerrainKind>,
    pub tile_variant: Vec<u8>,
    /// Per-vertex elevation `(width + 1) * (height + 1)` (RMM tile heights reach 4+).
    pub vertex_elev: Vec<u8>,
    /// Tiles impassable to mobile units (water, trees, mines, non-farm buildings).
    pub blocked: Vec<bool>,
    /// Tiles covered by any building footprint (including walkable farms).
    pub building_occupied: Vec<bool>,
    /// DAT terrain id per tile (`RGE_Tile::terrain_type`); empty means "derive from
    /// `terrain`" (maps saved before this field existed).
    #[serde(default)]
    pub dat_terrain: Vec<u8>,
    /// `RGE_Tile::height` (the generator's tile heights; the vertex model above is
    /// drawn from them). Empty: derived from the vertices.
    #[serde(default)]
    pub tile_height: Vec<u8>,
    /// `RGE_Tile::tile_type` (`RGE_Map::get_tile_type` over `tile_height`).
    #[serde(default)]
    pub tile_type: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct SpawnSpec {
    pub owner: PlayerId,
    pub kind: UnitKind,
    pub pos: Vec2,
    pub variant: u8,
}

impl TerrainKind {
    /// Simulation/drawing class of a DAT terrain id (`terrain_to_draw` for the ones without
    /// their own tiles: forests draw as grass or desert, beach as desert, shallows as water).
    pub fn from_dat_terrain(id: u8) -> Self {
        match id {
            2 | 6 | 13 | 14 => TerrainKind::Desert,
            1 | 3 | 15 => TerrainKind::Water,
            22 => TerrainKind::DeepWater,
            4 => TerrainKind::Shallows,
            _ => TerrainKind::Grass,
        }
    }
}

impl TileMap {
    pub fn new(width: usize, height: usize) -> Self {
        let len = width * height;
        let vlen = (width + 1) * (height + 1);
        Self {
            width,
            height,
            terrain: vec![TerrainKind::Grass; len],
            tile_variant: vec![0; len],
            vertex_elev: vec![0; vlen],
            blocked: vec![false; len],
            building_occupied: vec![false; len],
            dat_terrain: Vec::new(),
            tile_height: Vec::new(),
            tile_type: Vec::new(),
        }
    }

    /// `RGE_Tile::height` of a tile (0 off the map).
    pub fn tile_h(&self, x: i32, y: i32) -> u8 {
        match self.idx(x, y) {
            Some(i) if i < self.tile_height.len() => self.tile_height[i],
            Some(_) => self.tile_slope_info(x, y).0,
            None => 0,
        }
    }

    /// `RGE_Map::get_tile_type`: the slope shape of a tile from its eight neighbours'
    /// heights.
    pub fn compute_tile_type(&self, col: i32, row: i32) -> u8 {
        let (w, h) = (self.width as i32, self.height as i32);
        if col < 0 || col >= w || row < 0 || row >= h {
            return 0;
        }
        let ht = |x: i32, y: i32| self.tile_h(x, y) as i32;
        let c = ht(col, row);
        let (cp1, cm1) = (c + 1, c - 1);
        let nw = if row > 0 && col < w - 1 { ht(col + 1, row - 1) } else { c };
        let n = if row > 0 { ht(col, row - 1) } else { c };
        let e = if col < w - 1 { ht(col + 1, row) } else { c };
        let sw = if col > 0 && row < h - 1 { ht(col - 1, row + 1) } else { c };
        let wv = if col > 0 { ht(col - 1, row) } else { c };
        let s = if row < h - 1 { ht(col, row + 1) } else { c };
        let ne = if row > 0 && col > 0 { ht(col - 1, row - 1) } else { c };
        let se = if row < h - 1 && col < w - 1 { ht(col + 1, row + 1) } else { c };
        if n == cp1 && e == cp1 {
            return 0x0e;
        }
        if wv == cp1 && s == cp1 {
            return 0x0d;
        }
        if n == cp1 && wv == cp1 {
            return 0x10;
        }
        if e == cp1 && s == cp1 {
            return 0x0f;
        }
        if n == cp1 {
            return 6;
        }
        if e == cp1 {
            return 8;
        }
        if wv == cp1 {
            return 5;
        }
        if s == cp1 {
            return 7;
        }
        if nw == cp1 {
            return if wv == cm1 && s == cm1 { 2 } else { 0x0a };
        }
        if sw == cp1 {
            return if n == cm1 && e == cm1 { 1 } else { 9 };
        }
        if ne == cp1 {
            return if e == cm1 && s == cm1 { 3 } else { 0x0b };
        }
        if se == cp1 {
            return if n == cm1 && wv == cm1 { 4 } else { 0x0c };
        }
        0
    }

    /// Fills `tile_height` (from the vertices when the generator gave none) and
    /// `tile_type`.
    pub fn refresh_tile_types(&mut self) {
        let (w, h) = (self.width as i32, self.height as i32);
        if self.tile_height.len() != self.width * self.height {
            let mut th = vec![0u8; self.width * self.height];
            for y in 0..h {
                for x in 0..w {
                    th[(y * w + x) as usize] = self.tile_slope_info(x, y).0;
                }
            }
            self.tile_height = th;
        }
        let mut tt = vec![0u8; self.width * self.height];
        for y in 0..h {
            for x in 0..w {
                tt[(y * w + x) as usize] = self.compute_tile_type(x, y);
            }
        }
        self.tile_type = tt;
    }

    /// `RGE_Static_Object::new_location` for a ground object (`movement_type` 0):
    /// `world_z` = tile height + the slope of its tile type at the point.
    pub fn object_z(&self, pos: Vec2) -> f32 {
        let (w, h) = (self.width as f32, self.height as f32);
        let x = pos.x.clamp(0.0, w - 0.001);
        let y = pos.y.clamp(0.0, h - 0.001);
        let (tx, ty) = (x as i32, y as i32);
        let (rx, ry) = (x - tx as f32, y - ty as f32);
        let Some(i) = self.idx(tx, ty) else { return 0.0 };
        let tt = self.tile_type.get(i).copied().unwrap_or_else(|| self.compute_tile_type(tx, ty));
        let rz = match tt {
            1 => if rx + ry < 1.0 { ry } else { 1.0 - rx },
            2 => if rx + ry < 1.0 { rx } else { 1.0 - ry },
            3 => if rx <= ry { 1.0 - ry } else { 1.0 - rx },
            4 => if rx <= ry { rx } else { ry },
            5 => 1.0 - rx,
            6 => 1.0 - ry,
            7 => ry,
            8 => rx,
            9 => { let r = rx - ry; if r < 0.0 { -r } else { 0.0 } }
            10 => { let r = rx - ry; if r <= 0.0 { 0.0 } else { r } }
            11 => { let r = rx + ry; if r < 1.0 { 1.0 - r } else { 0.0 } }
            12 => { let r = rx + ry; if r > 1.0 { r - 1.0 } else { 0.0 } }
            13 => if rx + ry < 1.0 { 1.0 - rx } else { ry },
            14 => if rx + ry < 1.0 { 1.0 - ry } else { rx },
            15 => if rx <= ry { ry } else { rx },
            16 => if rx <= ry { 1.0 - rx } else { 1.0 - ry },
            _ => 0.0,
        };
        rz + self.tile_h(tx, ty) as f32
    }

    #[inline]
    pub fn idx(&self, x: i32, y: i32) -> Option<usize> {
        if x < 0 || y < 0 {
            return None;
        }
        let (ux, uy) = (x as usize, y as usize);
        if ux < self.width && uy < self.height {
            Some(uy * self.width + ux)
        } else {
            None
        }
    }

    #[inline]
    pub fn v_idx(&self, vx: i32, vy: i32) -> Option<usize> {
        if vx < 0 || vy < 0 {
            return None;
        }
        let (ux, uy) = (vx as usize, vy as usize);
        if ux <= self.width && uy <= self.height {
            Some(uy * (self.width + 1) + ux)
        } else {
            None
        }
    }

    #[inline]
    pub fn vertex_height(&self, vx: i32, vy: i32) -> u8 {
        self.v_idx(vx, vy).map_or(0, |i| self.vertex_elev[i])
    }

    /// DAT terrain id of a tile.
    #[inline]
    pub fn dat_terrain_at(&self, x: i32, y: i32) -> u8 {
        let Some(i) = self.idx(x, y) else { return 0 };
        match self.dat_terrain.get(i) {
            Some(&t) => t,
            None => match self.terrain[i] {
                TerrainKind::Shallows => 4,
                k => k.dat_terrain_id() as u8,
            },
        }
    }

    #[inline]
    pub fn is_in_bounds(&self, x: i32, y: i32) -> bool {
        self.idx(x, y).is_some()
    }

    #[inline]
    pub fn is_walkable(&self, x: i32, y: i32) -> bool {
        self.idx(x, y)
            .is_some_and(|i| !self.blocked[i] && !self.terrain[i].is_water())
    }

    pub fn set_blocked(&mut self, x: i32, y: i32, val: bool) {
        if let Some(i) = self.idx(x, y) {
            self.blocked[i] = val || self.terrain[i].is_water();
        }
    }

    pub fn set_building_footprint(
        &mut self,
        top_left: (i32, i32),
        footprint: (i32, i32),
        kind: UnitKind,
        present: bool,
    ) {
        for dy in 0..footprint.1 {
            for dx in 0..footprint.0 {
                let tx = top_left.0 + dx;
                let ty = top_left.1 + dy;
                if let Some(i) = self.idx(tx, ty) {
                    self.building_occupied[i] = present;
                    if kind != UnitKind::Farm {
                        self.blocked[i] = present || self.terrain[i].is_water();
                    }
                }
            }
        }
    }

    /// Returns `(base_h, elevation_graphic_idx, y_shift_px)` for tile `(tx, ty)`.
    pub fn tile_slope_info(&self, tx: i32, ty: i32) -> (u8, usize, i32) {
        let hn = self.vertex_height(tx, ty);
        let he = self.vertex_height(tx + 1, ty);
        let hs = self.vertex_height(tx + 1, ty + 1);
        let hw = self.vertex_height(tx, ty + 1);
        let base_h = hn.min(he).min(hs).min(hw);
        let dn = hn > base_h;
        let de = he > base_h;
        let ds = hs > base_h;
        let dw = hw > base_h;

        match (dn, de, ds, dw) {
            (false, false, false, false) => (base_h, 0, 0),
            (false, false, true, false) => (base_h, 1, 0),
            (true, false, false, false) => (base_h, 2, -16),
            (false, false, false, true) => (base_h, 3, 0),
            (false, true, false, false) => (base_h, 4, 0),
            (false, false, true, true) => (base_h, 5, 0),
            (true, false, false, true) => (base_h, 6, -16),
            (false, true, true, false) => (base_h, 7, 0),
            (true, true, false, false) => (base_h, 8, -16),
            (false, true, true, true) => (base_h, 13, 0),
            (true, true, false, true) => (base_h, 14, -16), // frame 22 (65x49): N, E, W raised; S low
            (true, true, true, false) => (base_h, 15, -16), // frame 23 (65x33): N, E, S raised; W low
            (true, false, true, true) => (base_h, 16, -16), // frame 24 (65x33): N, S, W raised; E low
            // Saddles are resolved by `smooth_elevations`; safe flat fallback if manually mutated
            _ => (base_h, 0, 0),
        }
    }

    #[inline]
    pub fn is_tile_flat(&self, tx: i32, ty: i32) -> bool {
        self.tile_slope_info(tx, ty).1 == 0
    }

    /// Smooth interpolated world elevation (in height steps) for smooth rendering & picking on hills.
    pub fn elevation_at_world(&self, pos: Vec2) -> f32 {
        let tx = (pos.x.floor() as i32).clamp(0, self.width as i32 - 1);
        let ty = (pos.y.floor() as i32).clamp(0, self.height as i32 - 1);
        let fx = (pos.x - tx as f32).clamp(0.0, 1.0);
        let fy = (pos.y - ty as f32).clamp(0.0, 1.0);
        let hn = self.vertex_height(tx, ty) as f32;
        let he = self.vertex_height(tx + 1, ty) as f32;
        let hs = self.vertex_height(tx + 1, ty + 1) as f32;
        let hw = self.vertex_height(tx, ty + 1) as f32;
        let top = hn + (he - hn) * fx;
        let bot = hw + (hs - hw) * fx;
        top + (bot - top) * fy
    }

    pub fn can_place_building(&self, top_left: (i32, i32), footprint: (i32, i32)) -> bool {
        let mut ref_h: Option<u8> = None;
        for dy in 0..footprint.1 {
            for dx in 0..footprint.0 {
                let tx = top_left.0 + dx;
                let ty = top_left.1 + dy;
                let Some(i) = self.idx(tx, ty) else {
                    return false;
                };
                if self.terrain[i].is_water() || self.blocked[i] || self.building_occupied[i] {
                    return false;
                }
                let (base_h, elev_idx, _) = self.tile_slope_info(tx, ty);
                if elev_idx != 0 {
                    return false;
                }
                if let Some(rh) = ref_h {
                    if base_h != rh {
                        return false;
                    }
                } else {
                    ref_h = Some(base_h);
                }
            }
        }
        true
    }

    pub fn find_build_spot_near(
        &self,
        center: Vec2,
        footprint: (i32, i32),
        min_radius: i32,
        max_radius: i32,
    ) -> Option<(i32, i32)> {
        let cx = center.x.floor() as i32;
        let cy = center.y.floor() as i32;
        let mut best: Option<((i32, i32), i32)> = None;
        for dy in -max_radius..=max_radius {
            for dx in -max_radius..=max_radius {
                let dist_sq = dx * dx + dy * dy;
                if dist_sq < min_radius * min_radius || dist_sq > max_radius * max_radius {
                    continue;
                }
                let tl = (cx + dx, cy + dy);
                if self.can_place_building(tl, footprint)
                    && best.is_none_or(|(_, bd)| dist_sq < bd)
                {
                    best = Some((tl, dist_sq));
                }
            }
        }
        best.map(|(tl, _)| tl)
    }

    /// Enforces Genie Engine height constraints: adjacent vertices differ by <= 1 and zero saddle tiles.
    pub fn smooth_elevations(&mut self) {
        let vw = self.width + 1;
        let vh = self.height + 1;

        for _pass in 0..8 {
            let mut changed = false;

            // Clamp orthogonal & diagonal neighbor deltas to <= 1
            for y in 0..vh {
                for x in 0..vw {
                    let h = self.vertex_elev[y * vw + x];
                    let mut min_nb = h;
                    for dy in -1i32..=1 {
                        for dx in -1i32..=1 {
                            if dx == 0 && dy == 0 {
                                continue;
                            }
                            let nx = x as i32 + dx;
                            let ny = y as i32 + dy;
                            if nx >= 0 && ny >= 0 && (nx as usize) < vw && (ny as usize) < vh {
                                min_nb = min_nb.min(self.vertex_elev[ny as usize * vw + nx as usize]);
                            }
                        }
                    }
                    if h > min_nb + 1 {
                        self.vertex_elev[y * vw + x] = min_nb + 1;
                        changed = true;
                    }
                }
            }

            // Lift low corners of any saddle tiles `(1,0,1,0)` or `(0,1,0,1)`
            for ty in 0..self.height {
                for tx in 0..self.width {
                    let i_n = ty * vw + tx;
                    let i_e = ty * vw + (tx + 1);
                    let i_s = (ty + 1) * vw + (tx + 1);
                    let i_w = (ty + 1) * vw + tx;
                    let hn = self.vertex_elev[i_n];
                    let he = self.vertex_elev[i_e];
                    let hs = self.vertex_elev[i_s];
                    let hw = self.vertex_elev[i_w];
                    let base = hn.min(he).min(hs).min(hw);
                    let pat = (hn > base, he > base, hs > base, hw > base);
                    if pat == (true, false, true, false) {
                        self.vertex_elev[i_e] = base + 1;
                        self.vertex_elev[i_w] = base + 1;
                        changed = true;
                    } else if pat == (false, true, false, true) {
                        self.vertex_elev[i_n] = base + 1;
                        self.vertex_elev[i_s] = base + 1;
                        changed = true;
                    }
                }
            }

            if !changed {
                break;
            }
        }
    }

    /// Builds the map and start objects from the original random map generator
    /// (`crate::rmm`). Objects the simulation has no kind for (fish, birds, decorations,
    /// alligators) are dropped; destroyed objects are skipped.
    pub fn from_rmm(rmm: &crate::rmm::RmmMap, stats: &crate::types::UnitStatsTable, seed: u64) -> (Self, Vec<SpawnSpec>, Vec<Vec2>) {
        let (w, h) = (rmm.width, rmm.height);
        let mut map = Self::new(w, h);
        map.dat_terrain = rmm.terrain.clone();
        map.tile_height = rmm.heights.clone();
        for i in 0..w * h {
            let kind = TerrainKind::from_dat_terrain(rmm.terrain[i]);
            map.terrain[i] = kind;
            map.blocked[i] = kind.is_water();
            let mut v = (i as u64 ^ seed).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            v ^= v >> 29;
            map.tile_variant[i] = v as u8;
        }
        // A vertex takes the highest of its (up to four) tiles, so the lower tile next to a
        // higher one is drawn as the slope (`RGE_Map::get_tile_type`).
        let vw = w + 1;
        for vy in 0..=h {
            for vx in 0..=w {
                let mut hv = 0u8;
                for ty in vy.saturating_sub(1)..=vy.min(h - 1) {
                    for tx in vx.saturating_sub(1)..=vx.min(w - 1) {
                        hv = hv.max(rmm.heights[ty * w + tx]);
                    }
                }
                map.vertex_elev[vy * vw + vx] = hv;
            }
        }
        map.smooth_elevations();
        map.refresh_tile_types();

        let mut spawns = Vec::new();
        let n = rmm.land_origins.len();
        let mut player_spawns: Vec<Option<Vec2>> = vec![None; n];
        for o in rmm.objects.iter().filter(|o| o.alive) {
            let pos = Vec2::new(o.x, o.y);
            let tile = (o.x.floor() as i32, o.y.floor() as i32);
            let (kind, variant) = if o.owner > 0 {
                match o.master_id {
                    109 => (UnitKind::TownCenter, 0),
                    83 => (UnitKind::Villager, 0),
                    _ => continue,
                }
            } else {
                match o.master_id {
                    59 => (UnitKind::BerryBush, 0),
                    66 => (UnitKind::GoldMine, 0),
                    102 => (UnitKind::StoneMine, 0),
                    65 => (UnitKind::Gazelle, 0),
                    48 => (UnitKind::Elephant, 0),
                    126 => (UnitKind::Lion, 0),
                    158 => (UnitKind::Ruins, 0),
                    163 => (UnitKind::Ruins, 1),
                    159 => (UnitKind::Artifact, 0),
                    id => match stats.tree_variant_ids.iter().position(|&t| t == id) {
                        Some(v) => (UnitKind::Tree, v as u8),
                        None => continue,
                    },
                }
            };
            let owner = PlayerId(o.owner);
            if kind.is_building() {
                let fp = kind.footprint();
                let tl = ((o.x - fp.0 as f32 * 0.5).round() as i32, (o.y - fp.1 as f32 * 0.5).round() as i32);
                map.set_building_footprint(tl, fp, kind, true);
                if kind == UnitKind::TownCenter
                    && let Some(slot) = player_spawns.get_mut(o.owner as usize - 1)
                    && slot.is_none()
                {
                    *slot = Some(pos);
                }
            } else if kind == UnitKind::Ruins {
                for y in tile.1 - 1..=tile.1 + 1 {
                    for x in tile.0 - 1..=tile.0 + 1 {
                        map.set_blocked(x, y, true);
                    }
                }
            } else if matches!(kind, UnitKind::Tree | UnitKind::BerryBush | UnitKind::GoldMine | UnitKind::StoneMine) {
                let Some(i) = map.idx(tile.0, tile.1) else { continue };
                if map.blocked[i] {
                    continue;
                }
                map.blocked[i] = true;
            }
            spawns.push(SpawnSpec { owner, kind, pos, variant });
        }
        let player_spawns = player_spawns
            .into_iter()
            .zip(&rmm.land_origins)
            .map(|(p, &(x, y))| p.unwrap_or(Vec2::new(x as f32 + 0.5, y as f32 + 0.5)))
            .collect();
        (map, spawns, player_spawns)
    }

    /// Generates an authentic Rise of Rome map (`HillCountry` zero-water default, `1..=8` players).
    /// `map_seed`: `RGE_Map::map_generate2` seed (`srand(seed)` before the RMM runs).
    /// `placement_edge`: the DAT map's `land_placement_edge` (10 on every RoR land map).
    pub fn generate(
        config: &GameConfig,
        num_tree_variants: usize,
        map_seed: u32,
        placement_edge: i32,
    ) -> (Self, Vec<SpawnSpec>, Vec<Vec2>) {
        let size = config.map_size.tiles();
        let mut map = Self::new(size, size);
        let mut rng = ChaCha8Rng::seed_from_u64(config.seed);
        let variants = num_tree_variants.max(1);
        let num_players = config.players.len().clamp(1, 8);

        // Player land origins (`calc_land_start`, placement type 2); the TC stands on the
        // origin (RMM object TC: land radius 0..1). TC tile = top-left of its 3x3 footprint.
        let mut rand = MsvcRand::new(map_seed);
        let origins =
            calc_land_start(&mut rand, size as i32, size as i32, placement_edge, num_players);
        let tc_tiles: Vec<(i32, i32)> = origins
            .iter()
            .map(|&(x, y)| ((x - 1).clamp(1, size as i32 - 4), (y - 1).clamp(1, size as i32 - 4)))
            .collect();
        let player_centers: Vec<Vec2> = tc_tiles
            .iter()
            .map(|&(tx, ty)| Vec2::new(tx as f32 + 1.5, ty as f32 + 1.5))
            .collect();

        // 1. Base terrain & elevation heightmap
        let map_center = Vec2::new(size as f32 * 0.5, size as f32 * 0.5);
        let desert_thresh = match config.map_type {
            MapType::Highland => 0.54,
            _ => 0.67,
        };
        let lake_a = Vec2::new(size as f32 * 0.20, size as f32 * 0.20);
        let lake_b = Vec2::new(size as f32 * 0.80, size as f32 * 0.80);

        for y in 0..size {
            for x in 0..size {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let n = value_noise(x as f32 * 0.065, y as f32 * 0.065, config.seed);
                let min_d_spawn = player_centers
                    .iter()
                    .map(|c| p.distance(*c))
                    .fold(f32::MAX, f32::min);

                let mut kind = match config.map_type {
                    MapType::HillCountry | MapType::Highland => {
                        if n > desert_thresh && min_d_spawn > 11.0 {
                            TerrainKind::Desert
                        } else {
                            TerrainKind::Grass
                        }
                    }
                    MapType::Continental => {
                        let edge = p.distance(map_center) / (size as f32 * 0.48);
                        if edge + (n - 0.5) * 0.22 > 0.96 && min_d_spawn > 12.0 {
                            if edge > 1.06 {
                                TerrainKind::DeepWater
                            } else {
                                TerrainKind::Water
                            }
                        } else if n > desert_thresh && min_d_spawn > 11.0 {
                            TerrainKind::Desert
                        } else {
                            TerrainKind::Grass
                        }
                    }
                    MapType::Inland => {
                        let d_lake = p.distance(lake_a).min(p.distance(lake_b));
                        if d_lake + n * 2.5 < 7.5 && min_d_spawn > 16.0 {
                            if d_lake < 3.5 {
                                TerrainKind::DeepWater
                            } else {
                                TerrainKind::Water
                            }
                        } else if n > desert_thresh && min_d_spawn > 11.0 {
                            TerrainKind::Desert
                        } else {
                            TerrainKind::Grass
                        }
                    }
                };
                if min_d_spawn < 11.0 {
                    kind = TerrainKind::Grass;
                }

                let idx = y * size + x;
                map.terrain[idx] = kind;
                map.tile_variant[idx] = rng.gen_range(0..=255);
                map.blocked[idx] = kind.is_water();
            }
        }

        // Paint smooth rolling hill elevations (0..=3) while keeping spawns & water flat
        let vw = size + 1;
        for vy in 0..vw {
            for vx in 0..vw {
                let p = Vec2::new(vx as f32, vy as f32);
                let min_d_spawn = player_centers
                    .iter()
                    .map(|c| p.distance(*c))
                    .fold(f32::MAX, f32::min);
                if min_d_spawn < 10.5 {
                    map.vertex_elev[vy * vw + vx] = 0;
                    continue;
                }
                let near_water = (-1..=0).any(|dy| {
                    (-1..=0).any(|dx| {
                        map.idx(vx as i32 + dx, vy as i32 + dy)
                            .is_some_and(|ti| map.terrain[ti].is_water())
                    })
                });
                if near_water {
                    map.vertex_elev[vy * vw + vx] = 0;
                    continue;
                }
                let hn = value_noise(
                    vx as f32 * 0.055,
                    vy as f32 * 0.055,
                    config.seed ^ 0x517C_C1B7_2722_0A95,
                );
                let h = if hn > 0.78 {
                    3
                } else if hn > 0.62 {
                    2
                } else if hn > 0.45 {
                    1
                } else {
                    0
                };
                map.vertex_elev[vy * vw + vx] = h;
            }
        }
        map.smooth_elevations();
        map.refresh_tile_types();

        let mut spawns = Vec::new();
        let mut occupied_gaia = vec![false; size * size];
        let mut forest_clump_id = vec![0u16; size * size];
        let mut seen_mark = vec![0u16; size * size];
        let mut next_clump_id = 1u16;
        let forest_range = 0..variants.min(5).max(1);
        let mut forest_tiles_placed = 0usize;

        // Reserve 6-tile radius around every TC for clean start
        for &(tx, ty) in &tc_tiles {
            for dy in -5..8 {
                for dx in -5..8 {
                    if let Some(i) = map.idx(tx + dx, ty + dy) {
                        occupied_gaia[i] = true;
                    }
                }
            }
        }

        // 2. Place each player's TC, 3 villagers, starting resources, and 3 nearby solid woodlines
        //    (Resources placed before map-wide forests so woodlines never swallow starting mines/berries)
        let mut player_angles = Vec::with_capacity(tc_tiles.len());
        for (pi, &tc_tl) in tc_tiles.iter().enumerate() {
            let owner = PlayerId((pi + 1) as u8);
            let tc_center = Vec2::new(tc_tl.0 as f32 + 1.5, tc_tl.1 as f32 + 1.5);
            spawns.push(SpawnSpec {
                owner,
                kind: UnitKind::TownCenter,
                pos: tc_center,
                variant: 0,
            });
            map.set_building_footprint(tc_tl, (3, 3), UnitKind::TownCenter, true);

            for (vx, vy) in [(-1.3, 2.2), (1.3, 2.3), (2.4, 0.3)] {
                spawns.push(SpawnSpec {
                    owner,
                    kind: UnitKind::Villager,
                    pos: tc_center + Vec2::new(vx, vy),
                    variant: 0,
                });
            }

            let base_ang = rng.gen_range(0.0..std::f32::consts::TAU);
            player_angles.push(base_ang);
            let dir_vec = |a: f32| Vec2::new(a.cos(), a.sin());

            // Starting Berry Bushes (7 bushes, empires.dat: 7+-1 at r=[7..16])
            place_cluster(
                &mut map,
                &mut occupied_gaia,
                &mut spawns,
                tc_center + dir_vec(base_ang) * rng.gen_range(7.8..10.5),
                UnitKind::BerryBush,
                7,
                2.2,
                &mut rng,
                0..1,
            );
            // Starting Near & Outer Gold (empires.dat: 8 near [12..18], 7-8 outer [21..35])
            place_cluster(
                &mut map,
                &mut occupied_gaia,
                &mut spawns,
                tc_center + dir_vec(base_ang + 2.1) * rng.gen_range(11.5..15.5),
                UnitKind::GoldMine,
                8,
                2.3,
                &mut rng,
                0..1,
            );
            place_cluster(
                &mut map,
                &mut occupied_gaia,
                &mut spawns,
                tc_center + dir_vec(base_ang + 2.45) * rng.gen_range(20.0..27.0),
                UnitKind::GoldMine,
                7,
                2.2,
                &mut rng,
                0..1,
            );
            // Starting Near & Outer Stone (empires.dat: 7 near [10..18], 7 outer [20..35])
            place_cluster(
                &mut map,
                &mut occupied_gaia,
                &mut spawns,
                tc_center + dir_vec(base_ang + 4.2) * rng.gen_range(11.0..15.5),
                UnitKind::StoneMine,
                7,
                2.1,
                &mut rng,
                0..1,
            );
            place_cluster(
                &mut map,
                &mut occupied_gaia,
                &mut spawns,
                tc_center + dir_vec(base_ang + 3.85) * rng.gen_range(20.0..27.0),
                UnitKind::StoneMine,
                7,
                2.1,
                &mut rng,
                0..1,
            );

            // 3 guaranteed solid starter woodlines in complementary sectors
            for f_off in [1.05f32, 3.15, 5.25] {
                let target_pos = tc_center + dir_vec(base_ang + f_off) * rng.gen_range(12.5..15.5);
                if let Some(seed) = find_forest_seed(
                    &map,
                    &occupied_gaia,
                    &forest_clump_id,
                    target_pos,
                    4,
                    9.5,
                    0.0,
                    &player_centers,
                    map_center,
                    3,
                ) {
                    let cid = next_clump_id;
                    next_clump_id = next_clump_id.saturating_add(1);
                    let want = rng.gen_range(28..=42);
                    forest_tiles_placed += grow_forest_clump(
                        &mut map,
                        &mut occupied_gaia,
                        &mut forest_clump_id,
                        &mut seen_mark,
                        &mut spawns,
                        seed,
                        cid,
                        want,
                        9.5,
                        0.0,
                        &player_centers,
                        map_center,
                        3,
                        forest_range.clone(),
                        &mut rng,
                    );
                }
            }
        }

        // 3. Contested mid-map Gold & Stone mines
        for (dx, dy, kind, cnt) in [
            (-5.0, -5.0, UnitKind::GoldMine, 6),
            (5.0, 5.0, UnitKind::GoldMine, 6),
            (-6.5, 6.5, UnitKind::StoneMine, 5),
            (6.5, -6.5, UnitKind::StoneMine, 5),
        ] {
            place_cluster(
                &mut map,
                &mut occupied_gaia,
                &mut spawns,
                map_center + Vec2::new(dx, dy),
                kind,
                cnt,
                2.2,
                &mut rng,
                0..1,
            );
        }

        // Extra neutral map-wide Berry / Gold / Stone clusters (placed before map forests)
        let area_scale = ((size * size) as f32 / (120.0 * 120.0)).clamp(0.35, 3.0);
        let neutral_berries = (5.0 * area_scale).round().max(2.0) as usize;
        for _ in 0..(neutral_berries * 4) {
            if neutral_berries == 0 {
                break;
            }
            let cp = Vec2::new(
                rng.gen_range(10.0..(size as f32 - 10.0)),
                rng.gen_range(10.0..(size as f32 - 10.0)),
            );
            if player_centers.iter().any(|c| cp.distance(*c) < 18.0) {
                continue;
            }
            place_cluster(
                &mut map,
                &mut occupied_gaia,
                &mut spawns,
                cp,
                UnitKind::BerryBush,
                6,
                2.2,
                &mut rng,
                0..1,
            );
            if spawns
                .iter()
                .filter(|s| s.kind == UnitKind::BerryBush)
                .count()
                >= num_players * 7 + neutral_berries * 6
            {
                break;
            }
        }

        let extra_mines = ((size * size) / 2200).max(3);
        let mut mines_placed = 0usize;
        for _ in 0..(extra_mines * 4) {
            if mines_placed >= extra_mines {
                break;
            }
            let cp = Vec2::new(
                rng.gen_range(10.0..(size as f32 - 10.0)),
                rng.gen_range(10.0..(size as f32 - 10.0)),
            );
            if player_centers.iter().any(|c| cp.distance(*c) < 20.0) {
                continue;
            }
            let (kind, cnt) = if rng.gen_bool(0.6) {
                (UnitKind::GoldMine, 6)
            } else {
                (UnitKind::StoneMine, 7)
            };
            place_cluster(
                &mut map,
                &mut occupied_gaia,
                &mut spawns,
                cp,
                kind,
                cnt,
                2.2,
                &mut rng,
                0..1,
            );
            mines_placed += 1;
        }

        // 4. Authentic AoE1 RoR dense forest clumps (~16% of land area, matching empires.dat)
        let target_forest_tiles = ((size * size) as f32 * 0.16) as usize;
        let num_clumps = (20.0 * area_scale).round().clamp(8.0, 48.0) as usize;
        let mut clumps_left = num_clumps;
        let mut attempts = 0usize;
        while forest_tiles_placed < target_forest_tiles && clumps_left > 0 && attempts < num_clumps * 12 {
            attempts += 1;
            let cx = rng.gen_range(4.0..(size as f32 - 4.0));
            let cy = rng.gen_range(4.0..(size as f32 - 4.0));
            let cp = Vec2::new(cx, cy);
            if player_centers.iter().any(|c| cp.distance(*c) < 11.5)
                || cp.distance(map_center) < 9.0
            {
                continue;
            }
            let Some(seed) = find_forest_seed(
                &map,
                &occupied_gaia,
                &forest_clump_id,
                cp,
                2,
                10.5,
                8.5,
                &player_centers,
                map_center,
                3,
            ) else {
                continue;
            };
            let rem = target_forest_tiles.saturating_sub(forest_tiles_placed);
            let avg = (rem / clumps_left).max(45);
            let min_c = (avg * 7 / 10).clamp(32, 147);
            let max_c = (avg * 14 / 10).max(min_c + 8).min(155);
            let want = rng.gen_range(min_c..=max_c);
            let cid = next_clump_id;
            next_clump_id = next_clump_id.saturating_add(1);
            let grown = grow_forest_clump(
                &mut map,
                &mut occupied_gaia,
                &mut forest_clump_id,
                &mut seen_mark,
                &mut spawns,
                seed,
                cid,
                want,
                10.5,
                8.5,
                &player_centers,
                map_center,
                3,
                forest_range.clone(),
                &mut rng,
            );
            if grown > 0 {
                forest_tiles_placed += grown;
                clumps_left = clumps_left.saturating_sub(1);
            }
        }

        // 5. Player straggler trees (open 75W trees) & player wildlife (placed after forests)
        for (pi, &tc_tl) in tc_tiles.iter().enumerate() {
            let tc_center = Vec2::new(tc_tl.0 as f32 + 1.5, tc_tl.1 as f32 + 1.5);
            let base_ang = player_angles[pi];
            let dir_vec = |a: f32| Vec2::new(a.cos(), a.sin());

            // 6 straggler trees near TC (2 per variant group in empires.dat)
            let straggler_cnt = 6;
            for s in 0..straggler_cnt {
                let ang = (s as f32) * (std::f32::consts::TAU / straggler_cnt as f32)
                    + rng.gen_range(-0.35..0.35);
                let dist = rng.gen_range(5.4..8.8);
                let tx = (tc_center.x + ang.cos() * dist).floor() as i32;
                let ty = (tc_center.y + ang.sin() * dist).floor() as i32;
                if let Some(idx) = map.idx(tx, ty)
                    && !map.blocked[idx]
                    && !occupied_gaia[idx]
                    && !map.terrain[idx].is_water()
                {
                    map.blocked[idx] = true;
                    occupied_gaia[idx] = true;
                    let var = if variants > 5 {
                        rng.gen_range(5..variants)
                    } else {
                        0
                    };
                    spawns.push(SpawnSpec {
                        owner: PlayerId::GAIA,
                        kind: UnitKind::Tree,
                        pos: Vec2::new(tx as f32 + 0.5, ty as f32 + 0.5),
                        variant: var as u8,
                    });
                }
            }

            // Starting Gazelle herd (6 deer, empires.dat: 6+-2 at r=[10..24])
            let deer_center = tc_center + dir_vec(base_ang + 1.05) * rng.gen_range(10.5..16.5);
            place_wildlife_herd(
                &map,
                &mut spawns,
                deer_center,
                UnitKind::Gazelle,
                6,
                2.5,
                &mut rng,
            );

            // 2 Starting Elephants (lurable distance [12..18])
            let ele_center = tc_center + dir_vec(base_ang + 3.15) * rng.gen_range(12.0..17.5);
            place_wildlife_herd(
                &map,
                &mut spawns,
                ele_center,
                UnitKind::Elephant,
                2,
                2.6,
                &mut rng,
            );
        }

        // Extra neutral Gazelle herds & Elephants across map (scaled by map area)
        let extra_deer = (6.0 * area_scale).round().max(2.0) as usize;
        for _ in 0..extra_deer {
            let cp = Vec2::new(
                rng.gen_range(10.0..(size as f32 - 10.0)),
                rng.gen_range(10.0..(size as f32 - 10.0)),
            );
            if player_centers.iter().any(|c| cp.distance(*c) < 20.0) {
                continue;
            }
            place_wildlife_herd(&map, &mut spawns, cp, UnitKind::Gazelle, 5, 2.5, &mut rng);
        }

        let extra_ele = (4.0 * area_scale).round().max(1.0) as usize;
        for _ in 0..extra_ele {
            let cp = Vec2::new(
                rng.gen_range(12.0..(size as f32 - 12.0)),
                rng.gen_range(12.0..(size as f32 - 12.0)),
            );
            if player_centers.iter().any(|c| cp.distance(*c) < 18.0) {
                continue;
            }
            place_wildlife_herd(&map, &mut spawns, cp, UnitKind::Elephant, 2, 2.6, &mut rng);
        }

        // Predators: Lions strictly >= 20 tiles away from every player TC
        let lion_target = (size / 10).clamp(4, 14);
        let mut lions_placed = 0;
        for _ in 0..(lion_target * 10) {
            if lions_placed >= lion_target {
                break;
            }
            let lp = Vec2::new(
                rng.gen_range(8.0..(size as f32 - 8.0)),
                rng.gen_range(8.0..(size as f32 - 8.0)),
            );
            if player_centers.iter().any(|c| lp.distance(*c) < 20.0) {
                continue;
            }
            if map.is_walkable(lp.x as i32, lp.y as i32) {
                spawns.push(SpawnSpec {
                    owner: PlayerId::GAIA,
                    kind: UnitKind::Lion,
                    pos: lp,
                    variant: 0,
                });
                lions_placed += 1;
            }
        }

        (map, spawns, player_centers)
    }
}

#[allow(clippy::too_many_arguments)]
/// `RGE_RMM_Database_Controller::calc_land_start` for `placement_type == 2` (every player
/// land in the RoR DAT): random origins outside a central box, at least `radius2` apart.
/// Keeps the original's quirks: the distance scan always restarts at the first land, and a
/// clash with the land placed just before moves *that* land to the rejected point.
pub fn calc_land_start(rand: &mut MsvcRand, width: i32, height: i32, edge: i32, n: usize) -> Vec<(i32, i32)> {
    let _logged = rand.rand(); // `int random = debug_rand(...)` (logged only)
    let mut radius2 = (width - edge * 2) as f32 / (n.max(1) as f32).sqrt();
    if n > 3 && n < 7 {
        radius2 *= 0.9;
    } else if n >= 7 {
        radius2 *= 0.8;
    }
    let bound_square = radius2 * radius2;
    let mut min_x = ((width / 2) as f32 - radius2 * 0.9) as i32;
    let mut min_y = ((height / 2) as f32 - radius2 * 0.9) as i32;
    let mut max_x = ((width / 2) as f32 + radius2 * 0.9) as i32;
    let mut max_y = ((height / 2) as f32 + radius2 * 0.9) as i32;
    if min_x <= edge {
        min_x = edge + 1;
    }
    if min_y <= edge {
        min_y = edge + 1;
    }
    if max_x >= width - edge - 1 {
        max_x = width - edge - 2;
    }
    if max_y >= height - edge - 1 {
        max_y = height - edge - 2;
    }
    let mut lands = vec![(0i32, 0i32); n];
    for index in 0..n {
        // The original loops until it succeeds; cap it so a crowded map cannot hang.
        for attempt in 0..200_000 {
            let x = rand.rand() * (width - edge * 2) / 0x7fff + edge;
            let y = rand.rand() * (height - edge * 2) / 0x7fff + edge;
            let mut not_done = false;
            if x > min_x && x < max_x && y > min_y && y < max_y {
                not_done = true;
            } else {
                for index2 in 0..index {
                    let (px, py) = lands[index2];
                    let (dx, dy) = ((x - px).abs(), (y - py).abs());
                    if ((dx * dx + dy * dy) as f32) <= bound_square {
                        if index2 == index - 1 {
                            lands[index - 1] = (x, y);
                        }
                        not_done = true;
                        break;
                    }
                }
            }
            if !not_done || attempt == 199_999 {
                lands[index] = (x, y);
                break;
            }
        }
    }
    lands
}

fn can_place_forest_tile(
    map: &TileMap,
    occupied_gaia: &[bool],
    forest_clump_id: &[u16],
    tx: i32,
    ty: i32,
    clump_id: u16,
    min_tc_dist: f32,
    min_center_dist: f32,
    player_centers: &[Vec2],
    map_center: Vec2,
    spacing: i32,
) -> bool {
    if tx < 2 || ty < 2 || tx >= map.width as i32 - 2 || ty >= map.height as i32 - 2 {
        return false;
    }
    let Some(idx) = map.idx(tx, ty) else {
        return false;
    };
    if map.terrain[idx].is_water() || map.blocked[idx] || occupied_gaia[idx] {
        return false;
    }
    let p = Vec2::new(tx as f32 + 0.5, ty as f32 + 0.5);
    if player_centers.iter().any(|c| p.distance(*c) < min_tc_dist) {
        return false;
    }
    if min_center_dist > 0.0 && p.distance(map_center) < min_center_dist {
        return false;
    }
    if spacing > 0 {
        for dy in -spacing..=spacing {
            for dx in -spacing..=spacing {
                if let Some(ni) = map.idx(tx + dx, ty + dy) {
                    let existing = forest_clump_id[ni];
                    if existing != 0 && existing != clump_id {
                        return false;
                    }
                }
            }
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn find_forest_seed(
    map: &TileMap,
    occupied_gaia: &[bool],
    forest_clump_id: &[u16],
    approx: Vec2,
    search_r: i32,
    min_tc_dist: f32,
    min_center_dist: f32,
    player_centers: &[Vec2],
    map_center: Vec2,
    spacing: i32,
) -> Option<(i32, i32)> {
    let cx = approx.x.floor() as i32;
    let cy = approx.y.floor() as i32;
    for r in 0..=search_r {
        for dy in -r..=r {
            for dx in -r..=r {
                if dx.abs() != r && dy.abs() != r {
                    continue;
                }
                let tx = cx + dx;
                let ty = cy + dy;
                if can_place_forest_tile(
                    map,
                    occupied_gaia,
                    forest_clump_id,
                    tx,
                    ty,
                    u16::MAX,
                    min_tc_dist,
                    min_center_dist,
                    player_centers,
                    map_center,
                    spacing,
                ) {
                    return Some((tx, ty));
                }
            }
        }
    }
    None
}

/// Grows a connected, gap-free AoE1 forest clump (modeled after `rmm_terr.cpp` clumpiness growth).
#[allow(clippy::too_many_arguments)]
fn grow_forest_clump(
    map: &mut TileMap,
    occupied_gaia: &mut [bool],
    forest_clump_id: &mut [u16],
    seen_mark: &mut [u16],
    spawns: &mut Vec<SpawnSpec>,
    seed: (i32, i32),
    clump_id: u16,
    target_tiles: usize,
    min_tc_dist: f32,
    min_center_dist: f32,
    player_centers: &[Vec2],
    map_center: Vec2,
    spacing: i32,
    variant_range: std::ops::Range<usize>,
    rng: &mut ChaCha8Rng,
) -> usize {
    let mut frontier: Vec<(i32, i32)> = Vec::with_capacity(target_tiles * 2);
    if let Some(sidx) = map.idx(seed.0, seed.1) {
        seen_mark[sidx] = clump_id;
        frontier.push(seed);
    }

    let mut placed = 0usize;
    while placed < target_tiles && !frontier.is_empty() {
        // Clumpiness scoring (sampled tournament matching fig_chance bias toward surrounded tiles)
        let samples = frontier.len().min(6);
        let mut best_fi = 0usize;
        let mut best_score = -1i32;
        for s in 0..samples {
            let fi = if samples == frontier.len() {
                s
            } else {
                rng.gen_range(0..frontier.len())
            };
            let (fx, fy) = frontier[fi];
            let mut adj = 0i32;
            for &(ox, oy, w) in &[
                (1, 0, 3),
                (-1, 0, 3),
                (0, 1, 3),
                (0, -1, 3),
                (1, 1, 1),
                (1, -1, 1),
                (-1, 1, 1),
                (-1, -1, 1),
            ] {
                if let Some(ni) = map.idx(fx + ox, fy + oy)
                    && forest_clump_id[ni] == clump_id
                {
                    adj += w;
                }
            }
            if adj > best_score {
                best_score = adj;
                best_fi = fi;
            }
        }

        let (tx, ty) = frontier.swap_remove(best_fi);
        if !can_place_forest_tile(
            map,
            occupied_gaia,
            forest_clump_id,
            tx,
            ty,
            clump_id,
            min_tc_dist,
            min_center_dist,
            player_centers,
            map_center,
            spacing,
        ) {
            continue;
        }

        let idx = map.idx(tx, ty).unwrap();
        occupied_gaia[idx] = true;
        map.blocked[idx] = true;
        forest_clump_id[idx] = clump_id;
        let v = if variant_range.len() > 1 {
            rng.gen_range(variant_range.clone())
        } else {
            variant_range.start
        };
        spawns.push(SpawnSpec {
            owner: PlayerId::GAIA,
            kind: UnitKind::Tree,
            pos: Vec2::new(tx as f32 + 0.5, ty as f32 + 0.5),
            variant: v as u8,
        });
        placed += 1;

        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let nx = tx + dx;
            let ny = ty + dy;
            if let Some(ni) = map.idx(nx, ny)
                && seen_mark[ni] != clump_id
                && forest_clump_id[ni] == 0
            {
                seen_mark[ni] = clump_id;
                frontier.push((nx, ny));
            }
        }
    }
    placed
}

#[allow(clippy::too_many_arguments)]
fn place_cluster(
    map: &mut TileMap,
    occupied_gaia: &mut [bool],
    spawns: &mut Vec<SpawnSpec>,
    center: Vec2,
    kind: UnitKind,
    count: usize,
    spread: f32,
    rng: &mut ChaCha8Rng,
    variant_range: std::ops::Range<usize>,
) {
    let mut placed = 0;
    for _ in 0..(count * 6) {
        if placed >= count {
            break;
        }
        let ang = rng.gen_range(0.0..std::f32::consts::TAU);
        let rad = rng.gen_range(0.0..spread);
        let tx = (center.x + ang.cos() * rad).floor() as i32;
        let ty = (center.y + ang.sin() * rad).floor() as i32;
        let Some(idx) = map.idx(tx, ty) else {
            continue;
        };
        if map.terrain[idx].is_water() || map.blocked[idx] || occupied_gaia[idx] {
            continue;
        }
        occupied_gaia[idx] = true;
        map.blocked[idx] = true;
        let v = if variant_range.len() > 1 {
            rng.gen_range(variant_range.clone())
        } else {
            variant_range.start
        };
        spawns.push(SpawnSpec {
            owner: PlayerId::GAIA,
            kind,
            pos: Vec2::new(tx as f32 + 0.5, ty as f32 + 0.5),
            variant: v as u8,
        });
        placed += 1;
    }
}

fn place_wildlife_herd(
    map: &TileMap,
    spawns: &mut Vec<SpawnSpec>,
    center: Vec2,
    kind: UnitKind,
    count: usize,
    spread: f32,
    rng: &mut ChaCha8Rng,
) {
    let mut placed = 0;
    for _ in 0..(count * 6) {
        if placed >= count {
            break;
        }
        let ang = rng.gen_range(0.0..std::f32::consts::TAU);
        let rad = rng.gen_range(0.3..spread);
        let wx = center.x + ang.cos() * rad;
        let wy = center.y + ang.sin() * rad;
        if map.is_walkable(wx as i32, wy as i32) {
            spawns.push(SpawnSpec {
                owner: PlayerId::GAIA,
                kind,
                pos: Vec2::new(wx, wy),
                variant: 0,
            });
            placed += 1;
        }
    }
}

fn value_noise(x: f32, y: f32, seed: u64) -> f32 {
    let xi = x.floor() as i32;
    let yi = y.floor() as i32;
    let fx = x - xi as f32;
    let fy = y - yi as f32;
    let u = fx * fx * (3.0 - 2.0 * fx);
    let v = fy * fy * (3.0 - 2.0 * fy);

    let a = hash2d(xi, yi, seed);
    let b = hash2d(xi + 1, yi, seed);
    let c = hash2d(xi, yi + 1, seed);
    let d = hash2d(xi + 1, yi + 1, seed);

    let ab = a + (b - a) * u;
    let cd = c + (d - c) * u;
    ab + (cd - ab) * v
}

fn hash2d(x: i32, y: i32, seed: u64) -> f32 {
    let mut h = (x as i64 as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as i64 as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)
        ^ seed;
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    (h & 0xFFFF) as f32 / 65535.0
}
