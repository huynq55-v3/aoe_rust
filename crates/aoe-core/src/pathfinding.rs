use crate::map::TileMap;
use glam::Vec2;
use std::collections::VecDeque;

const CELL_SIZE: usize = 4;

/// Uniform 4x4-tile spatial hash grid rebuilt once per tick for O(1) neighbor & radius queries.
#[derive(Debug, Clone)]
pub struct SpatialGrid {
    cell_w: usize,
    cell_h: usize,
    cells: Vec<Vec<usize>>,
}

impl SpatialGrid {
    pub fn new(map_w: usize, map_h: usize) -> Self {
        let cell_w = map_w.div_ceil(CELL_SIZE).max(1);
        let cell_h = map_h.div_ceil(CELL_SIZE).max(1);
        Self {
            cell_w,
            cell_h,
            cells: vec![Vec::new(); cell_w * cell_h],
        }
    }

    pub fn clear(&mut self) {
        for c in &mut self.cells {
            c.clear();
        }
    }

    pub fn insert(&mut self, index: usize, pos: Vec2) {
        let cx = ((pos.x.max(0.0) as usize) / CELL_SIZE).min(self.cell_w - 1);
        let cy = ((pos.y.max(0.0) as usize) / CELL_SIZE).min(self.cell_h - 1);
        self.cells[cy * self.cell_w + cx].push(index);
    }

    pub fn query_radius(&self, pos: Vec2, radius: f32, out: &mut Vec<usize>) {
        out.clear();
        let min_cx = (((pos.x - radius).max(0.0) as usize) / CELL_SIZE).min(self.cell_w - 1);
        let max_cx = (((pos.x + radius).max(0.0) as usize) / CELL_SIZE).min(self.cell_w - 1);
        let min_cy = (((pos.y - radius).max(0.0) as usize) / CELL_SIZE).min(self.cell_h - 1);
        let max_cy = (((pos.y + radius).max(0.0) as usize) / CELL_SIZE).min(self.cell_h - 1);

        for cy in min_cy..=max_cy {
            for cx in min_cx..=max_cx {
                out.extend_from_slice(&self.cells[cy * self.cell_w + cx]);
            }
        }
        crate::prof::with(|c| {
            c.query_calls += 1;
            c.query_candidates += out.len() as u64;
        });
    }

    #[inline]
    pub fn query_tile_box(
        &self,
        min_tx: i32,
        min_ty: i32,
        max_tx: i32,
        max_ty: i32,
        mut f: impl FnMut(usize) -> bool,
    ) -> bool {
        let min_cx = (min_tx.max(0) as usize / CELL_SIZE).min(self.cell_w - 1);
        let max_cx = (max_tx.max(0) as usize / CELL_SIZE).min(self.cell_w - 1);
        let min_cy = (min_ty.max(0) as usize / CELL_SIZE).min(self.cell_h - 1);
        let max_cy = (max_ty.max(0) as usize / CELL_SIZE).min(self.cell_h - 1);
        for cy in min_cy..=max_cy {
            for cx in min_cx..=max_cx {
                for &idx in &self.cells[cy * self.cell_w + cx] {
                    if f(idx) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

// ============================================================================
// Genie Engine ObstructionMap (stat_obj.cpp:2708-2778, pathsys.cpp:156-179)
// ============================================================================

const OBSTRUCTION_SHIFT: [u8; 4] = [0, 2, 4, 6];
const OBSTRUCTION_MASK: [u8; 4] = [0xFC, 0xF3, 0xCF, 0x3F];

/// Bitmasks for checking vertical runs of `h + 1` subtiles starting at `top & 3`,
/// matching `ObstructionMasks[192]` in `game_globals.cpp` (combined into 64-bit LE words).
const OBSTRUCTION_MASKS_U64: [u64; 96] = {
    let mut table = [0u64; 96];
    let mut h = 0usize;
    while h < 24 {
        let bits = h + 1;
        let base_mask = if bits * 2 >= 64 {
            u64::MAX
        } else {
            (1u64 << (bits * 2)) - 1
        };
        let mut s = 0usize;
        while s < 4 {
            table[h * 4 + s] = base_mask << (s * 2);
            s += 1;
        }
        h += 1;
    }
    table
};

/// 1/4-tile packed 2-bit saturating obstruction grid (`0..=3`), column-major just
/// like `PathingSystem::obstructionValue`.
#[derive(Debug, Clone)]
pub struct ObstructionMap {
    pub width: usize,
    pub height: usize,
    sub_w: usize,
    sub_h: usize,
    col_stride: usize,
    cells: Vec<u8>,
    /// Count of non-mobile objects (`radius_z > 0`) anchored on each map tile, used to
    /// distinguish real entities (trees/bushes/buildings) from synthetic `map.set_blocked` walls.
    static_tile_count: Vec<u16>,
}

impl ObstructionMap {
    pub fn new(width: usize, height: usize) -> Self {
        let sub_w = width * 4;
        let sub_h = height * 4;
        // Pad each column with 8 extra zero bytes so unaligned u64::from_le_bytes reads never OOB.
        let col_stride = height + 8;
        Self {
            width,
            height,
            sub_w,
            sub_h,
            col_stride,
            cells: vec![0; sub_w * col_stride],
            static_tile_count: vec![0; width * height],
        }
    }

    pub fn clear(&mut self) {
        self.cells.fill(0);
        self.static_tile_count.fill(0);
    }

    /// Exact port of `RGE_Static_Object::addToObstructionMap` bounds calculation (`stat_obj.cpp:2716-2725`).
    #[inline]
    pub fn subtile_box(pos: Vec2, radius: f32) -> [i32; 4] {
        let min_x = (((pos.x - radius) * 4.0) as i32).max(0);
        let min_y = (((pos.y - radius) * 4.0) as i32).max(0);
        let max_x = ((pos.x + radius) * 4.0) as i32;
        let max_y = ((pos.y + radius) * 4.0) as i32;
        [min_x, min_y, max_x, max_y]
    }

    pub fn add_box(&mut self, b: [i32; 4]) {
        let min_x = b[0].max(0).min(self.sub_w as i32);
        let min_y = b[1].max(0).min(self.sub_h as i32);
        let max_x = b[2].max(0).min(self.sub_w as i32);
        let max_y = b[3].max(0).min(self.sub_h as i32);
        for x in min_x..max_x {
            let col_base = (x as usize) * self.col_stride;
            for y in min_y..max_y {
                let uy = y as usize;
                let byte_idx = col_base + (uy >> 2);
                let slot = uy & 3;
                let val = self.cells[byte_idx];
                let field = (val >> OBSTRUCTION_SHIFT[slot]) & 3;
                if field < 3 {
                    self.cells[byte_idx] =
                        (val & OBSTRUCTION_MASK[slot]) | ((field + 1) << OBSTRUCTION_SHIFT[slot]);
                }
            }
        }
    }

    pub fn remove_box(&mut self, b: [i32; 4]) {
        let min_x = b[0].max(0).min(self.sub_w as i32);
        let min_y = b[1].max(0).min(self.sub_h as i32);
        let max_x = b[2].max(0).min(self.sub_w as i32);
        let max_y = b[3].max(0).min(self.sub_h as i32);
        for x in min_x..max_x {
            let col_base = (x as usize) * self.col_stride;
            for y in min_y..max_y {
                let uy = y as usize;
                let byte_idx = col_base + (uy >> 2);
                let slot = uy & 3;
                let val = self.cells[byte_idx];
                let field = (val >> OBSTRUCTION_SHIFT[slot]) & 3;
                if field > 0 {
                    self.cells[byte_idx] =
                        (val & OBSTRUCTION_MASK[slot]) | ((field - 1) << OBSTRUCTION_SHIFT[slot]);
                }
            }
        }
    }

    #[inline]
    pub fn get(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 || x >= self.sub_w as i32 || y >= self.sub_h as i32 {
            return 0;
        }
        let ux = x as usize;
        let uy = y as usize;
        let val = self.cells[ux * self.col_stride + (uy >> 2)];
        (val >> OBSTRUCTION_SHIFT[uy & 3]) & 3
    }

    #[inline]
    pub fn add_static_tile(&mut self, tx: i32, ty: i32) {
        if tx >= 0 && ty >= 0 && (tx as usize) < self.width && (ty as usize) < self.height {
            let i = (ty as usize) * self.width + (tx as usize);
            self.static_tile_count[i] = self.static_tile_count[i].saturating_add(1);
        }
    }

    #[inline]
    pub fn remove_static_tile(&mut self, tx: i32, ty: i32) {
        if tx >= 0 && ty >= 0 && (tx as usize) < self.width && (ty as usize) < self.height {
            let i = (ty as usize) * self.width + (tx as usize);
            self.static_tile_count[i] = self.static_tile_count[i].saturating_sub(1);
        }
    }

    #[inline]
    pub fn has_static_object(&self, tx: i32, ty: i32) -> bool {
        tx >= 0
            && ty >= 0
            && (tx as usize) < self.width
            && (ty as usize) < self.height
            && self.static_tile_count[(ty as usize) * self.width + (tx as usize)] > 0
    }

    /// Fast 64-bit word check matching `ObstructionMasks` when `bottom - top - 1 < 24`.
    #[inline]
    pub fn box_obstructed_fast(&self, left: i32, top: i32, right: i32, bottom: i32) -> bool {
        let h = bottom - top - 1;
        if h < 0 {
            return false;
        }
        let l = left.max(0);
        let r = right.min(self.sub_w as i32);
        if l >= r {
            return false;
        }
        if h < 24 && top >= 0 && bottom <= self.sub_h as i32 {
            let mask_idx = (top & 3) as usize + (h as usize) * 4;
            let mask = OBSTRUCTION_MASKS_U64[mask_idx];
            if mask != 0 {
                let row_byte = (top as usize) >> 2;
                for col in l..r {
                    let off = (col as usize) * self.col_stride + row_byte;
                    let word = u64::from_le_bytes(self.cells[off..off + 8].try_into().unwrap());
                    if (word & mask) != 0 {
                        return true;
                    }
                }
                return false;
            }
        }
        let t = top.max(0);
        let b = bottom.min(self.sub_h as i32);
        for col in l..r {
            for row in t..b {
                if self.get(col, row) != 0 {
                    return true;
                }
            }
        }
        false
    }
}

// ============================================================================
// ZoneMap (zone_map.cpp)
// ============================================================================

/// 4-connected terrain zone map (`RGE_Zone_Map`) distinguishing disconnected landmasses.
#[derive(Debug, Clone)]
pub struct ZoneMap {
    width: usize,
    height: usize,
    zones: Vec<u16>,
}

impl ZoneMap {
    pub fn build(map: &TileMap) -> Self {
        let w = map.width;
        let h = map.height;
        let mut zones = vec![u16::MAX; w * h];
        let mut next_zone: u16 = 0;
        let mut queue = VecDeque::new();

        for y in 0..h {
            for x in 0..w {
                let idx = y * w + x;
                if zones[idx] != u16::MAX {
                    continue;
                }
                let is_water = map.terrain[idx].is_water();
                let z = next_zone;
                next_zone = next_zone.wrapping_add(1);
                if next_zone == u16::MAX {
                    next_zone = 0;
                }
                zones[idx] = z;
                queue.clear();
                queue.push_back((x, y));
                while let Some((cx, cy)) = queue.pop_front() {
                    let neighbors = [
                        (cx.wrapping_sub(1), cy, cx > 0),
                        (cx + 1, cy, cx + 1 < w),
                        (cx, cy.wrapping_sub(1), cy > 0),
                        (cx, cy + 1, cy + 1 < h),
                    ];
                    for (nx, ny, ok) in neighbors {
                        if !ok {
                            continue;
                        }
                        let ni = ny * w + nx;
                        if zones[ni] == u16::MAX && map.terrain[ni].is_water() == is_water {
                            zones[ni] = z;
                            queue.push_back((nx, ny));
                        }
                    }
                }
            }
        }
        Self {
            width: w,
            height: h,
            zones,
        }
    }

    #[inline]
    pub fn zone_at(&self, tx: i32, ty: i32) -> u16 {
        if tx < 0 || ty < 0 || tx >= self.width as i32 || ty >= self.height as i32 {
            return u16::MAX;
        }
        self.zones[(ty as usize) * self.width + (tx as usize)]
    }

    /// Exact port of `RGE_Zone_Map::withinRange` (`zone_map.cpp:243-276`).
    pub fn within_range(&self, start_zone: u16, goal: (i32, i32), range: f32) -> bool {
        let ir = range as i32;
        let min_x = (goal.0 - ir).max(0);
        let min_y = (goal.1 - ir).max(0);
        let max_x = (goal.0 + ir).min(self.width as i32 - 1);
        let max_y = (goal.1 + ir).min(self.height as i32 - 1);

        for x in min_x..=max_x {
            let dx = goal.0 - x;
            for y in min_y..=max_y {
                let dy = goal.1 - y;
                let dist = ((dx * dx + dy * dy) as f32).sqrt();
                if dist <= range && self.zones[(y as usize) * self.width + (x as usize)] == start_zone
                {
                    return true;
                }
            }
        }
        false
    }
}

// ============================================================================
// Genie Engine PathingSystem (pathsys.cpp)
// ============================================================================

/// Facet skip bitmasks pruning backward 3 facets (`FacetSkipMask[9]` in `game_globals.cpp`).
const FACET_SKIP_MASK: [u8; 9] = [56, 112, 224, 193, 131, 7, 14, 28, 0];

/// Direction offsets matching Genie facet order: 0=NW, 1=N, 2=NE, 3=E, 4=SE, 5=S, 6=SW, 7=W.
const DIR_DX: [i32; 8] = [-1, 0, 1, 1, 1, 0, -1, -1];
const DIR_DY: [i32; 8] = [-1, -1, -1, 0, 1, 1, 1, 0];
const STEP_COST: [i32; 8] = [22, 16, 22, 16, 22, 16, 22, 16];

/// `DiagionalDistance[256]`: `(int)(0.5 + k * 1.4142 * 16.0)` (`pathsys.cpp:62`).
const DIAGONAL_DISTANCE: [i32; 256] = {
    let mut table = [0i32; 256];
    let mut k = 0usize;
    while k < 256 {
        table[k] = (0.5_f64 + (k as f64) * 1.4142_f64 * 16.0_f64) as i32;
        k += 1;
    }
    table
};

#[derive(Debug, Clone, Copy)]
struct HeapNode {
    x: i16,
    y: i16,
    total: i32,
}

#[derive(Debug, Clone)]
pub struct TilePathParams {
    pub start_pos: Vec2,
    pub goal_tile: (i32, i32),
    pub radius: f32,
    pub action_range: f32,
    /// Inclusive `[min_x, min_y, max_x, max_y]` in 1/4-tile coordinates when moving to an entity.
    pub target_box: Option<[i32; 4]>,
    pub is_gaia: bool,
    pub is_computer: bool,
    pub copy_path: bool,
    pub check_collisions: bool,
    pub iteration_cap_override: Option<usize>,
}

/// Faithful port of Genie Engine `PathingSystem` (`pathsys.cpp`).
#[derive(Debug, Clone)]
pub struct PathingSystem {
    pub width: usize,
    pub height: usize,
    pub obstruction: ObstructionMap,
    facet: Vec<u8>,
    cost: Vec<i32>,
    current_facet_mask: u8,
    open_heap: Vec<HeapNode>,
    open_len: usize,
}

impl PathingSystem {
    pub fn new(width: usize, height: usize) -> Self {
        let len = width * height;
        let mut open_heap = Vec::with_capacity(1024);
        open_heap.push(HeapNode {
            x: 0,
            y: 0,
            total: -2_000_000_000,
        });
        Self {
            width,
            height,
            obstruction: ObstructionMap::new(width, height),
            facet: vec![0xFF; len],
            cost: vec![0; len],
            current_facet_mask: 0xF0,
            open_heap,
            open_len: 0,
        }
    }

    #[inline]
    fn estimate_distance_ordered(ax: i32, ay: i32, bx: i32, by: i32) -> i32 {
        let dx = (ax - bx).abs();
        let dy = (ay - by).abs();
        let (diagonal, straight) = if dx < dy { (dx, dy - dx) } else { (dy, dx - dy) };
        DIAGONAL_DISTANCE[(diagonal as usize).min(255)] + (straight << 4)
    }

    /// Terrain passability check integrating `TileMap.terrain` (water), synthetic
    /// `TileMap.blocked` walls, and real entity footprints (which use 1/4-tile `ObstructionMap`).
    #[inline]
    pub fn terrain_passable(&self, map: &TileMap, tx: i32, ty: i32) -> bool {
        map.idx(tx, ty).is_some_and(|i| {
            !map.terrain[i].is_water()
                && !(map.blocked[i] && self.obstruction.static_tile_count[i] == 0)
        })
    }

    /// Exact port of `PathingSystem::passable` (`pathsys.cpp:1029-1170`).
    /// Caller must temporarily remove `obj` from `self.obstruction` beforehand if `obj` is in it.
    pub fn passable(
        &self,
        map: &TileMap,
        new_x: f32,
        new_y: f32,
        radius: f32,
        check_terrain: bool,
    ) -> bool {
        if !new_x.is_finite()
            || !new_y.is_finite()
            || new_x < 0.0
            || new_y < 0.0
            || new_x >= self.width as f32
            || new_y >= self.height as f32
        {
            return false;
        }

        let cx_off = new_x - new_x.floor();
        let cy_off = new_y - new_y.floor();
        let ix = new_x.floor() as i32;
        let iy = new_y.floor() as i32;

        let mut min_x = ix * 4 - (((cx_off + 100.0) - radius) * -4.0) as i32 - 400;
        let mut min_y = iy * 4 - (((cy_off + 100.0) - radius) * -4.0) as i32 - 400;
        let max_x = ix * 4 - ((radius + cx_off + 100.0) * -4.0) as i32 - 400;
        let max_y = iy * 4 - ((radius + cy_off + 100.0) * -4.0) as i32 - 400;

        if min_x < 0 {
            min_x += 1;
        }
        if min_y < 0 {
            min_y += 1;
        }

        if check_terrain {
            let min_tx = min_x >> 2;
            let min_ty = min_y >> 2;
            let max_tx = max_x >> 2;
            let max_ty = max_y >> 2;
            if min_tx < 0
                || min_ty < 0
                || max_tx >= self.width as i32
                || max_ty >= self.height as i32
            {
                return false;
            }
            for ty in min_ty..=max_ty {
                for tx in min_tx..=max_tx {
                    if !self.terrain_passable(map, tx, ty) {
                        return false;
                    }
                }
            }
        }

        !self.obstruction.box_obstructed_fast(min_x, min_y, max_x, max_y)
    }

    #[inline]
    fn heap_push(&mut self, node: HeapNode) {
        self.open_len += 1;
        let idx = self.open_len;
        if idx >= self.open_heap.len() {
            self.open_heap.push(node);
        } else {
            self.open_heap[idx] = node;
        }
        let mut insert = idx;
        let mut parent = insert >> 1;
        while node.total < self.open_heap[parent].total {
            self.open_heap[insert] = self.open_heap[parent];
            insert = parent;
            parent >>= 1;
        }
        if insert != idx {
            self.open_heap[insert] = node;
        }
    }

    #[inline]
    fn heap_pop(&mut self) -> HeapNode {
        let top = self.open_heap[1];
        let last = self.open_heap[self.open_len];
        self.open_len -= 1;
        let count = self.open_len;
        if count >= 1 {
            let mut hole = 1usize;
            while hole * 2 <= count {
                let mut child = hole * 2;
                if child < count && self.open_heap[child + 1].total < self.open_heap[child].total {
                    child += 1;
                }
                if last.total <= self.open_heap[child].total {
                    break;
                }
                self.open_heap[hole] = self.open_heap[child];
                hole = child;
            }
            self.open_heap[hole] = last;
        }
        top
    }

    /// Reconstructs collinear-compressed waypoints (`copyPath`, `pathsys.cpp:1212-1347`),
    /// omitting the start tile so `out_path.is_empty()` matches `numberOfWaypoints() == 1`.
    fn reconstruct_path(
        &self,
        start_x: i32,
        start_y: i32,
        end_x: i32,
        end_y: i32,
        cx_off: f32,
        cy_off: f32,
        out_path: &mut Vec<Vec2>,
    ) {
        out_path.clear();
        let mut fx = end_x;
        let mut fy = end_y;
        let mut prev_facet: u8 = 0xFF;
        let mut steps = 0usize;
        let max_steps = self.width * self.height;

        loop {
            if fx == start_x && fy == start_y {
                break;
            }
            if steps >= max_steps {
                break;
            }
            steps += 1;
            let idx = (fy as usize) * self.width + (fx as usize);
            let facet_byte = self.facet[idx];
            if (facet_byte & 0xF8) != self.current_facet_mask {
                break;
            }
            let cur_facet = facet_byte & 7;
            if cur_facet != prev_facet {
                out_path.push(Vec2::new(fx as f32 + cx_off, fy as f32 + cy_off));
            }
            prev_facet = cur_facet;
            fx -= DIR_DX[cur_facet as usize];
            fy -= DIR_DY[cur_facet as usize];
            if fx < 0 || fy < 0 || fx >= self.width as i32 || fy >= self.height as i32 {
                break;
            }
        }
        out_path.reverse();
    }

    /// Exact port of `PathingSystem::findTilePath` (`pathsys.cpp:210-1014`).
    /// Caller must temporarily remove `currentObject` (and eligible moving/waiting
    /// `pathingGroupMembers` when `continueCounter >= 10`) from `self.obstruction`, and restore
    /// them right after this call returns.
    pub fn find_tile_path(
        &mut self,
        map: &TileMap,
        params: &TilePathParams,
        out_path: &mut Vec<Vec2>,
    ) -> bool {
        let _pt = crate::prof::PathTimer::new();
        out_path.clear();

        let sx = params.start_pos.x.floor() as i32;
        let sy = params.start_pos.y.floor() as i32;
        let (gx, gy) = params.goal_tile;
        let w = self.width as i32;
        let h = self.height as i32;

        if sx < 0 || sy < 0 || sx >= w || sy >= h || gx < 0 || gy < 0 || gx >= w || gy >= h {
            crate::prof::with(|c| c.path_empty += 1);
            return false;
        }

        if params.action_range > 1.0 {
            let est = Self::estimate_distance_ordered(gx, gy, sx, sy);
            if (est as f32) < params.action_range * 16.0 {
                return true;
            }
        }

        let (cx_off, cy_off) = if self.passable(map, sx as f32 + 0.5, sy as f32 + 0.5, params.radius, true) {
            (0.5_f32, 0.5_f32)
        } else {
            (
                (params.start_pos.x - params.start_pos.x.floor()).clamp(0.0, 0.999),
                (params.start_pos.y - params.start_pos.y.floor()).clamp(0.0, 0.999),
            )
        };

        if self.current_facet_mask >= 0xF0 {
            self.current_facet_mask = 0;
            self.facet.fill(0xFF);
        } else {
            self.current_facet_mask += 8;
        }

        let start_est = Self::estimate_distance_ordered(gx, gy, sx, sy);
        let start_idx = (sy as usize) * self.width + (sx as usize);
        self.cost[start_idx] = start_est;
        self.open_len = 0;
        self.heap_push(HeapNode {
            x: sx as i16,
            y: sy as i16,
            total: start_est,
        });
        let mut best_traversed_x = sx;
        let mut best_traversed_y = sy;
        let mut best_traversed_dist = start_est;

        let goal_tolerance = if params.action_range >= 1.0 {
            (params.action_range * 16.0) as i32
        } else {
            16
        };

        let rx = params.radius;
        let ry = params.radius;
        let fx = (cx_off + 100.0) - rx;
        let x_delta_left = (fx + 0.00005) as i32 - 100;
        let x_delta_right = (rx + cx_off + 100.000053) as i32 - 100;
        let fy = (cy_off + 100.0) - ry;
        let y_delta_up = (fy + 0.00005) as i32 - 100;
        let y_delta_down = (ry + cy_off + 100.000053) as i32 - 100;

        let x_delta_left4 = -400 - (fx * -4.0) as i32;
        let x_delta_right4 = -400 - ((rx + cx_off + 100.0) * -4.0) as i32;
        let y_delta_up4 = -400 - (fy * -4.0) as i32;
        let y_delta_down4 = -400 - ((ry + cy_off + 100.0) * -4.0) as i32;

        let ddx = gx - sx;
        let ddy = gy - sy;
        let dist_tiles = ((((ddx * ddx + ddy * ddy) as f64).sqrt()) * 16.0) as i32 / 16;
        let mut cap = if let Some(ov) = params.iteration_cap_override {
            ov
        } else if params.is_computer {
            ((dist_tiles * 2500) / 100).max(0) as usize
        } else {
            let mut c = if dist_tiles <= 10 {
                dist_tiles * 250
            } else {
                (dist_tiles * 2500) / 100
            };
            if params.is_gaia && c > 100 {
                c = 100;
            }
            c.max(0) as usize
        };
        cap = cap.min(20_000);

        let mut iterations = 0usize;

        while self.open_len > 0 {
            if iterations > cap {
                break;
            }
            let best = self.heap_pop();
            let bx = best.x as i32;
            let by = best.y as i32;
            let b_idx = (by as usize) * self.width + (bx as usize);
            if best.total > self.cost[b_idx] {
                continue;
            }

            let ex = gx - bx;
            let ey = gy - by;
            let current_est = ((((ex * ex + ey * ey) as f64).sqrt()) * 16.0) as i32;
            if current_est < goal_tolerance {
                if params.copy_path {
                    self.reconstruct_path(sx, sy, bx, by, cx_off, cy_off, out_path);
                }
                crate::prof::with(|c| c.path_expanded += iterations as u64);
                return true;
            }

            if current_est < best_traversed_dist {
                best_traversed_dist = current_est;
                best_traversed_x = bx;
                best_traversed_y = by;
            }

            let parent_facet_byte = self.facet[b_idx];
            let parent_facet = if (parent_facet_byte & 0xF8) == self.current_facet_mask {
                (parent_facet_byte & 7) as usize
            } else {
                8usize
            };
            let skip_mask = FACET_SKIP_MASK[parent_facet];
            let parent_cost = self.cost[b_idx];
            let old_h = Self::estimate_distance_ordered(gx, gy, bx, by);

            for i in 0..8usize {
                if (skip_mask & (1 << i)) != 0 {
                    continue;
                }
                let tx = bx + DIR_DX[i];
                let ty = by + DIR_DY[i];
                if tx < 0 || ty < 0 || tx >= w || ty >= h {
                    continue;
                }
                if tx == sx && ty == sy {
                    continue;
                }

                let new_h = Self::estimate_distance_ordered(gx, gy, tx, ty);
                let mut new_total = new_h + STEP_COST[i] + parent_cost - old_h;

                let t_idx = (ty as usize) * self.width + (tx as usize);
                let t_facet_byte = self.facet[t_idx];
                if (t_facet_byte & 0xF8) == self.current_facet_mask && self.cost[t_idx] <= new_total
                {
                    continue;
                }

                // Swept AABB from `best` to `temp` (`pathsys.cpp:620-721`).
                let mut min_scan_x = bx.min(tx) + x_delta_left;
                let max_scan_x = bx.max(tx) + x_delta_right;
                let mut min_scan_y = by.min(ty) + y_delta_up;
                let max_scan_y = by.max(ty) + y_delta_down;

                let mut min_x4 = bx.min(tx) * 4 + x_delta_left4;
                let max_x4 = bx.max(tx) * 4 + x_delta_right4;
                let mut min_y4 = by.min(ty) * 4 + y_delta_up4;
                let max_y4 = by.max(ty) * 4 + y_delta_down4;

                if min_scan_x < 0 {
                    min_scan_x += 1;
                }
                if min_scan_y < 0 {
                    min_scan_y += 1;
                }
                if min_x4 < 0 {
                    min_x4 += 1;
                }
                if min_y4 < 0 {
                    min_y4 += 1;
                }

                if min_scan_x < 0 || min_scan_y < 0 || max_scan_x >= w || max_scan_y >= h {
                    continue;
                }

                let mut terrain_ok = true;
                for row in min_scan_y..=max_scan_y {
                    for col in min_scan_x..=max_scan_x {
                        if col == sx && row == sy {
                            continue;
                        }
                        if !self.terrain_passable(map, col, row) {
                            terrain_ok = false;
                            break;
                        }
                    }
                    if !terrain_ok {
                        break;
                    }
                }
                if !terrain_ok {
                    continue;
                }

                let mut hit_target = false;
                if params.check_collisions && (max_y4 - min_y4 - 1) >= 0 {
                    match params.target_box {
                        Some(tb)
                            if min_x4 <= tb[2]
                                && max_x4 > tb[0]
                                && min_y4 <= tb[3]
                                && max_y4 > tb[1] =>
                        {
                            let mut blocked_other = false;
                            for col in min_x4..max_x4 {
                                for row in min_y4..max_y4 {
                                    if self.obstruction.get(col, row) != 0 {
                                        if col < tb[0] || col > tb[2] || row < tb[1] || row > tb[3] {
                                            blocked_other = true;
                                            break;
                                        }
                                        hit_target = true;
                                    }
                                }
                                if blocked_other {
                                    break;
                                }
                            }
                            if blocked_other {
                                continue;
                            }
                        }
                        _ => {
                            if self
                                .obstruction
                                .box_obstructed_fast(min_x4, min_y4, max_x4, max_y4)
                            {
                                continue;
                            }
                        }
                    }
                }

                let turn_cmp = if parent_facet == 8 { 0xFF } else { parent_facet };
                if i != turn_cmp {
                    new_total += 1;
                }

                if hit_target {
                    self.cost[t_idx] = 0;
                    self.facet[t_idx] = (i as u8) | self.current_facet_mask;
                    if params.copy_path {
                        self.reconstruct_path(sx, sy, tx, ty, cx_off, cy_off, out_path);
                    }
                    crate::prof::with(|c| c.path_expanded += iterations as u64 + 1);
                    return true;
                }

                self.cost[t_idx] = new_total;
                self.facet[t_idx] = (i as u8) | self.current_facet_mask;
                self.heap_push(HeapNode {
                    x: tx as i16,
                    y: ty as i16,
                    total: new_total,
                });
            }

            iterations += 1;
        }

        if params.copy_path {
            self.reconstruct_path(
                sx,
                sy,
                best_traversed_x,
                best_traversed_y,
                cx_off,
                cy_off,
                out_path,
            );
        }
        crate::prof::with(|c| {
            c.path_expanded += iterations as u64;
            if out_path.is_empty() {
                c.path_empty += 1;
            }
        });
        false
    }
}

/// Standalone A* path wrapper over `PathingSystem::find_tile_path` (used by unit tests
/// and `aoe-bench` micro-benchmark). Note that since no units live in this transient
/// `ObstructionMap`, every `map.blocked` tile acts as a terrain/static wall.
pub fn find_path(map: &TileMap, start: Vec2, goal: Vec2, max_nodes: usize) -> Vec<Vec2> {
    let mut sys = PathingSystem::new(map.width, map.height);
    let gx = (goal.x.floor() as i32).clamp(0, map.width as i32 - 1);
    let gy = (goal.y.floor() as i32).clamp(0, map.height as i32 - 1);
    let params = TilePathParams {
        start_pos: start,
        goal_tile: (gx, gy),
        radius: 0.25,
        action_range: 0.4,
        target_box: None,
        is_gaia: false,
        is_computer: false,
        copy_path: true,
        check_collisions: false,
        iteration_cap_override: Some(max_nodes),
    };
    let mut path = Vec::new();
    sys.find_tile_path(map, &params, &mut path);
    path
}
