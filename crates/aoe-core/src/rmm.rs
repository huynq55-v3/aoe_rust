//! Port of the original random map generator (`rmm_*.cpp`, `RGE_Map` helpers in `map.cpp`,
//! `check_placement` in `m_s_obj.cpp`), driven by the DAT random-map scripts.
//!
//! The port keeps the original control flow, the shared search map and the shared
//! `Map_Stack` node array (modelled as an index arena, so a node can sit in only one list at a
//! time and moving it unlinks it from the previous list, exactly as with the raw pointers).
//! All random numbers come from one `MsvcRand` stream in the original call order, including
//! the `seed = rand(); srand(seed)` that every object creation performs
//! (`RGE_Static_Object::setup`, `stat_obj.cpp:169`). Known original bugs are kept and marked.

use crate::sim::MsvcRand;
use aoe_assets::{DatFile, DatRandomMap, DatUnit};
use std::collections::HashMap;

const NIL: u32 = u32::MAX;

/// TRIBE_Game map types (`tribegam.h`); also the index into `DatFile::random_maps`.
pub mod map_type {
    pub const ALL_WATER: u8 = 0;
    pub const MOSTLY_WATER: u8 = 1;
    pub const WATER_AND_LAND: u8 = 2;
    pub const ALL_LAND: u8 = 4;
    pub const CONTINENTAL: u8 = 5;
    pub const LAKE: u8 = 6;
    pub const HILLY: u8 = 7;
    pub const ISTHMAS: u8 = 8;
}

/// One player slot (player id = index + 1).
#[derive(Debug, Clone, Copy)]
pub struct RmmPlayer {
    pub civ_index: usize,
    /// Lobby team (1 = no team).
    pub team: u8,
}

pub struct RmmParams<'a> {
    pub dat: &'a DatFile,
    pub size: i32,
    pub map_type: u8,
    pub players: &'a [RmmPlayer],
    /// `random_map_seed` passed to `map_generate2`.
    pub seed: u32,
    /// `!randomizePositions()`: allies are moved next to each other (`add_land_module`).
    pub fixed_positions: bool,
    /// Random (non-campaign) game: `TRIBE_World::new_game` then adds 5 artifacts and/or 5
    /// ruins, each with a 50% chance (`tworld.cpp:729`).
    pub random_game: bool,
}

#[derive(Debug, Clone)]
pub struct RmmObject {
    pub master_id: i16,
    pub owner: u8,
    pub x: f32,
    pub y: f32,
    /// False once destroyed (`destroy_obj`: pending removal).
    pub alive: bool,
}

#[derive(Debug, Clone)]
pub struct RmmMap {
    pub width: usize,
    pub height: usize,
    /// DAT terrain id per tile (row-major).
    pub terrain: Vec<u8>,
    /// Tile height (`RGE_Tile::height`).
    pub heights: Vec<u8>,
    pub objects: Vec<RmmObject>,
    /// Land origin of every player (after the team swap).
    pub land_origins: Vec<(i32, i32)>,
    /// `rand()` state check value after generation (`map.cpp:1509`).
    pub after_rand: i32,
    /// Artifacts / ruins placed for the standard victory (`TRIBE_World::artifact_count`,
    /// `ruin_count`): 5 or 0.
    pub artifact_count: u32,
    pub ruin_count: u32,
}

#[derive(Debug, Clone, Copy)]
struct Node {
    x: i32,
    y: i32,
    cost: f32,
    tot: f32,
    next: u32,
    prev: u32,
}

#[derive(Debug, Clone, Copy, Default)]
struct LandLine {
    land_size: i32,
    terrain_type: i32,
    x: i32,
    y: i32,
    base_size: i32,
    area: i32,
    zone: u8,
    clumpiness: i32,
    wall: [i32; 4],
    wall_fade: u8,
}

#[derive(Debug, Clone)]
struct LandInfo {
    land: Vec<LandLine>,
    land_num: i32,
    base_terrain: u8,
    wall: [i32; 4],
    wall_fade: u8,
}

#[derive(Debug, Clone, Copy, Default)]
struct HotSpot {
    x: i32,
    y: i32,
    radius: i32,
    fade: i32,
}

#[derive(Debug, Clone, Copy, Default)]
struct TerrainLine {
    terrain_size: i32,
    terrain_type: i32,
    clumps: i32,
    spacing: i32,
    base_terrain_type: i32,
    clumpiness: i32,
    avoid_hot_spots: i32,
}

#[derive(Debug, Clone, Copy, Default)]
struct ElevLine {
    elevation_size: i32,
    elevation: i32,
    clumps: i32,
    spacing: i32,
    base_elevation: i32,
    base_terrain_type: i32,
}

#[derive(Debug, Clone, Copy, Default)]
struct ObjLine {
    obj_id: i32,
    terrain: i32,
    group_flag: u8,
    scale_flag: u8,
    per_group: i32,
    variance: i32,
    groups: i32,
    group_area: i32,
    player_id: i32,
    land_id: i32,
    inner: i32,
    outer: i32,
    exclusion: i32,
}

#[derive(Debug, Clone, Copy, Default)]
struct LandPoint {
    x: i32,
    y: i32,
    id: i32,
    player_id: i32,
}

#[derive(Debug, Clone, Default)]
struct CliffInfo {
    number: i32,
    average_size: i32,
    size_variance: i32,
    terrain_spacing: i32,
    cliff_spacing: i32,
    hot_spots: Vec<(i32, i32, i32)>,
}

/// Map-generation state: the `RGE_Map` tiles, the shared module resources and the objects.
struct Gen<'a> {
    dat: &'a DatFile,
    w: i32,
    h: i32,
    terr: Vec<u8>,
    hgt: Vec<u8>,
    ttype: Vec<u8>,
    search: Vec<u8>,
    nodes: Vec<Node>,
    rand: MsvcRand,
    /// DAT civ index per player id (0 = Gaia).
    civ: Vec<usize>,
    objs: Vec<RmmObject>,
    tile_objs: Vec<Vec<u32>>,
    zone_cache: HashMap<i16, Vec<u8>>,
}

impl<'a> Gen<'a> {
    // ---------------------------------------------------------------- basics

    #[inline]
    fn ti(&self, x: i32, y: i32) -> usize {
        (y * self.w + x) as usize
    }
    #[inline]
    fn s(&self, x: i32, y: i32) -> u8 {
        self.search[self.ti(x, y)]
    }
    #[inline]
    fn set_s(&mut self, x: i32, y: i32, v: u8) {
        let i = self.ti(x, y);
        self.search[i] = v;
    }
    #[inline]
    fn t(&self, x: i32, y: i32) -> u8 {
        self.terr[self.ti(x, y)]
    }
    #[inline]
    fn set_t(&mut self, x: i32, y: i32, v: u8) {
        let i = self.ti(x, y);
        self.terr[i] = v & 0x1f;
    }
    #[inline]
    fn ht(&self, x: i32, y: i32) -> u8 {
        self.hgt[self.ti(x, y)]
    }
    #[inline]
    fn rnd(&mut self) -> i32 {
        self.rand.rand()
    }

    fn master(&self, player: usize, id: i32) -> Option<&'a DatUnit> {
        if id < 0 || id > i16::MAX as i32 {
            return None;
        }
        let civ = *self.civ.get(player)?;
        self.dat.civs.get(civ)?.units.get(&(id as i16))
    }

    fn tile_set(&self, terrain: u8) -> Option<&'a aoe_assets::DatTileSet> {
        self.dat.tile_sets.get(terrain as usize)
    }

    // ---------------------------------------------------------------- Map_Stack arena

    fn node(&self, x: i32, y: i32) -> u32 {
        (y * self.w + x) as u32
    }

    fn new_head(&mut self) -> u32 {
        self.nodes.push(Node { x: -1, y: -1, cost: 0.0, tot: 0.0, next: NIL, prev: NIL });
        (self.nodes.len() - 1) as u32
    }

    /// `init_stack`.
    fn init_stack(&mut self, h: u32) {
        self.nodes[h as usize] = Node { x: -1, y: -1, cost: 0.0, tot: 0.0, next: NIL, prev: NIL };
    }

    /// `deinit_stack`: only cuts the head off; the nodes stay chained to each other.
    fn deinit_stack(&mut self, h: u32) {
        let n = self.nodes[h as usize].next;
        if n != NIL {
            self.nodes[n as usize].prev = NIL;
            self.nodes[h as usize].next = NIL;
        }
    }

    fn remove_node(&mut self, n: u32) {
        let Node { next, prev, .. } = self.nodes[n as usize];
        if prev != NIL {
            self.nodes[prev as usize].next = next;
        }
        if next != NIL {
            self.nodes[next as usize].prev = prev;
        }
        self.nodes[n as usize].next = NIL;
        self.nodes[n as usize].prev = NIL;
    }

    fn add_node(&mut self, stack: u32, n: u32) {
        if self.nodes[n as usize].next != NIL || self.nodes[n as usize].prev != NIL {
            self.remove_node(n);
        }
        let next = self.nodes[stack as usize].next;
        self.nodes[n as usize].prev = stack;
        self.nodes[n as usize].next = next;
        if next != NIL {
            self.nodes[next as usize].prev = n;
        }
        self.nodes[stack as usize].next = n;
    }

    /// `push_stack`: sorted insert by `tot_cost` (ties go in front).
    fn push(&mut self, stack: u32, x: i32, y: i32, cost: f32, tot: f32) {
        let n = self.node(x, y);
        self.remove_node(n);
        let mut cur = self.nodes[stack as usize].next;
        if cur != NIL && self.nodes[cur as usize].tot < tot {
            let mut prev;
            loop {
                prev = cur;
                cur = self.nodes[cur as usize].next;
                if cur == NIL || self.nodes[cur as usize].tot >= tot {
                    break;
                }
            }
            self.add_node(prev, n);
        } else {
            self.add_node(stack, n);
        }
        self.nodes[n as usize].cost = cost;
        self.nodes[n as usize].tot = tot;
    }

    fn pop(&mut self, stack: u32) -> Option<(i32, i32, f32)> {
        let n = self.nodes[stack as usize].next;
        if n == NIL {
            return None;
        }
        let Node { x, y, cost, .. } = self.nodes[n as usize];
        self.remove_node(n);
        Some((x, y, cost))
    }

    fn clear_stack(&mut self) {
        for i in 0..(self.w * self.h) as usize {
            self.nodes[i].next = NIL;
            self.nodes[i].prev = NIL;
        }
    }

    /// `randomize_stack`. `rand()*100/0x7fff` can be 100, one past `sub_stacks[100]` in the
    /// original (undefined); such nodes are dropped here.
    fn randomize_stack(&mut self, stack: u32) {
        let subs: Vec<u32> = (0..101).map(|_| self.new_head()).collect();
        for _ in 0..2 {
            while self.nodes[stack as usize].next != NIL {
                let j = (self.rnd() * 100 / 0x7fff) as usize;
                let n = self.nodes[stack as usize].next;
                self.add_node(subs[j], n);
            }
            let mut j = 0;
            while j < 100 {
                while self.nodes[subs[j] as usize].next != NIL
                    || self.nodes[subs[j + 1] as usize].next != NIL
                {
                    let a = self.nodes[subs[j] as usize].next;
                    if a != NIL {
                        self.add_node(stack, a);
                    }
                    let b = self.nodes[subs[j + 1] as usize].next;
                    if b != NIL {
                        self.add_node(stack, b);
                    }
                }
                j += 2;
            }
        }
    }

    // ---------------------------------------------------------------- RGE_Map helpers

    /// `RGE_Map::get_terrain`.
    fn get_terrain(&self, x: i32, y: i32) -> u8 {
        let t = self.t(x, y);
        match self.tile_set(t) {
            Some(ts) if ts.loaded != 0 || ts.terrain_to_draw >= 0 => t,
            _ => 0,
        }
    }

    /// `RGE_Map::get_tile_type`.
    fn get_tile_type(&self, col: i32, row: i32) -> u8 {
        let (w, h) = (self.w, self.h);
        let c = self.ht(col, row) as i32;
        let (cp1, cm1) = (c + 1, c - 1);
        let nw = if row > 0 && col < w - 1 { self.ht(col + 1, row - 1) as i32 } else { c };
        let n = if row > 0 { self.ht(col, row - 1) as i32 } else { c };
        let e = if col < w - 1 { self.ht(col + 1, row) as i32 } else { c };
        let sw = if col > 0 && row < h - 1 { self.ht(col - 1, row + 1) as i32 } else { c };
        let wv = if col > 0 { self.ht(col - 1, row) as i32 } else { c };
        let s = if row < h - 1 { self.ht(col, row + 1) as i32 } else { c };
        let ne = if row > 0 && col > 0 { self.ht(col - 1, row - 1) as i32 } else { c };
        let se = if row < h - 1 && col < w - 1 { self.ht(col + 1, row + 1) as i32 } else { c };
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

    /// `RGE_Map::set_elev(.., set_flag 0)`: refresh tile types around the area.
    fn refresh_tile_types(&mut self, x1: i32, y1: i32, x2: i32, y2: i32) {
        let (x1, y1) = ((x1 - 1).max(0), (y1 - 1).max(0));
        let (x2, y2) = ((x2 + 1).min(self.w - 1), (y2 + 1).min(self.h - 1));
        for row in y1..=y2 {
            for col in x1..=x2 {
                let tt = self.get_tile_type(col, row);
                let i = self.ti(col, row);
                self.ttype[i] = tt;
            }
        }
    }

    /// Area `RGE_Map::set_terrain(obj_owner, .., set_flag, delete_obj)`; `gaia_objects` is
    /// `obj_owner != 0` (Gaia).
    #[allow(clippy::too_many_arguments)]
    fn set_terrain_area(
        &mut self,
        gaia_objects: bool,
        mut c1: i32,
        mut r1: i32,
        mut c2: i32,
        mut r2: i32,
        terrain: u8,
        set_flag: bool,
        delete_obj: bool,
    ) {
        let Some(ts) = self.tile_set(terrain) else { return };
        if ts.loaded == 0 {
            let ttd = ts.terrain_to_draw;
            if ttd < 0 || self.tile_set(ttd as u8).is_none_or(|t| t.loaded != 1) {
                return;
            }
        }
        if r1 > r2 {
            std::mem::swap(&mut r1, &mut r2);
        }
        if c1 > c2 {
            std::mem::swap(&mut c1, &mut c2);
        }
        r1 = r1.max(0);
        r2 = r2.min(self.h - 1);
        c1 = c1.max(0);
        c2 = c2.min(self.w - 1);
        if set_flag || gaia_objects {
            for row in r1..=r2 {
                for col in c1..=c2 {
                    let tt = self.ttype[self.ti(col, row)] as usize;
                    if ts.tile_counts.get(tt).copied().unwrap_or(0) > 0 {
                        let old = self.t(col, row);
                        if old != terrain && set_flag {
                            self.set_t(col, row, terrain);
                        }
                        if gaia_objects {
                            self.create_terrain_object(row, col, old as i32, delete_obj);
                        }
                    }
                }
            }
        }
    }

    /// Single-tile `RGE_Map::set_terrain(gworld, col, row, terrain, 0, 0)` (Gaia exists).
    fn set_terrain_tile(&mut self, col: i32, row: i32, terrain: u8) {
        let old = self.t(col, row);
        if old != terrain {
            self.set_t(col, row, terrain);
            self.clear_terrain_object(row, col, old as i32);
            self.place_terrain_object(row, col);
        }
    }

    /// `obj_types[index]` read the way the original loop does (index may equal
    /// `num_obj_type`, which for 30 reads `obj_density[0]`).
    fn obj_type_at(&self, terrain: u8, index: i32) -> i16 {
        let Some(ts) = self.tile_set(terrain) else { return -1 };
        let i = index as usize;
        if i < 30 { ts.obj_types[i] } else { ts.obj_density.get(i - 30).copied().unwrap_or(-1) }
    }

    fn old_terrain_has(&self, old: i32, obj: i16) -> bool {
        let Some(ts) = self.tile_set(old as u8) else { return false };
        let mut index = ts.num_obj_type as i32;
        while index >= 0 {
            if self.obj_type_at(old as u8, index) == obj {
                return true;
            }
            index -= 1;
        }
        false
    }

    /// `RGE_Map::clear_terrain_object(.., old_terrain, delete_obj 1, 0, 0)`.
    fn clear_terrain_object(&mut self, row: i32, col: i32, old: i32) {
        let ti = self.ti(col, row);
        let list = self.tile_objs[ti].clone();
        for oi in list {
            let o = self.objs[oi as usize].clone();
            if !o.alive || o.master_id == 0 {
                continue;
            }
            if self.old_terrain_has(old, o.master_id) {
                self.objs[oi as usize].alive = false;
            } else if let Some(m) = self.master(o.owner as usize, o.master_id as i32)
                && self.check_placement(m, o.x, o.y, true, true, false, false) != 0
            {
                self.objs[oi as usize].alive = false;
            }
        }
    }

    /// Placement half shared by `place_terrain_object` (FillFlag 0) and
    /// `create_terrain_object`. `flag_center` selects which flag means "tile centre".
    fn spawn_terrain_objects(&mut self, row: i32, col: i32, create_variant: bool) {
        let terrain = self.get_terrain(col, row);
        let Some(ts) = self.tile_set(terrain) else { return };
        let end_i = ts.num_obj_type as i32;
        let (mut x, mut y) = (0.0f32, 0.0f32);
        for i in 0..end_i.clamp(0, 30) as usize {
            let ty = ts.obj_types[i];
            if ty == -1 {
                continue;
            }
            let Some(m) = self.master(0, ty as i32) else { continue };
            let mut density = ts.obj_density[i] as i32;
            let flag = ts.obj_placement_flag[i];
            if density <= 0 {
                continue;
            }
            let mut left = density;
            loop {
                let random_pos = if create_variant { flag == 0 } else { flag == 0 };
                if random_pos {
                    x = col as f32 - self.rnd() as f32 * -3.051851e-05f32;
                    y = row as f32 - self.rnd() as f32 * -3.051851e-05f32;
                } else if !create_variant || flag == 1 {
                    x = col as f32 + 0.5;
                    y = row as f32 + 0.5;
                }
                let place = if density >= 1000 {
                    true
                } else {
                    self.rnd() * 1000 / 0x7fff < left
                };
                if place && self.check_placement(m, x, y, true, true, false, true) == 0 {
                    self.make_new_obj(0, ty as i32, x, y);
                }
                density -= 1000;
                left -= 1000;
                if density <= 0 {
                    break;
                }
            }
        }
    }

    fn place_terrain_object(&mut self, row: i32, col: i32) {
        self.spawn_terrain_objects(row, col, false);
    }

    /// `RGE_Map::create_terrain_object(gaia, .., old_terrain, delete_obj, -1, -1)`.
    fn create_terrain_object(&mut self, row: i32, col: i32, old: i32, _delete_obj: bool) {
        let terrain = self.get_terrain(col, row);
        let end_i = self.tile_set(terrain).map_or(0, |t| t.num_obj_type);
        if end_i <= 0 {
            return;
        }
        let ti = self.ti(col, row);
        let list = self.tile_objs[ti].clone();
        for oi in list {
            let o = &self.objs[oi as usize];
            if o.owner == 0 && o.alive && old >= 0 && self.old_terrain_has(old, o.master_id) {
                self.objs[oi as usize].alive = false;
            }
        }
        self.spawn_terrain_objects(row, col, true);
    }

    /// `RGE_Master_Static_Object::check_placement(player, col, row, 0, check_vis 0,
    /// check_flat, _, construction_radius_flag, can_be_built_on_flag, check_objects)`.
    #[allow(clippy::too_many_arguments)]
    fn check_placement(
        &self,
        m: &DatUnit,
        col: f32,
        row: f32,
        check_flat: bool,
        construction: bool,
        can_flag: bool,
        check_objects: bool,
    ) -> u8 {
        let se = &m.static_ext;
        let table = self.dat.terrain_restrictions.get(se.terrain.max(0) as usize);
        let (rx, ry) = if construction { se.construction_radius } else { m.collision_size };
        let min_x = col - rx;
        let max_x = col + rx - 0.001;
        let min_y = row - ry;
        let max_y = row + ry - 0.001;
        if !(min_x >= 0.0) || !(max_x < self.w as f32) || !(min_y >= 0.0) || !(max_y < self.h as f32)
        {
            return 7;
        }
        let (x1, x2, y1, y2) = (min_x as i32, max_x as i32, min_y as i32, max_y as i32);
        let (mut ex1, mut ex2, mut ey1, mut ey2) = (x1, x2, y1, y2);
        let [c1, c2] = se.center_tile_req;
        if c1 >= 0 || c2 >= 0 {
            let (cx, cy) = (col as i32, row as i32);
            let ct = self.t(cx, cy) as i16;
            if ct != c1 && ct != c2 {
                return 1;
            }
            (ex1, ex2, ey1, ey2) = (cx, cx, cy, cy);
        }
        let [t1, t2] = se.tile_req;
        if t1 >= 0 || t2 >= 0 {
            let (mut r1, mut r2) = (false, false);
            let mut see = |t: u8| {
                if t as i16 == t1 {
                    r1 = true;
                }
                if t as i16 == t2 {
                    r2 = true;
                }
            };
            if ey1 - 1 >= 0 {
                for x in ex1..=ex2 {
                    see(self.t(x, ey1 - 1));
                }
            }
            if ex2 + 1 < self.w {
                for y in ey1..=ey2 {
                    see(self.t(ex2 + 1, y));
                }
            }
            if ey2 + 1 < self.h {
                for x in ex1..=ex2 {
                    see(self.t(x, ey2 + 1));
                }
            }
            if ex1 - 1 >= 0 {
                for y in ey1..=ey2 {
                    see(self.t(ex1 - 1, y));
                }
            }
            if !r1 && !r2 {
                return 1;
            }
        }
        for x in x1..=x2 {
            for y in y1..=y2 {
                let t = self.t(x, y) as usize;
                let pass = table.and_then(|r| r.get(t)).copied().unwrap_or(0.0);
                if !(pass > 0.0) {
                    return 2;
                }
                if check_flat {
                    let tt = self.ttype[self.ti(x, y)];
                    if se.elevation_flag == 1 {
                        if !matches!(tt, 0 | 5 | 6 | 7 | 8) {
                            return 3;
                        }
                    } else if se.elevation_flag == 2 && tt != 0 {
                        return 3;
                    }
                }
            }
        }
        if !(rx > 0.0) && !(ry > 0.0) {
            return 0;
        }
        let omin_x = ((col - 3.0) as i32).max(0);
        let omin_y = ((row - 3.0) as i32).max(0);
        let omax_x = ((col + 3.0) as i32).min(self.w - 1);
        let omax_y = ((row + 3.0) as i32).min(self.h - 1);
        let rz = se.radius_z;
        if check_objects && (can_flag || rz > 0.0) && omin_y <= omax_y {
            for yi in omin_y..=omax_y {
                for xi in omin_x..=omax_x {
                    for &oi in &self.tile_objs[self.ti(xi, yi)] {
                        let o = &self.objs[oi as usize];
                        if !o.alive {
                            continue;
                        }
                        let Some(om) = self.master(o.owner as usize, o.master_id as i32) else {
                            continue;
                        };
                        if can_flag && om.static_ext.can_be_built_on == 1 && se.can_be_built_on == 0 {
                            continue;
                        }
                        let (orx, ory) = om.collision_size;
                        let orz = om.static_ext.radius_z;
                        if orx > 0.0 && ory > 0.0 && ((orz > 0.0 && rz > 0.0) || (!(orz > 0.0) && !(rz > 0.0)))
                        {
                            let dy = (o.y - row).abs();
                            let dx = (o.x - col).abs();
                            if !(dx >= orx + rx) && !(dy >= ory + ry) {
                                return 6;
                            }
                        }
                    }
                }
            }
        }
        0
    }

    /// `master->make_new_obj`: register the object and run the creation side effects that
    /// touch the random stream.
    fn make_new_obj(&mut self, player: usize, id: i32, x: f32, y: f32) -> Option<usize> {
        let m = self.master(player, id)?;
        let idx = self.objs.len();
        self.objs.push(RmmObject { master_id: id as i16, owner: player as u8, x, y, alive: true });
        let ti = self.ti((x as i32).clamp(0, self.w - 1), (y as i32).clamp(0, self.h - 1));
        self.tile_objs[ti].push(idx as u32);
        // RGE_Static_Object::setup: seed = rand(); ...; srand(seed).
        let seed = self.rnd();
        self.rand.srand(seed as u32);
        // RGE_Moving_Object::setup: random facing (moving, action, combat, building).
        if matches!(m.unit_type, 30 | 40 | 50 | 60 | 70 | 80)
            && m.standing_graphic >= 0
            && let Some(g) = self.dat.graphics.get(&(m.standing_graphic as u16))
            && g.flags & 2 != 0
            && g.angle_count > 1
        {
            self.rnd();
        }
        // TRIBE_Building_Object::setup (`t_b_obj.cpp:159`).
        if m.unit_type == 80 {
            self.check_destructables(player, id, x, y);
        }
        Some(idx)
    }

    /// `TRIBE_Player::make_new_object(.., build_all_the_way = 1)`.
    fn make_new_object(&mut self, player: usize, id: i32, x: f32, y: f32) {
        if self.make_new_obj(player, id, x, y).is_none() {
            return;
        }
        self.check_destructables(player, id, x, y);
        if self.master(player, id).is_some_and(|m| m.unit_type == 80) {
            // build(10000) -> set_object_state(ACTIVE): seed = rand(); srand(seed).
            let seed = self.rnd();
            self.rand.srand(seed as u32);
        }
    }

    /// `TRIBE_World::check_destructables(.., delete_flag 0)`.
    fn check_destructables(&mut self, player: usize, id: i32, col: f32, row: f32) {
        let Some(m) = self.master(player, id) else { return };
        let (rx, ry) = m.collision_size;
        if !(rx > 0.0 || ry > 0.0) {
            return;
        }
        let x_min = ((col - 3.0) as i32).max(0);
        let y_min = ((row - 3.0) as i32).max(0);
        let x_max = ((col + 3.0) as i32).min(self.w - 1);
        let y_max = ((row + 3.0) as i32).min(self.h - 1);
        for r in y_min..=y_max {
            for c in x_min..=x_max {
                let list = self.tile_objs[self.ti(c, r)].clone();
                for oi in list {
                    let o = self.objs[oi as usize].clone();
                    if !o.alive || o.master_id as i32 == id {
                        continue;
                    }
                    let Some(om) = self.master(o.owner as usize, o.master_id as i32) else {
                        continue;
                    };
                    if om.static_ext.can_be_built_on != 0 {
                        let (dx, dy) = ((o.x - col).abs(), (o.y - row).abs());
                        if dx < om.collision_size.0 + rx && dy < om.collision_size.1 + ry {
                            self.objs[oi as usize].alive = false;
                        }
                    }
                }
            }
        }
    }

    /// `RGE_Map::clean_terrain`.
    fn clean_terrain(&mut self, mut x1: i32, mut y1: i32, mut x2: i32, mut y2: i32, rep: u8) {
        let (w, h) = (self.w, self.h);
        x1 = x1.max(0);
        y1 = y1.max(0);
        x2 = x2.min(w - 1);
        y2 = y2.min(h - 1);
        loop {
            let mut change = false;
            if x1 > 0 {
                x1 -= 1;
            }
            if y1 > 0 {
                y1 -= 1;
            }
            if x2 < w - 1 {
                x2 += 1;
            }
            if y2 < h - 1 {
                y2 += 1;
            }
            for pass in 0..2 {
                for row in y1..=y2 {
                    for col in x1..=x2 {
                        if self.t(col, row) == rep {
                            continue;
                        }
                        let is = |c: i32, r: i32| self.t(c, r) == rep;
                        let n = row > 0 && is(col, row - 1);
                        let s = row < h - 1 && is(col, row + 1);
                        let wv = col > 0 && is(col - 1, row);
                        let e = col < w - 1 && is(col + 1, row);
                        let (mut nw, mut ne, mut sw, mut se) = (false, false, false, false);
                        if pass == 1 {
                            if row > 0 {
                                nw = col > 0 && is(col - 1, row - 1);
                                ne = col < w - 1 && is(col + 1, row - 1);
                            }
                            if row < h - 1 {
                                sw = col > 0 && is(col - 1, row + 1);
                                se = col < w - 1 && is(col + 1, row + 1);
                            }
                        }
                        let mut fix = false;
                        if pass == 0 {
                            fix = (n && s) || (e && wv);
                        } else {
                            if nw && ((ne && !n) || (e && !ne) || (sw && !wv) || (s && !sw) || (se && !s && !e)) {
                                fix = true;
                            }
                            if ne && !fix && ((nw && !n) || (wv && !nw) || (se && !e) || (s && !se) || (sw && !wv && !s)) {
                                fix = true;
                            }
                            if se && !fix && ((ne && !e) || (n && !ne) || (sw && !s) || (wv && !sw) || (nw && !wv && !n)) {
                                fix = true;
                            }
                            if sw && !fix && ((nw && !wv) || (n && !nw) || (se && !s) || (e && !se) || (ne && !e && !n)) {
                                fix = true;
                            }
                        }
                        if fix {
                            self.set_terrain_tile(col, row, rep);
                            change = true;
                        }
                    }
                }
            }
            if !change {
                return;
            }
        }
    }

    /// Neighbour heights of `(col,row)` higher than `cur`: nw, n, ne, e, se, s, sw, w.
    fn higher(&self, col: i32, row: i32, cur: u8) -> [bool; 8] {
        let (w, h) = (self.w, self.h);
        let hi = |c: i32, r: i32| self.ht(c, r) > cur;
        let n = row > 0 && hi(col, row - 1);
        let s = row < h - 1 && hi(col, row + 1);
        let wv = col > 0 && hi(col - 1, row);
        let e = col < w - 1 && hi(col + 1, row);
        let (mut nw, mut ne, mut sw, mut se) = (false, false, false, false);
        if row > 0 {
            nw = col > 0 && hi(col - 1, row - 1);
            ne = col < w - 1 && hi(col + 1, row - 1);
        }
        if row < h - 1 {
            sw = col > 0 && hi(col - 1, row + 1);
            se = col < w - 1 && hi(col + 1, row + 1);
        }
        [nw, n, ne, e, se, s, sw, wv]
    }

    const NB: [(i32, i32); 8] = [(-1, -1), (0, -1), (1, -1), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0)];

    fn level_or_raise(&mut self, col: i32, row: i32, cur: u8, eh: u8, mask: [bool; 8]) {
        if cur >= eh {
            for (k, &(dx, dy)) in Self::NB.iter().enumerate() {
                if mask[k] {
                    let i = self.ti(col + dx, row + dy);
                    self.hgt[i] = cur;
                }
            }
        } else {
            let i = self.ti(col, row);
            self.hgt[i] = cur + 1;
        }
    }

    /// `RGE_Map::preclean_elevation`.
    fn preclean_elevation(&mut self, mut x1: i32, mut y1: i32, mut x2: i32, mut y2: i32, eh: u8) {
        loop {
            let mut change = false;
            if x1 > 0 {
                x1 -= 1;
            }
            if y1 > 0 {
                y1 -= 1;
            }
            if x2 < self.w - 1 {
                x2 += 1;
            }
            if y2 < self.h - 1 {
                y2 += 1;
            }
            for row in y1..=y2 {
                for col in x1..=x2 {
                    let cur = self.ht(col, row);
                    let m = self.higher(col, row, cur);
                    let [_, n, _, e, _, s, _, wv] = m;
                    if (n && s) || (e && wv) {
                        self.level_or_raise(col, row, cur, eh, m);
                        change = true;
                    }
                }
            }
            if !change {
                return;
            }
        }
    }

    /// `RGE_Map::postclean_elevation`.
    fn postclean_elevation(&mut self, mut x1: i32, mut y1: i32, mut x2: i32, mut y2: i32, eh: u8) -> bool {
        let (w, h) = (self.w, self.h);
        let mut was_bad = false;
        if x1 > 0 {
            x1 -= 1;
        }
        if y1 > 0 {
            y1 -= 1;
        }
        if x2 < w - 1 {
            x2 += 1;
        }
        if y2 < h - 1 {
            y2 += 1;
        }
        while y1 <= y2 {
            for col in x1..=x2 {
                let cur = self.ht(col, y1) as i32;
                let mut nh = cur;
                let mut bad = false;
                let row = y1;
                let at = |c: i32, r: i32| self.ht(c, r) as i32;
                if cur < eh as i32 {
                    nh += 1;
                    let gt = |v: i32| v > nh;
                    bad |= row > 0 && gt(at(col, row - 1));
                    bad |= row < h - 1 && gt(at(col, row + 1));
                    bad |= col > 0 && gt(at(col - 1, row));
                    bad |= col < w - 1 && gt(at(col + 1, row));
                    if row > 0 {
                        bad |= col > 0 && gt(at(col - 1, row - 1));
                        bad |= col < w - 1 && gt(at(col + 1, row - 1));
                    }
                    if row < h - 1 {
                        bad |= col > 0 && gt(at(col - 1, row + 1));
                        bad |= col < w - 1 && gt(at(col + 1, row + 1));
                    }
                } else if (eh as i32) < cur {
                    nh -= 1;
                    let lt = |v: i32| v < nh;
                    bad |= row > 0 && lt(at(col, row - 1));
                    bad |= row < h - 1 && lt(at(col, row + 1));
                    bad |= col > 0 && lt(at(col - 1, row));
                    bad |= col < w - 1 && lt(at(col + 1, row));
                    if row > 0 {
                        bad |= col > 0 && lt(at(col - 1, row - 1));
                        bad |= col < w - 1 && lt(at(col + 1, row - 1));
                    }
                    if row < h - 1 {
                        bad |= col > 0 && lt(at(col - 1, row + 1));
                        bad |= col < w - 1 && lt(at(col + 1, row + 1));
                    }
                }
                if bad {
                    was_bad = true;
                    let i = self.ti(col, row);
                    self.hgt[i] = nh as u8;
                }
            }
            y1 += 1;
        }
        was_bad
    }

    /// `RGE_Map::clean_elevation`.
    fn clean_elevation(&mut self, mut x1: i32, mut y1: i32, mut x2: i32, mut y2: i32, eh: u8) {
        let (w, h) = (self.w, self.h);
        x1 = x1.max(0);
        y1 = y1.max(0);
        x2 = x2.min(w - 1);
        y2 = y2.min(h - 1);
        loop {
            let mut change = false;
            x1 = (x1 - 2).max(0);
            y1 = (y1 - 2).max(0);
            x2 = (x2 + 2).min(w - 1);
            y2 = (y2 + 2).min(h - 1);
            self.preclean_elevation(x1, y1, x2, y2, eh);
            for row in y1..=y2 {
                for col in x1..=x2 {
                    let cur = self.ht(col, row);
                    let m = self.higher(col, row, cur);
                    let [nw, n, ne, e, se, s, sw, wv] = m;
                    let mut fix = false;
                    if nw && ((ne && !n) || (e && !ne) || (sw && !wv) || (s && !sw) || (se && !s && !e)) {
                        fix = true;
                    }
                    if ne && !fix && ((se && !e) || (s && !se) || (nw && !n) || (wv && !nw) || (sw && !wv && !s)) {
                        fix = true;
                    }
                    if se && !fix && ((sw && !s) || (wv && !sw) || (ne && !e) || (n && !ne) || (nw && !n && !wv)) {
                        fix = true;
                    }
                    if sw && !fix && ((nw && !wv) || (n && !nw) || (se && !s) || (e && !se) || (ne && !e && !n)) {
                        fix = true;
                    }
                    if fix {
                        self.level_or_raise(col, row, cur, eh, m);
                        change = true;
                    }
                }
            }
            if self.postclean_elevation(x1, y1, x2, y2, eh) {
                change = true;
            }
            if !change {
                self.refresh_tile_types(x1, y1, x2, y2);
                return;
            }
        }
    }

    /// `RGE_Map::do_terrain_brush_stroke(.., brush 1 -> 0, terrain)`.
    fn terrain_brush_stroke(&mut self, mut x1: i32, mut y1: i32, mut x2: i32, mut y2: i32, terrain: u8) {
        x1 = x1.max(0);
        x2 = x2.min(self.w - 1);
        y1 = y1.max(0);
        y2 = y2.min(self.h - 1);
        let (dx, dy) = ((x2 - x1) as f64, (y2 - y1) as f64);
        let index = (dx * dx + dy * dy).sqrt() as i32;
        let (sx, sy) = (dx / index as f64, dy / index as f64);
        let (mut x, mut y) = (x1 as f64, y1 as f64);
        self.terrain_brush(x1, y1, terrain);
        for _ in 0..index.max(0) {
            x += sx;
            y += sy;
            self.terrain_brush(x as i32, y as i32, terrain);
        }
        if x2 as f64 != x || y2 as f64 != y {
            self.terrain_brush(x2, y2, terrain);
        }
    }

    fn terrain_brush(&mut self, x: i32, y: i32, terrain: u8) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.set_terrain_tile(x, y, terrain);
        }
    }

    /// `RGE_Zone_Map::do_zone_map` for a passability table.
    fn zone_map(&self, table: &[f32]) -> Vec<u8> {
        let (w, h) = (self.w, self.h);
        let pass = |x: i32, y: i32| table.get(self.t(x, y) as usize).copied().unwrap_or(0.0) > 0.0;
        let mut z = vec![0xffu8; (w * h) as usize];
        let mut counter = 0i32;
        let mut queue = std::collections::VecDeque::new();
        for y in 0..h {
            for x in 0..w {
                if z[(y * w + x) as usize] != 0xff {
                    continue;
                }
                if counter >= 255 {
                    counter = 0;
                }
                let group = pass(x, y);
                let label = counter as u8;
                z[(y * w + x) as usize] = label;
                queue.push_back((x, y));
                while let Some((cx, cy)) = queue.pop_front() {
                    for (nx, ny) in [(cx - 1, cy), (cx, cy - 1), (cx + 1, cy), (cx, cy + 1)] {
                        if nx < 0 || ny < 0 || nx >= w || ny >= h {
                            continue;
                        }
                        let i = (ny * w + nx) as usize;
                        if z[i] == 0xff && pass(nx, ny) == group {
                            z[i] = label;
                            queue.push_back((nx, ny));
                        }
                    }
                }
                counter += 1;
            }
        }
        z
    }

    fn hot_spot_modifiers(&mut self, hot: &[HotSpot]) {
        for y in 0..self.h {
            for x in 0..self.w {
                let mut m = 0i32;
                for hs in hot {
                    let (dx, dy) = ((x - hs.x).abs(), (y - hs.y).abs());
                    let d = ((dx * dx + dy * dy) as f64).sqrt() as i32;
                    let c = hs.radius - d;
                    if c > 0 {
                        m += hs.fade * c;
                    }
                }
                self.set_s(x, y, if m > 100 { 101 } else { m as u8 });
            }
        }
    }
}

// ==================================================================== land generator

impl Gen<'_> {
    /// `RGE_RMM_Land_Generator::generate`.
    fn land_generate(&mut self, info: &LandInfo) {
        self.clear_stack();
        self.search.fill(info.land_num as u8);
        let (w, h) = (self.w, self.h);
        self.set_terrain_area(false, 0, 0, w - 1, h - 1, info.base_terrain, true, false);
        self.base_land_generate(info);
        self.clean_terrain(0, 0, w, h, info.base_terrain);
    }

    fn check_terrain_and_zone(&self, info: &LandInfo, land: usize, x: i32, y: i32) -> u8 {
        let l = &info.land[land];
        let area = l.area;
        let (x0, y0, x1, y1) = (x - area, y - area, x + area, y + area);
        let (cx0, cy0, cx1, cy1) = (x - 2, y - 2, x + 2, y + 2);
        if self.s(x, y) as i32 != info.land_num {
            return 0;
        }
        let mut count = 0i32;
        for row in y0..=y1 {
            if row < 0 {
                if row > cy0 {
                    count += 5;
                }
            } else if row < self.h {
                for col in x0..=x1 {
                    if col < 0 {
                        if col > cx0 {
                            count += 1;
                        }
                    } else if col < self.w {
                        let st = self.s(col, row);
                        if st == l.zone {
                            if row >= cy0 && row <= cy1 && col >= cx0 && col <= cx1 {
                                count += 1;
                            }
                        } else if (st as i32) < info.land_num {
                            return 0;
                        }
                    } else if col < cx1 {
                        count += 1;
                    }
                }
            } else if row < cy1 {
                count += 5;
            }
        }
        count as u8
    }

    /// `RGE_RMM_Land_Generator::chance` (kept as compiled).
    fn land_chance(&self, info: &LandInfo, x: i32, y: i32, land: usize) -> u8 {
        let l = &info.land[land];
        let fade = l.wall_fade as i32;
        if fade <= 0 {
            return 0;
        }
        let (w1, w2, w3, w4) = (l.wall[0], l.wall[1], l.wall[2], l.wall[3]);
        let mut a = w1 - x;
        let mut xpos = x - w3;
        let mut x_chance = a;
        if a <= xpos {
            x_chance = xpos;
        }
        let mut right = self.w;
        a += w1;
        right -= w3;
        xpos += right;
        if a <= xpos {
            a = xpos;
        }
        let mut wall_2 = w2;
        if a > 0 {
            wall_2 += a;
            a -= w4;
            wall_2 -= y;
            a += y;
        } else {
            a = y;
            wall_2 -= a;
            a -= w4;
        }
        if wall_2 > a {
            a = wall_2;
        }
        if x_chance < 0 {
            x_chance = 0;
        }
        if a < 0 {
            a = 0;
        }
        a += x_chance;
        a *= fade;
        if a >= 100 { 101 } else { a as u8 }
    }

    fn base_land_generate(&mut self, info: &LandInfo) {
        let n = info.land_num.max(0) as usize;
        let (max_x, max_y) = (self.w - 1, self.h - 1);
        let mut land_size = [0i32; 256];
        let heads: Vec<u32> = (0..n).map(|_| self.new_head()).collect();
        for (i3, line) in info.land.iter().take(n).enumerate() {
            land_size[i3] = 0;
            let x0 = (line.x - line.base_size).max(0);
            let y0 = (line.y - line.base_size).max(0);
            let x1 = (line.x + line.base_size).min(self.w - 1);
            let y1 = (line.y + line.base_size).min(self.h - 1);
            self.set_terrain_area(false, x0, y0, x1, y1, line.terrain_type as u8, true, false);
            // Bug kept: the base area is stored by zone, not by land index.
            land_size[line.zone as usize] = (x1 - x0 + 1) * (y1 - y0 + 1);
            for row in y0..=y1 {
                for col in x0..=x1 {
                    self.set_s(col, row, line.zone);
                }
            }
            let hd = heads[i3];
            if x0 > 0 {
                for row in y0..=y1 {
                    self.push(hd, x0 - 1, row, i3 as f32, 0.0);
                }
            }
            if y0 > 0 {
                for col in x0..=x1 {
                    self.push(hd, col, y0 - 1, i3 as f32, 0.0);
                }
            }
            if x1 < max_x {
                for row in y0..=y1 {
                    self.push(hd, x1 + 1, row, i3 as f32, 0.0);
                }
            }
            if y1 < max_y {
                for col in x0..=x1 {
                    self.push(hd, col, y1 + 1, i3 as f32, 0.0);
                }
            }
        }
        let ln = info.land_num as u8;
        loop {
            let mut done = true;
            for i3 in 0..n {
                let line = info.land[i3];
                let index2 = land_size[i3];
                if index2 >= line.land_size {
                    continue;
                }
                let Some((x, y, _)) = self.pop(heads[i3]) else { continue };
                done = false;
                let pc = self.land_chance(info, x, y, i3) as i32;
                let rv = self.rnd();
                if pc > rv * 100 / 0x7fff {
                    self.set_s(x, y, 0xff);
                    continue;
                }
                let count = self.check_terrain_and_zone(info, i3, x, y) as i32;
                if self.s(x, y) == ln && count > 0 {
                    self.set_t(x, y, line.terrain_type as u8);
                    self.set_s(x, y, line.zone);
                    let nb = [(x > 0, x - 1, y), (x < max_x, x + 1, y), (y > 0, x, y - 1), (y < max_y, x, y + 1)];
                    for (ok, nx, ny) in nb {
                        if ok && self.s(nx, ny) == ln {
                            let rv = self.rnd();
                            let cost = rv * 100 / 0x7fff - count * line.clumpiness + 0xfa;
                            self.push(heads[i3], nx, ny, 0.0, cost as f32);
                        }
                    }
                    land_size[i3] = index2 + 1;
                }
            }
            if done {
                break;
            }
        }
        for (i3, &hd) in heads.iter().enumerate() {
            let terrain = info.land[i3].terrain_type as u8;
            let zone = info.land[i3].zone;
            while let Some((x, y, _)) = self.pop(hd) {
                if (x > 0 && self.s(x - 1, y) == zone && x < max_x && self.s(x + 1, y) == zone)
                    || (y > 0 && self.s(x, y - 1) == zone && y < max_y && self.s(x, y + 1) == zone)
                {
                    self.set_t(x, y, terrain);
                }
            }
        }
        for &hd in &heads {
            self.deinit_stack(hd);
        }
    }
}

// ==================================================================== terrain generator

impl Gen<'_> {
    fn water(t: u8) -> bool {
        matches!(t, 1 | 4 | 0x16)
    }

    /// `RGE_RMM_Terrain_Generator::generate`.
    fn terrain_generate(&mut self, lines: &[TerrainLine], hot: &[HotSpot]) {
        self.hot_spot_modifiers(hot);
        let table: Vec<f32> = (0..99).map(|i| i as f32).collect();
        let zones = self.zone_map(&table);
        for line in lines {
            self.base_terrain_generate(*line, hot, &zones);
        }
        self.check_borders();
    }

    fn check_borders(&mut self) {
        let (w, h) = (self.w, self.h);
        for y in 0..h {
            for x in 0..w {
                if Self::water(self.t(x, y)) {
                    continue;
                }
                let wt = |c: i32, r: i32| Self::water(self.t(c, r));
                let mut border = (y > 0 && wt(x, y - 1)) || (y < h - 1 && wt(x, y + 1));
                if x > 0 && (wt(x - 1, y) || (y > 0 && wt(x - 1, y - 1)) || (y < h - 1 && wt(x - 1, y + 1))) {
                    border = true;
                }
                if x < w - 1 && (wt(x + 1, y) || (y > 0 && wt(x + 1, y - 1)) || (y < h - 1 && wt(x + 1, y + 1))) {
                    border = true;
                }
                if border {
                    self.set_t(x, y, 2);
                }
            }
        }
    }

    fn check_terrain(&self, target: u8, x: i32, y: i32, spacing: i32, base: u8) -> u8 {
        let mut index1 = 1i32;
        let i_base = self.tile_set(base).map_or(255, |t| t.impassable_terrain);
        let clip = |v: i32, hi: i32| v.clamp(0, hi);
        if spacing > 0 {
            let (x0, x1) = (clip(x - spacing, i32::MAX), (x + spacing).min(self.w - 1));
            let (y0, y1) = (clip(y - spacing, i32::MAX), (y + spacing).min(self.h - 1));
            for r in y0..=y1 {
                for c in x0..=x1 {
                    let t = self.t(c, r);
                    if t != base && t != i_base && t != target {
                        return 0;
                    }
                }
            }
        }
        let (x0, x1) = ((x - 2).max(0), (x + 2).min(self.w - 1));
        let (y0, y1) = ((y - 2).max(0), (y + 2).min(self.h - 1));
        for r in y0..=y1 {
            for c in x0..=x1 {
                if self.t(c, r) == target {
                    index1 += 1;
                }
            }
        }
        index1 as u8
    }

    /// `link_stack_randomly` (terrain version).
    fn link_stack_randomly_terrain(&mut self, list: u32) {
        let n = (self.w * self.h) as usize;
        let (max_x, max_y) = (self.w - 1, self.h - 1);
        self.nodes[0].prev = list;
        self.nodes[0].next = 1;
        self.nodes[list as usize].next = 0;
        self.nodes[n - 1].next = NIL;
        self.nodes[n - 1].prev = (n - 2) as u32;
        for i in 1..n - 1 {
            self.nodes[i].next = (i + 1) as u32;
            self.nodes[i].prev = (i - 1) as u32;
        }
        for _ in 0..(n / 8) {
            let x = self.rnd() * max_x / 0x7fff;
            let y = self.rnd() * max_y / 0x7fff;
            let nd = self.node(x, y);
            self.add_node(list, nd);
        }
    }

    fn remove_area(&mut self, x: i32, y: i32, spacing: i32) {
        let (x0, y0) = ((x - spacing).max(0), (y - spacing).max(0));
        let (x1, y1) = ((x + spacing).min(self.w - 1), (y + spacing).min(self.h - 1));
        for r in y0..=y1 {
            for c in x0..=x1 {
                let nd = self.node(c, r);
                self.remove_node(nd);
            }
        }
    }

    fn base_terrain_generate(&mut self, line: TerrainLine, hot: &[HotSpot], zones: &[u8]) {
        let (max_col, max_row) = (self.w - 1, self.h - 1);
        let ty = line.terrain_type as u8;
        let base = line.base_terrain_type as u8;
        let gw = self.w;
        let zone_at = |c: i32, r: i32| zones[(r * gw + c) as usize];
        let mut visited_count = 0usize;
        let mut fz = vec![0u8; hot.len()];
        let mut fv = vec![false; hot.len()];
        if line.avoid_hot_spots == 2 {
            for (i, hs) in hot.iter().enumerate() {
                fz[i] = zone_at(hs.x.clamp(0, max_col), hs.y.clamp(0, max_row));
            }
        }
        let n_heads = 99usize.max(line.clumps.max(0) as usize + hot.len() + 1);
        let heads: Vec<u32> = (0..n_heads).map(|_| self.new_head()).collect();
        let loc = self.new_head();
        self.link_stack_randomly_terrain(loc);
        let mut base_area = if line.clumps > 0 {
            ((line.terrain_size as f64 / line.clumps as f64).sqrt() as i32).wrapping_mul(2)
        } else {
            0
        };
        if base_area < 2 {
            base_area = 2;
        }
        let mut in_zone = 0i32;
        let mut clump = 0usize;
        let push4 = |g: &mut Self, hd: u32, c: i32, r: i32| {
            if c > 0 {
                g.push(hd, c - 1, r, 0.0, 0.0);
            }
            if r > 0 {
                g.push(hd, c, r - 1, 0.0, 0.0);
            }
            if c < g.w - 1 {
                g.push(hd, c + 1, r, 0.0, 0.0);
            }
            if r < g.h - 1 {
                g.push(hd, c, r + 1, 0.0, 0.0);
            }
        };
        while (clump as i32) < line.clumps {
            let Some((c, r, _)) = self.pop(loc) else { break };
            if self.t(c, r) == base
                && self.check_terrain(ty, c, r, line.spacing, base) > 0
                && (line.avoid_hot_spots == 0 || self.s(c, r) == 0)
            {
                self.remove_area(c, r, base_area);
                self.set_t(c, r, ty);
                push4(self, heads[clump], c, r);
                in_zone += 1;
                clump += 1;
                let z = zone_at(c, r);
                if line.avoid_hot_spots == 2 {
                    for i in 0..hot.len() {
                        if fz[i] == z && !fv[i] {
                            fv[i] = true;
                            visited_count += 1;
                        }
                    }
                }
            }
        }
        if line.avoid_hot_spots == 2 {
            while visited_count < hot.len() {
                let Some((c, r, _)) = self.pop(loc) else { break };
                if self.t(c, r) == base && self.check_terrain(ty, c, r, line.spacing, base) > 0 && self.s(c, r) < 0x1e {
                    let z = zone_at(c, r);
                    if let Some(i) = (0..hot.len()).find(|&i| fz[i] == z && !fv[i]) {
                        visited_count += 1;
                        fv[i] = true;
                        self.remove_area(c, r, base_area);
                        self.set_t(c, r, ty);
                        push4(self, heads[clump], c, r);
                        in_zone += 1;
                        clump += 1;
                    }
                }
            }
        }
        loop {
            let mut done = true;
            for &hd in heads.iter().take(clump) {
                if in_zone >= line.terrain_size {
                    continue;
                }
                let Some((c, r, _)) = self.pop(hd) else { continue };
                done = false;
                let pass = line.avoid_hot_spots == 0 || (self.s(c, r) as i32) <= self.rnd() * 100 / 0x7fff;
                if !pass {
                    continue;
                }
                let ok = self.check_terrain(ty, c, r, line.spacing, base) as i32;
                if self.t(c, r) == base && ok > 0 {
                    let mut score = (0xfa - line.clumpiness * ok) as f32;
                    if line.avoid_hot_spots != 0 {
                        score += self.s(c, r) as f32;
                    }
                    self.set_t(c, r, ty);
                    let nb = [(c > 0, c - 1, r), (c < max_col, c + 1, r), (r > 0, c, r - 1), (r < max_row, c, r + 1)];
                    for (okn, nc, nr) in nb {
                        if okn && self.t(nc, nr) == base {
                            let i1 = self.rnd() * 100 / 0x7fff;
                            self.push(hd, nc, nr, 0.0, i1 as f32 + score);
                        }
                    }
                    in_zone += 1;
                }
            }
            if done {
                break;
            }
        }
        for &hd in heads.iter().take(line.clumps.max(0) as usize) {
            while let Some((c, r, _)) = self.pop(hd) {
                // Bug kept: the vertical test uses `row > max_row`, so only rows fill.
                if c > 0 && self.t(c - 1, r) == ty && c < max_col && self.t(c + 1, r) == ty {
                    self.set_t(c, r, ty);
                }
            }
        }
        for &hd in heads.iter().take(99) {
            self.deinit_stack(hd);
        }
    }
}

// ==================================================================== elevation generator

impl Gen<'_> {
    fn elevation_generate(&mut self, lines: &[ElevLine], hot: &[HotSpot]) {
        self.clear_stack();
        if let Some(first) = lines.first() {
            self.hgt.fill(first.base_elevation as u8);
        }
        self.hot_spot_modifiers(hot);
        let (w, h) = (self.w, self.h);
        for line in lines {
            self.base_elevation_generate(*line);
            self.clean_elevation(0, 0, w - 1, h - 1, 8);
        }
    }

    fn check_start_elevation(&self, x: i32, y: i32, bt: u8, be: u8, spacing: i32) -> bool {
        let (x0, y0) = ((x - spacing).max(0), (y - spacing).max(0));
        let (x1, y1) = ((x + spacing).min(self.w - 1), (y + spacing).min(self.h - 1));
        for r in y0..=y1 {
            for c in x0..=x1 {
                if bt == 0xff || self.t(c, r) != bt || self.ht(c, r) < be {
                    return false;
                }
            }
        }
        true
    }

    fn check_elevation(&self, target: u8, x: i32, y: i32, spacing: i32, bt: u8, be: u8) -> u8 {
        if spacing > 0 && !self.check_start_elevation(x, y, bt, be, spacing) {
            return 0;
        }
        let mut count = 0u8;
        for r in (y - 2).max(0)..=(y + 2).min(self.h - 1) {
            for c in (x - 2).max(0)..=(x + 2).min(self.w - 1) {
                if self.ht(c, r) == target {
                    count = count.wrapping_add(1);
                }
            }
        }
        count
    }

    /// `link_stack_randomly` (elevation version). Bug kept: `loc_stack->next` is never set,
    /// so the list only holds the random picks (unless tile (0,0) is picked).
    fn link_stack_randomly_elev(&mut self, list: u32) {
        let n = (self.w * self.h) as usize;
        let (max_x, max_y) = (self.w - 1, self.h - 1);
        self.nodes[0].prev = list;
        self.nodes[n - 1].next = NIL;
        self.nodes[n - 1].prev = (n - 2) as u32;
        self.nodes[0].next = 1;
        for i in 1..n - 1 {
            self.nodes[i].next = (i + 1) as u32;
            self.nodes[i].prev = (i - 1) as u32;
        }
        for _ in 0..(n / 16) {
            let x = self.rnd() * max_x / 0x7fff;
            let y = self.rnd() * max_y / 0x7fff;
            let nd = self.node(x, y);
            self.add_node(list, nd);
        }
    }

    /// Bug kept: the row loop is bounded by the clipped x maximum.
    fn remove_area_elev(&mut self, x: i32, y: i32, spacing: i32) {
        let (sx, sy) = ((x - spacing).max(0), (y - spacing).max(0));
        let mx = (x + spacing).min(self.w - 1);
        let mut yi = sy;
        while yi <= mx && yi < self.h {
            for c in sx..=mx {
                let nd = self.node(c, yi);
                self.remove_node(nd);
            }
            yi += 1;
        }
    }

    fn base_elevation_generate(&mut self, line: ElevLine) {
        let (max_x, max_y) = (self.w - 1, self.h - 1);
        let clumps = line.clumps.max(0) as usize;
        let heads: Vec<u32> = (0..clumps).map(|_| self.new_head()).collect();
        let loc = self.new_head();
        self.link_stack_randomly_elev(loc);
        let mut area = if line.clumps > 0 {
            ((line.elevation_size as f64 / line.clumps as f64).sqrt() as i32) / 2
        } else {
            0
        };
        if area < 2 {
            area = 2;
        }
        let (elev, be, bt) = (line.elevation as u8, line.base_elevation as u8, line.base_terrain_type as u8);
        let mut chance_count = 0i32;
        let mut cc = 0usize;
        while cc < clumps {
            let Some((x, y, _)) = self.pop(loc) else { break };
            if self.s(x, y) == 0 && self.check_start_elevation(x, y, bt, be, line.spacing as u8 as i32) {
                self.remove_area_elev(x, y, area);
                let i = self.ti(x, y);
                self.hgt[i] = elev;
                let hd = heads[cc];
                if x > 0 {
                    self.push(hd, x - 1, y, 0.0, 0.0);
                }
                if y > 0 {
                    self.push(hd, x, y - 1, 0.0, 0.0);
                }
                if x < max_x {
                    self.push(hd, x + 1, y, 0.0, 0.0);
                }
                if y < max_y {
                    self.push(hd, x, y + 1, 0.0, 0.0);
                }
                chance_count += 1;
                cc += 1;
            }
        }
        loop {
            let mut done = true;
            for &hd in &heads {
                if chance_count >= line.elevation_size {
                    continue;
                }
                let Some((x, y, _)) = self.pop(hd) else { continue };
                done = false;
                let rv = self.rnd() * 100 / 0x7fff;
                if (self.s(x, y) as i32) <= rv {
                    let cnt = self.check_elevation(elev, x, y, line.spacing, bt, be);
                    if self.ht(x, y) == be && cnt != 0 {
                        let chance = (0xfa - cnt as i32 * 15) as f32;
                        let i = self.ti(x, y);
                        self.hgt[i] = elev;
                        let nb = [(x > 0, x - 1, y), (x < max_x, x + 1, y), (y > 0, x, y - 1), (y < max_y, x, y + 1)];
                        for (ok, nx, ny) in nb {
                            if ok && self.ht(nx, ny) == be {
                                let cs = self.rnd() * 100 / 0x7fff;
                                self.push(hd, nx, ny, 0.0, cs as f32 + chance);
                            }
                        }
                        chance_count += 1;
                    }
                } else {
                    self.set_s(x, y, 101);
                }
            }
            if done {
                break;
            }
        }
        for &hd in &heads {
            self.deinit_stack(hd);
        }
    }
}

// ==================================================================== shallows

impl Gen<'_> {
    /// `RGE_Random_Map_Module::find_path` (best-first over terrain costs).
    fn find_path(&mut self, sx: i32, sy: i32, end: &mut (i32, i32), terrain: &[f32; 40]) -> bool {
        let head = self.new_head();
        let r = self.find_path_inner(head, sx, sy, end, terrain);
        self.deinit_stack(head);
        r
    }

    fn find_path_inner(&mut self, head: u32, mut x: i32, mut y: i32, end: &mut (i32, i32), tc: &[f32; 40]) -> bool {
        let (max_x, max_y) = (self.w - 1, self.h - 1);
        let mut path_cost = 0.0f32;
        self.clear_stack();
        self.search.fill(0);
        self.set_s(x, y, 3);
        let tt = self.t(end.0, end.1) as usize;
        self.set_s(end.0, end.1, 2);
        if !(tc[tt] > 0.0) {
            return false;
        }
        let cst = |g: &Self, c: i32, r: i32| tc[g.t(c, r) as usize];
        loop {
            let (ex, ey) = *end;
            let (dx, dy) = (x - ex, y - ey);
            let cost = ((dx * dx + dy * dy) as f64).sqrt() as f32;
            if cost == 0.0 {
                let n = self.nodes[head as usize].next;
                if n != NIL {
                    self.nodes[n as usize].prev = NIL;
                }
                return true;
            }
            // Straight step: returns Some(found) to stop, or the "open" flag.
            macro_rules! straight {
                ($nx:expr, $ny:expr, $code:expr, $hcost:expr) => {{
                    let (nx, ny) = ($nx, $ny);
                    let st = self.s(nx, ny);
                    if st == 0 {
                        let t = cst(self, nx, ny);
                        if t > 0.0 {
                            let calc = path_cost + t;
                            self.set_s(nx, ny, $code);
                            self.push(head, nx, ny, calc, calc + $hcost);
                            true
                        } else {
                            self.set_s(nx, ny, 1);
                            false
                        }
                    } else if st == 2 {
                        self.set_s(nx, ny, $code);
                        *end = (nx, ny);
                        return true;
                    } else {
                        st != 1
                    }
                }};
            }
            macro_rules! diag {
                ($nx:expr, $ny:expr, $code:expr, $open:expr, $hcost:expr, $adj:expr) => {{
                    let (nx, ny) = ($nx, $ny);
                    let st = self.s(nx, ny);
                    if st == 0 {
                        let t = cst(self, nx, ny);
                        if !(t > 0.0) {
                            self.set_s(nx, ny, 1);
                        } else if $open {
                            let calc = path_cost - t * -1.36f32;
                            self.set_s(nx, ny, $code);
                            self.push(head, nx, ny, calc, calc + ($hcost - $adj));
                        }
                    } else if st == 2 {
                        self.set_s(nx, ny, $code);
                        *end = (nx, ny);
                        return true;
                    }
                }};
            }
            let down = if y < max_y {
                let hc = cost - if y < ey { 1.0 } else { -1.0 };
                straight!(x, y + 1, 7, hc)
            } else {
                false
            };
            let up = if y > 0 {
                let hc = cost - if ey < y { 1.0 } else { -1.0 };
                straight!(x, y - 1, 6, hc)
            } else {
                false
            };
            if x > 0 {
                let hc = cost - if ex < x { 1.0 } else { -1.0 };
                let side = straight!(x - 1, y, 4, hc);
                if y > 0 {
                    diag!(x - 1, y - 1, 8, up && side, hc, if ey < y { 0.41f32 } else { -0.41 });
                }
                if y < max_y {
                    diag!(x - 1, y + 1, 9, down && side, hc, if y < ey { 0.41f32 } else { -0.41 });
                }
            }
            if x < max_x {
                let hc = cost - if x < ex { 1.0 } else { -1.0 };
                let side = straight!(x + 1, y, 5, hc);
                if y > 0 {
                    diag!(x + 1, y - 1, 10, up && side, hc, if ey < y { 0.4f32 } else { -0.4 });
                }
                if y < max_y {
                    diag!(x + 1, y + 1, 11, down && side, hc, if y < ey { 0.4f32 } else { -0.4 });
                }
            }
            match self.pop(head) {
                Some((nx, ny, c)) => {
                    x = nx;
                    y = ny;
                    path_cost = c;
                }
                None => return false,
            }
        }
    }

    fn make_tribe_connections(&mut self, pts: &[(i32, i32)], p1: usize, p2: usize) {
        let (sx, sy) = pts[p1];
        let (tx, ty) = pts[p2];
        let mut terrain = [0.0f32; 40];
        terrain[0] = 1.0;
        terrain[1] = 7.0;
        terrain[2] = 1.0;
        terrain[4] = 2.0;
        terrain[22] = 14.0;
        let mut end = (tx, ty);
        self.find_path(sx, sy, &mut end, &terrain);
        if end != (tx, ty) {
            return;
        }
        let (mut x, mut y) = end;
        let (mut cx, mut cy) = end;
        if x < 0 || x >= self.w || y < 0 || y >= self.h {
            return;
        }
        let stack = self.new_head();
        let mut guard = 0;
        loop {
            guard += 1;
            if guard > (self.w * self.h * 4) as usize {
                break;
            }
            let mut done = false;
            match self.s(cx, cy) {
                4 => x += 1,
                5 => x -= 1,
                6 => y += 1,
                7 => y -= 1,
                8 => {
                    y += 1;
                    x += 1;
                }
                9 => {
                    y -= 1;
                    x += 1;
                }
                10 => {
                    y += 1;
                    x -= 1;
                }
                11 => {
                    y -= 1;
                    x -= 1;
                }
                _ => done = true,
            }
            if x < 0 || x >= self.w || y < 0 || y >= self.h {
                done = true;
            }
            if done {
                break;
            }
            let t = self.t(x, y);
            if t == 1 || t == 0x16 {
                let min_x = (x - self.rnd() * 2 / 0x7fff - 1).max(0);
                let min_y = (y - self.rnd() * 2 / 0x7fff - 1).max(0);
                let max_x = (x + self.rnd() * 2 / 0x7fff + 1).min(self.w - 1);
                let max_y = (y + self.rnd() * 3 / 0x7fff + 1).min(self.h - 1);
                for fy in min_y..=max_y {
                    for fx in min_x..=max_x {
                        let ft = self.t(fx, fy);
                        if ft == 1 || ft == 0x16 {
                            self.push(stack, fx, fy, 0.0, 0.0);
                        }
                    }
                }
            } else {
                for (ok, nx, ny) in [
                    (x > 0, x - 1, y),
                    (x < self.w - 1, x + 1, y),
                    (y > 0, x, y - 1),
                    (y < self.h - 1, x, y + 1),
                ] {
                    if ok {
                        let nt = self.t(nx, ny);
                        if nt == 1 || nt == 0x16 {
                            self.push(stack, nx, ny, 0.0, 0.0);
                        }
                    }
                }
            }
            self.set_s(cx, cy, 0xff);
            cx = x;
            cy = y;
        }
        while let Some((px, py, _)) = self.pop(stack) {
            self.set_t(px, py, 4);
        }
        self.deinit_stack(stack);
    }

    fn shallows_generate(&mut self, pts: &[(i32, i32)]) {
        self.clear_stack();
        let mut pts = pts.to_vec();
        let n = pts.len();
        for i in 0..n {
            for j in i + 1..n {
                self.make_tribe_connections(&pts, i, j);
            }
        }
        pts.push((0, 0));
        pts.push((0, 0));
        let (i1, i2) = (pts.len() - 1, pts.len() - 2);
        for _ in 0..2 {
            for idx in [i1, i2] {
                for _ in 0..100_000 {
                    let x = self.rnd() * (self.w - 1) / 0x7fff;
                    let y = self.rnd() * (self.h - 1) / 0x7fff;
                    let t = self.t(x, y);
                    if t != 1 && t != 0x16 && t != 4 {
                        pts[idx] = (x, y);
                        break;
                    }
                }
            }
            self.make_tribe_connections(&pts, i1, i2);
        }
    }
}

// ==================================================================== cliffs

impl Gen<'_> {
    fn cliffs_generate(&mut self, info: &CliffInfo) {
        let valid = self.new_head();
        self.setup_cliff_maps(info, valid);
        self.rnd();
        for _ in 0..info.number.max(0) {
            self.generate_cliff(info, valid);
        }
    }

    fn invalidate_cliff_area(&mut self, x: i32, y: i32, r: i32) {
        let cw2 = self.w / 3 - 1;
        let ch2 = self.h / 3 - 1;
        let x1 = (x - r).max(0);
        let min_y = (y - r).max(0);
        let max_x = (x + r).min(cw2);
        let mut max_y = y + r;
        // Bug kept: the x maximum is compared with the height bound.
        if max_x > ch2 {
            max_y = ch2;
        }
        for row in min_y..=max_y.min(self.h - 1) {
            for col in x1..=max_x {
                if self.s(col, row) != 0 {
                    self.set_s(col, row, 0);
                    let nd = self.node(col, row);
                    self.remove_node(nd);
                }
            }
        }
    }

    fn setup_cliff_maps(&mut self, info: &CliffInfo, valid: u32) {
        let (cw, ch) = (self.w / 3, self.h / 3);
        self.clear_stack();
        self.init_stack(valid);
        self.search.fill(1);
        for cy in 0..ch {
            for cx in 0..cw {
                let mut area = -1i32;
                let mut ok = true;
                let mut water = false;
                for r in 0..3 {
                    for c in 0..3 {
                        let (tx, ty) = (cx * 3 + c, cy * 3 + r);
                        let t = self.t(tx, ty);
                        if t == 0 || t == 6 {
                            let e = self.ht(tx, ty) as i32;
                            if area < 0 {
                                area = e;
                            } else if area != e {
                                ok = false;
                            }
                        } else {
                            ok = false;
                            if t == 1 || t == 4 || t == 0x16 {
                                water = true;
                            }
                        }
                    }
                }
                if ok {
                    if self.s(cx, cy) != 0 {
                        self.set_s(cx, cy, (area + 1) as u8);
                        self.push(valid, cx, cy, 0.0, 0.0);
                    }
                } else {
                    if water {
                        self.invalidate_cliff_area(cx, cy, info.terrain_spacing);
                    }
                    self.set_s(cx, cy, 0);
                }
            }
        }
        for &(hx, hy, hr) in &info.hot_spots {
            self.invalidate_cliff_area(hx / 3, hy / 3, hr / 3 + 2);
        }
        for y in 0..ch {
            for x in 0..cw {
                if self.s(x, y) != 0
                    && (y <= 0 || self.s(x, y - 1) == 0)
                    && (x <= 0 || self.s(x - 1, y) == 0)
                    && (y >= ch - 1 || self.s(x, y + 1) == 0)
                    && (x >= cw - 1 || self.s(x + 1, y) == 0)
                {
                    self.set_s(x, y, 0);
                    let nd = self.node(x, y);
                    self.remove_node(nd);
                }
            }
        }
        self.randomize_stack(valid);
    }

    fn valid_cliff_site(&self, mut dir: i32, x: &mut i32, y: &mut i32, valid_height: i32) -> bool {
        let (mut w, mut h) = (*x, *y);
        if dir > 3 {
            let count = ((dir - 1) as u32) / 3;
            for _ in 0..count.max(1) {
                dir -= 3;
            }
        }
        if dir < 0 {
            dir += (((2 - dir) as u32) / 3) as i32 * 3;
        }
        match dir {
            0 => {
                if h <= 0 {
                    return false;
                }
                h -= 1;
            }
            1 => {
                if w >= self.w / 3 - 1 {
                    return false;
                }
                w += 1;
            }
            2 => {
                if h >= self.h / 3 - 1 {
                    return false;
                }
                h += 1;
            }
            3 => {
                if w <= 0 {
                    return false;
                }
                w -= 1;
            }
            _ => {}
        }
        if self.s(w, h) as i32 == valid_height {
            *x = w;
            *y = h;
            return true;
        }
        false
    }

    fn generate_cliff(&mut self, info: &CliffInfo, valid: u32) {
        let var = info.size_variance;
        let cost = self.rnd() * var * 2 / 0x7fff + info.average_size - var;
        if self.nodes[valid as usize].next == NIL || cost < 3 {
            return;
        }
        let cliff = self.new_head();
        let (mut col, mut row);
        loop {
            let (c, r, _) = self.pop(valid).expect("non-empty");
            (col, row) = (c, r);
            if self.s(col, row) != 0 {
                break;
            }
            if self.nodes[valid as usize].next == NIL {
                return;
            }
        }
        let index = self.s(col, row) as i32;
        self.push(cliff, col, row, 0.0, 0.0);
        self.set_s(col, row, 0);
        let mut dir = self.rnd() * 4 / 0x7fff;
        let mut first = true;
        let mut size = 0;
        while size < cost {
            let turn = self.rnd() * 100 / 0x7fff;
            if turn < 0x12 {
                dir = if dir <= 0 { 3 } else { dir - 1 };
            } else if turn < 0x24 {
                dir = if dir >= 3 { 0 } else { dir + 1 };
            }
            let mut end = false;
            if !self.valid_cliff_site(dir, &mut col, &mut row, index)
                && !self.valid_cliff_site(dir + 1, &mut col, &mut row, index)
                && !self.valid_cliff_site(dir - 1, &mut col, &mut row, index)
                && (!first || !self.valid_cliff_site(dir - 2, &mut col, &mut row, index))
            {
                end = true;
            }
            first = false;
            if end {
                break;
            }
            self.push(cliff, col, row, 0.0, 0.0);
            self.set_s(col, row, 0);
            size += 1;
        }
        let (mut x, mut sy) = (-1, -1);
        while let Some((c, r, _)) = self.pop(cliff) {
            if x == -1 {
                x = c;
                sy = r;
            }
            self.terrain_brush_stroke(x * 3 + 1, sy * 3 + 1, c * 3 + 1, r * 3 + 1, 0x10);
            x = c;
            sy = r;
            self.invalidate_cliff_area(c, r, info.cliff_spacing);
        }
    }
}

// ==================================================================== objects

impl Gen<'_> {
    fn objects_generate(&mut self, lines: &mut [ObjLine], lands: &[LandPoint]) {
        let (w, h) = (self.w, self.h);
        self.set_terrain_area(true, 0, 0, w - 1, h - 1, 1, false, false);
        self.clear_stack();
        for line in lines.iter_mut() {
            self.generate_objects(line, lands);
        }
        self.zone_cache.clear();
    }

    fn generate_objects(&mut self, line: &mut ObjLine, lands: &[LandPoint]) {
        if line.scale_flag != 0 {
            line.groups = (self.w * self.h * line.groups / 0x5100).max(1);
        }
        let l = *line;
        if l.land_id >= 0 {
            for (i, land) in lands.iter().enumerate() {
                if land.id == l.land_id {
                    self.place_land_objects(&l, land.x, land.y, l.inner, l.outer, i, lands);
                }
            }
        } else if l.land_id == -1 {
            self.place_objects(&l, None);
        } else if l.land_id == -2 {
            self.place_objects(&l, Some(lands));
        }
    }

    fn make_placement_stack(&mut self, stack: u32, x: i32, y: i32, outer: i32) {
        self.nodes[stack as usize].next = NIL;
        self.nodes[stack as usize].prev = NIL;
        let (x0, y0, x1, y1) = if x < 0 || y < 0 || outer < 0 {
            (0, 0, self.w - 1, self.h - 1)
        } else {
            ((x - outer).max(0), (y - outer).max(0), (x + outer).min(self.w - 1), (y + outer).min(self.h - 1))
        };
        let mut last = stack;
        for row in y0..=y1 {
            for col in x0..=x1 {
                if self.s(col, row) != 0 {
                    let nd = self.node(col, row);
                    self.add_node(last, nd);
                    last = nd;
                }
            }
        }
        let (w, h) = (x1 - x0 - 1, y1 - y0 - 1);
        if w > 1 && h > 1 {
            for _ in 0..(h * w) / 4 {
                let rx = self.rnd() * w / 0x7fff + x0;
                let ry = self.rnd() * h / 0x7fff + y0;
                if self.s(rx, ry) != 0 {
                    let nd = self.node(rx, ry);
                    self.add_node(stack, nd);
                }
            }
        }
    }

    fn set_search_area(&mut self, x: i32, y: i32, r: i32, v: u8) {
        let (sx, sy) = ((x - r).max(0), (y - r).max(0));
        let (ex, ey) = ((x + r).min(self.w - 1), (y + r).min(self.h - 1));
        for yy in sy..=ey {
            for xx in sx..=ex {
                self.set_s(xx, yy, v);
            }
        }
    }

    fn snap(m: &DatUnit, x: i32, y: i32) -> (f32, f32) {
        let (mut fx, mut fy) = (x as f32, y as f32);
        let (rx, ry) = m.collision_size;
        if rx - (rx as i32 as i16) as f32 > 0.0 {
            fx += 0.5;
        }
        if ry - (ry as i32 as i16) as f32 > 0.0 {
            fy += 0.5;
        }
        (fx, fy)
    }

    fn player_of(line: &ObjLine) -> usize {
        if line.player_id <= -1 { 0 } else { line.player_id as usize }
    }

    fn place_by_flag(&mut self, l: &ObjLine, x: i32, y: i32, player: usize, fx: f32, fy: f32) {
        match l.group_flag {
            0 => self.make_new_object(player, l.obj_id, fx, fy),
            1 => self.place_group(l, x, y, player),
            2 => self.place_cluster(l, x, y, player),
            _ => {}
        }
    }

    /// `place_objects` (land_id -1) and `place_avoid_objects` (-2, with `avoid` lands).
    fn place_objects(&mut self, l: &ObjLine, avoid: Option<&[LandPoint]>) {
        self.search.fill(1);
        if let Some(lands) = avoid {
            for land in lands {
                self.set_search_area(land.x, land.y, l.inner, 0);
            }
        }
        let st = self.new_head();
        self.make_placement_stack(st, -1, -1, -1);
        let player = Self::player_of(l);
        let Some(m) = self.master(player, l.obj_id) else {
            self.deinit_stack(st);
            return;
        };
        let mut count = l.groups;
        while let Some((x, y, _)) = self.pop(st) {
            if count <= 0 {
                break;
            }
            if l.terrain >= 0 && self.t(x, y) as i32 != l.terrain {
                continue;
            }
            let (fx, fy) = Self::snap(m, x, y);
            if self.check_placement(m, fx, fy, true, true, false, true) == 0 {
                self.remove_area(x, y, l.exclusion);
                self.place_by_flag(l, x, y, player, fx, fy);
                count -= 1;
            }
        }
        self.deinit_stack(st);
    }

    #[allow(clippy::too_many_arguments)]
    fn place_land_objects(&mut self, l: &ObjLine, mx: i32, my: i32, inner: i32, outer: i32, land_idx: usize, lands: &[LandPoint]) {
        let r = inner;
        let min_x1 = (mx - r).max(0);
        let min_y1 = (my - r).max(0);
        let max_x = (mx + r).min(self.w - 1);
        let max_y0 = (my + r).min(self.h - 1);
        self.search.fill(1);
        for land in lands {
            self.set_search_area(land.x, land.y, r, 0);
        }
        let st = self.new_head();
        self.make_placement_stack(st, mx, my, outer);
        let player = if l.player_id > -1 {
            l.player_id as usize
        } else {
            let lp = lands[land_idx].player_id;
            if lp > 0 { lp as usize } else { 0 }
        };
        let Some(m) = self.master(player, l.obj_id) else { return };
        let tr = m.static_ext.terrain;
        if !self.zone_cache.contains_key(&tr) {
            let table = self.dat.terrain_restrictions.get(tr.max(0) as usize).cloned().unwrap_or_default();
            let z = self.zone_map(&table);
            self.zone_cache.insert(tr, z);
        }
        let zone_at = |g: &Self, x: i32, y: i32| g.zone_cache[&tr][(y * g.w + x) as usize];
        let land_zone = zone_at(self, mx.clamp(0, self.w - 1), my.clamp(0, self.h - 1));
        let mut count = l.groups;
        while let Some((c, rw, _)) = self.pop(st) {
            if count <= 0 {
                break;
            }
            if land_zone == zone_at(self, c, rw)
                && (l.terrain < 0 || self.t(c, rw) as i32 == l.terrain)
                && (c <= min_x1 || c >= max_x || rw <= min_y1 || rw >= max_y0)
            {
                let (fx, fy) = Self::snap(m, c, rw);
                if self.check_placement(m, fx, fy, true, true, true, true) == 0 {
                    self.remove_area(c, rw, l.exclusion);
                    self.place_by_flag(l, c, rw, player, fx, fy);
                    count -= 1;
                } else if l.group_flag == 0 && self.nodes[st as usize].next == NIL {
                    self.make_new_object(player, l.obj_id, fx, fy);
                }
            }
        }
        self.deinit_stack(st);
    }

    fn group_count(&mut self, l: &ObjLine) -> i32 {
        let var = l.variance;
        let delta = self.rnd() * (var << 1) / 0x7fff - var;
        (l.per_group + delta).max(1)
    }

    fn place_group(&mut self, l: &ObjLine, mx: i32, my: i32, player: usize) {
        let st = self.new_head();
        self.make_placement_stack(st, mx, my, l.group_area);
        let mut count = self.group_count(l);
        let Some(m) = self.master(player, l.obj_id) else { return };
        while let Some((c, r, _)) = self.pop(st) {
            if count <= 0 {
                break;
            }
            if l.terrain < 0 || self.t(c, r) as i32 == l.terrain {
                let (fx, fy) = Self::snap(m, c, r);
                if self.check_placement(m, fx, fy, true, true, false, true) == 0 {
                    self.make_new_object(player, l.obj_id, fx, fy);
                    count -= 1;
                }
            }
        }
        self.deinit_stack(st);
    }

    /// `RGE_Master_Static_Object::alignment(.., center_flag 1)`.
    fn alignment(&self, m: &DatUnit, col: &mut f32, row: &mut f32) {
        let (rx, ry) = m.collision_size;
        let (mut dx1, mut dy1, mut dx2, mut dy2) = (*col - rx, *row - ry, *col + rx, *row + ry);
        let mw = self.w as f32 - 0.00001;
        let mh = self.h as f32 - 0.00001;
        if dx1 < 0.0 {
            dx1 = -dx1;
            dx2 += dx1;
            *col += dx1;
            dx1 = 0.0;
        }
        if dy1 < 0.0 {
            dy1 = -dy1;
            dy2 += dy1;
            *row += dy1;
            dy1 = 0.0;
        }
        if dx2 >= mw {
            dx1 += mw - dx2;
            *col += mw - dx2;
            dx2 = mw;
        }
        if dy2 >= mh {
            dy1 += mh - dy2;
            *row += mh - dy2;
            dy2 = mh;
        }
        let (dx1, dy1, dx2, dy2) = (dx1.abs(), dy1.abs(), dx2.abs(), dy2.abs());
        let dx1 = dx1 - (dx1 as i16) as f32;
        let dy1 = dy1 - (dy1 as i16) as f32;
        let dx2 = 1.0 - (dx2 - (dx2 as i16) as f32);
        let dy2 = 1.0 - (dy2 - (dy2 as i16) as f32);
        let ax = if dx1 + dx2 >= 1.0 {
            if dx1 > dx2 { *col + (1.0 - dx1) } else { *col - (1.0 - dx2) }
        } else {
            *col
        };
        let ay = if dy1 + dy2 >= 1.0 {
            if dy1 > dy2 { *row + (1.0 - dy1) } else { *row - (1.0 - dy2) }
        } else {
            *row
        };
        *col = ax;
        *row = ay;
    }

    fn place_cluster(&mut self, l: &ObjLine, mx: i32, my: i32, player: usize) {
        let st = self.new_head();
        let nd = self.node(mx, my);
        self.add_node(st, nd);
        let a = l.group_area;
        let (x0, y0) = ((mx - a).max(0), (my - a).max(0));
        let (x1, y1) = ((mx + a).min(self.w - 1), (my + a).min(self.h - 1));
        for y in y0..=y1 {
            for x in x0..=x1 {
                self.set_s(x, y, 1);
            }
        }
        let mut count = self.group_count(l);
        let Some(m) = self.master(player, l.obj_id) else { return };
        while let Some((x, y, _)) = self.pop(st) {
            if count <= 0 {
                break;
            }
            let (mut fx, mut fy) = Self::snap(m, x, y);
            self.alignment(m, &mut fx, &mut fy);
            if self.check_placement(m, fx, fy, true, true, false, true) == 0 {
                self.make_new_object(player, l.obj_id, fx, fy);
                count -= 1;
                self.set_s(x, y, 0);
                if x > x0 && self.s(x - 1, y) != 0 {
                    let r = self.rnd() as f32;
                    self.push(st, x - 1, y, 0.0, r);
                }
                if x < x1 && self.s(x + 1, y) != 0 {
                    let r = self.rnd() as f32;
                    self.push(st, x + 1, y, 0.0, r);
                }
                if y > y0 && self.s(x, y - 1) != 0 {
                    let r = self.rnd() as f32;
                    self.push(st, x, y - 1, 0.0, r);
                }
                if y < y1 && self.s(x, y + 1) != 0 {
                    let r = self.rnd() as f32;
                    self.push(st, x, y + 1, 0.0, r);
                }
            }
        }
        self.deinit_stack(st);
    }
}

// ==================================================================== database controller

/// `TRIBE_RMM_Database_Controller` state built by `init`.
struct Ctl {
    map_type: u8,
    n: i32,
    w: i32,
    h: i32,
    land: LandInfo,
    terrain: Vec<TerrainLine>,
    terrain_hot: Vec<HotSpot>,
    objects: Vec<ObjLine>,
    lands: Vec<LandPoint>,
    elev: Vec<ElevLine>,
    elev_hot: Vec<HotSpot>,
    cliffs: Option<CliffInfo>,
    shallows: Option<Vec<(i32, i32)>>,
}

/// `calc_land_start` writing into `land[land_index..]` (all placement types).
fn calc_land_start(g: &mut Gen<'_>, land: &mut [LandLine], land_index: usize, edge: i32, n: i32, src: &aoe_assets::DatRmmLand) {
    let (w, h) = (g.w, g.h);
    let _ = g.rnd();
    let mut radius2 = ((w - edge * 2) as f64 / (n.max(1) as f64).sqrt()) as f32;
    if n > 3 && n < 7 {
        radius2 *= 0.9;
    } else if n >= 7 {
        radius2 *= 0.8;
    }
    let bound_square = radius2 * radius2;
    let mut min_x = ((w / 2) as f64 - radius2 as f64 * 0.9) as i32;
    let mut min_y = ((h / 2) as f64 - radius2 as f64 * 0.9) as i32;
    let mut max_x = ((w / 2) as f64 + radius2 as f64 * 0.9) as i32;
    let mut max_y = ((h / 2) as f64 + radius2 as f64 * 0.9) as i32;
    if min_x <= edge {
        min_x = edge + 1;
    }
    if min_y <= edge {
        min_y = edge + 1;
    }
    if max_x >= w - edge - 1 {
        max_x = w - edge - 2;
    }
    if max_y >= h - edge - 1 {
        max_y = h - edge - 2;
    }
    let end = land_index + n.max(0) as usize;
    match src.placement_type {
        0 => {
            for l in &mut land[land_index..end] {
                l.x = g.rnd() * (w - edge * 2) / 0x7fff + edge;
                l.y = g.rnd() * (h - edge * 2) / 0x7fff + edge;
            }
        }
        1 => {
            for l in &mut land[land_index..end] {
                l.x = src.x;
                l.y = src.y;
            }
        }
        2 => {
            for index in land_index..end {
                let (mut x, mut y) = (0, 0);
                // The original loops until it succeeds; capped so a crowded map can't hang.
                for _ in 0..200_000 {
                    x = g.rnd() * (w - edge * 2) / 0x7fff + edge;
                    y = g.rnd() * (h - edge * 2) / 0x7fff + edge;
                    let mut not_done = false;
                    if x > min_x && x < max_x && y > min_y && y < max_y {
                        not_done = true;
                    } else {
                        // Bug kept: the scan restarts at the first land and a clash with the
                        // previous land moves that land to the rejected point.
                        for index2 in land_index..index {
                            let (dx, dy) = ((x - land[index2].x).abs(), (y - land[index2].y).abs());
                            if ((dx * dx + dy * dy) as f32) <= bound_square {
                                if index2 == index - 1 {
                                    land[index - 1].x = x;
                                    land[index - 1].y = y;
                                }
                                not_done = true;
                                break;
                            }
                        }
                    }
                    if !not_done {
                        break;
                    }
                }
                land[index].x = x;
                land[index].y = y;
            }
        }
        _ => {}
    }
}

fn hot_spots_for(map: &DatRandomMap, land: &LandInfo, n: i32) -> Vec<HotSpot> {
    let mut out = Vec::new();
    let mut idx = 0usize;
    for ml in &map.lands {
        if ml.radius < 0 {
            continue;
        }
        let copies = if ml.by_player_flag != 0 { n.max(0) as usize } else { 1 };
        for _ in 0..copies {
            let l = land.land.get(idx).copied().unwrap_or_default();
            out.push(HotSpot { x: l.x, y: l.y, radius: ml.radius, fade: ml.fade });
            idx += 1;
        }
    }
    out
}

impl Ctl {
    fn new(map_type: u8, n: i32, w: i32, h: i32) -> Self {
        Self {
            map_type,
            n,
            w,
            h,
            land: LandInfo { land: vec![LandLine::default(); 100], land_num: 0, base_terrain: 0, wall: [0; 4], wall_fade: 0 },
            terrain: Vec::new(),
            terrain_hot: Vec::new(),
            objects: Vec::new(),
            lands: Vec::new(),
            elev: Vec::new(),
            elev_hot: Vec::new(),
            cliffs: None,
            shallows: None,
        }
    }

    /// `RGE_RMM_Database_Controller::add_land_module`.
    fn rge_add_land_module(&mut self, g: &mut Gen<'_>, map: &DatRandomMap, fixed: bool, allied: &dyn Fn(usize, usize) -> bool) {
        let (w, h, n) = (self.w, self.h, self.n);
        let land_tile_num = map.grown_land_percent * w * h / 100;
        let edge = map.land_placement_edge;
        let li = &mut self.land;
        li.land_num = map.lands.iter().map(|l| if l.by_player_flag != 0 { n } else { 1 }).sum();
        li.base_terrain = map.base_terrain as u8;
        li.wall = [
            map.map_edge_buffer[0],
            map.map_edge_buffer[1],
            w - map.map_edge_buffer[2],
            h - map.map_edge_buffer[3],
        ];
        li.wall_fade = map.map_edge_fade as u8;
        let mut index2 = 0usize;
        for src in &map.lands {
            let fill = |l: &mut LandLine, zone: u8, size: i32, wall: [i32; 4], fade: u8| {
                l.terrain_type = src.terrain_type as i32;
                l.area = src.land_avoidance_tiles;
                l.base_size = src.base_square_radius;
                l.zone = zone;
                l.land_size = size;
                l.clumpiness = src.clumpiness_factor;
                l.wall = wall;
                l.wall_fade = fade;
            };
            let (wall, fade) = (li.wall, li.wall_fade);
            if src.by_player_flag != 0 {
                calc_land_start(g, &mut li.land, index2, edge, n, src);
                for player in 0..n {
                    let zone = if src.by_player_flag == 1 { src.zone } else { player as u8 };
                    let size = src.amount_of_land_used_percent as i32 * land_tile_num / (n * 100);
                    fill(&mut li.land[index2], zone, size, wall, fade);
                    index2 += 1;
                }
            } else {
                fill(&mut li.land[index2], src.zone, 0, wall, fade);
                calc_land_start(g, &mut li.land, index2, edge, 1, src);
                li.land[index2].land_size = src.amount_of_land_used_percent as i32 * land_tile_num / 100;
                index2 += 1;
            }
        }
        if !fixed {
            return;
        }
        let ln = (li.land_num as usize).min(8);
        if ln == 0 {
            return;
        }
        let mut distances = [[0usize; 8]; 8];
        for i1 in 0..ln {
            let mut d2 = [0i64; 8];
            for i in 0..ln {
                let (dx, dy) = ((li.land[i1].x - li.land[i].x) as i64, (li.land[i1].y - li.land[i].y) as i64);
                d2[i] = dx * dx + dy * dy;
                distances[i1][i] = i;
            }
            loop {
                let mut sorted = true;
                for i in 1..ln {
                    if d2[i - 1] > d2[i] {
                        d2.swap(i - 1, i);
                        distances[i1].swap(i - 1, i);
                        sorted = false;
                    }
                }
                if sorted {
                    break;
                }
            }
        }
        let mut player_teams = [-1i32; 8];
        let mut team_size = [0i32; 8];
        let mut current = 0i32;
        for i in 0..ln {
            if player_teams[i] == -1 {
                player_teams[i] = current;
                team_size[current as usize] = 1;
                for i1 in 0..ln {
                    if allied(i + 1, i1 + 1) {
                        player_teams[i1] = current;
                        team_size[current as usize] += 1;
                    }
                }
                current += 1;
            }
        }
        let mut claimed = [-1i32; 8];
        'teams: for t in 0..current {
            let mut index = 0usize;
            while index < ln && claimed[index] != -1 {
                index += 1;
            }
            if index >= ln {
                break;
            }
            let mut edge_n = 0;
            let mut wanted = team_size[t as usize] as usize;
            let mut guard = 0;
            while edge_n < team_size[t as usize] {
                guard += 1;
                if guard > 1000 {
                    break 'teams;
                }
                let mut got = false;
                for i2 in 0..wanted.min(ln) {
                    let c = distances[index][i2];
                    if claimed[c] == -1 {
                        claimed[c] = t;
                        got = true;
                        break;
                    }
                }
                if got {
                    edge_n += 1;
                    continue;
                }
                if wanted < ln {
                    wanted += 1;
                }
                let Some(start_land) = (0..ln).rev().map(|i2| distances[index][i2]).find(|&c| claimed[c] == -1) else {
                    break 'teams;
                };
                let mut other_team = -1;
                let mut other_land = usize::MAX;
                for ci in 0..ln {
                    let c = distances[start_land][ci];
                    if claimed[c] != t && claimed[c] > -1 {
                        other_team = claimed[c];
                        other_land = c;
                        for wi in 0..wanted.min(ln) {
                            let c2 = distances[index][wi];
                            if claimed[c2] == other_team {
                                other_land = c2;
                                break;
                            }
                        }
                        break;
                    }
                }
                if other_team < 0 || other_land >= ln {
                    break 'teams;
                }
                claimed[start_land] = other_team;
                claimed[other_land] = -1;
                // Bug kept: `distances[other_team]` indexes by team id.
                let ot = other_team as usize;
                for i2 in (0..ln).rev() {
                    let c = distances[ot.min(ln - 1)][i2];
                    if claimed[c] == other_team {
                        for wi in 0..ln {
                            let rep = distances[start_land][wi];
                            if claimed[rep] == -1 && rep != other_land {
                                claimed[c] = -1;
                                claimed[rep] = other_team;
                                break;
                            }
                        }
                    }
                }
            }
        }
        let mut hash = [usize::MAX; 8];
        for (i, &cl) in claimed.iter().enumerate().take(ln) {
            for i1 in 0..ln {
                if hash[i1] == usize::MAX && player_teams[i1] == cl {
                    hash[i1] = i;
                    break;
                }
            }
        }
        let pos: Vec<(i32, i32)> = (0..ln)
            .map(|i| {
                let j = if hash[i] < ln { hash[i] } else { i };
                (li.land[j].x, li.land[j].y)
            })
            .collect();
        for (i, (x, y)) in pos.into_iter().enumerate() {
            li.land[i].x = x;
            li.land[i].y = y;
        }
    }

    /// `TRIBE_RMM_Database_Controller::add_land_module`.
    fn add_land_module(&mut self, g: &mut Gen<'_>, map: &DatRandomMap, fixed: bool, allied: &dyn Fn(usize, usize) -> bool) {
        use map_type::*;
        let (w, h, t) = (self.w, self.h, self.map_type);
        let mut m = map.clone();
        if (t == CONTINENTAL || t == ISTHMAS) && w < 100 {
            m.land_placement_edge = if w >= 80 { 25 } else { 20 };
        }
        self.rge_add_land_module(g, &m, fixed, allied);
        let ln = self.land.land_num.max(0) as usize;
        if t < CONTINENTAL {
            let vals = [(0, -1), (1, -1), (2, w), (3, h)];
            for (k, v) in vals {
                if g.rnd() < 0x3fff {
                    self.land.wall[k] = v;
                    for l in &mut self.land.land[..ln] {
                        l.wall[k] = v;
                    }
                }
            }
        }
        if t == ISTHMAS {
            let pick = if g.rnd() < 0x3fff { [(0, -1), (2, w)] } else { [(1, -1), (3, h)] };
            for (k, v) in pick {
                self.land.wall[k] = v;
                for l in &mut self.land.land[..ln] {
                    l.wall[k] = v;
                }
            }
        }
        if (WATER_AND_LAND..=LAKE).contains(&t) || t == ISTHMAS {
            if g.rnd() < 0x3fff {
                let even_zero = g.rnd() < 0x3fff;
                for i in (0..ln).step_by(2) {
                    self.land.land[i].zone = if even_zero { 0 } else { i as u8 };
                }
                let odd_one = g.rnd() < 0x3fff;
                for i in (1..ln).step_by(2) {
                    self.land.land[i].zone = if odd_one { 1 } else { i as u8 };
                }
                // add_shallows_module
                self.shallows = Some(self.land.land[..ln].iter().map(|l| (l.x, l.y)).collect());
                g.rnd();
            } else if t == ALL_LAND {
                for l in &mut self.land.land[..ln] {
                    l.zone = 0;
                }
                self.land.base_terrain = 0;
            } else if t >= CONTINENTAL {
                for l in &mut self.land.land[..ln] {
                    l.zone = 0;
                }
            }
        }
        if t == CONTINENTAL || t == ISTHMAS {
            let mut edge = 20;
            if w < 100 {
                edge = if w >= 80 { 15 } else { 10 };
                let fix = |wall: &mut [i32; 4]| {
                    if wall[0] > 0 {
                        wall[0] = edge;
                    }
                    if wall[1] > 0 {
                        wall[1] = edge;
                    }
                    if wall[2] < w {
                        wall[2] = w - edge;
                    }
                    if wall[3] < h {
                        wall[3] = h - edge;
                    }
                };
                fix(&mut self.land.wall);
                for l in &mut self.land.land[..ln] {
                    fix(&mut l.wall);
                }
            }
            let d = edge + edge;
            let area = (w - d) * (h - d);
            let each = (area as f64 * 0.8) as i32;
            for l in &mut self.land.land[..ln] {
                l.land_size = each / self.land.land_num;
            }
        }
        g.rnd();
    }

    /// RGE + TRIBE `add_terrain_module`.
    fn add_terrain_module(&mut self, g: &mut Gen<'_>, map: &DatRandomMap) {
        let (w, h) = (self.w, self.h);
        let land_area = w * h * map.grown_land_percent / 100;
        self.terrain = map
            .terrains
            .iter()
            .map(|t| TerrainLine {
                terrain_size: ((t.terrain_percent * land_area) as f32 * 0.01f32) as i32,
                terrain_type: t.terrain_type,
                clumps: t.clumps,
                spacing: t.spacing,
                base_terrain_type: t.base_terrain_type,
                clumpiness: t.clumpiness_factor,
                avoid_hot_spots: 1,
            })
            .collect();
        self.terrain_hot = hot_spots_for(map, &self.land, self.n);
        // TRIBE part.
        let land_tile_num = map.grown_land_percent * w * h / 100;
        let ratio = land_tile_num as f32 * 0.00005f32;
        for t in &mut self.terrain {
            if t.terrain_type != 6 && ratio as f64 > 1.0 {
                t.clumps = (t.clumps as f32 * ratio) as i32;
            }
        }
        if g.rnd() < 0x1fff {
            for t in &mut self.terrain {
                match t.terrain_type {
                    13 => {
                        t.terrain_size *= 3;
                        t.clumps *= 3;
                        t.avoid_hot_spots = 2;
                    }
                    19 | 20 => {
                        t.terrain_size /= 2;
                        t.clumps /= 2;
                    }
                    10 => {
                        t.terrain_size /= 2;
                        t.clumps /= 2;
                        t.avoid_hot_spots = 2;
                    }
                    6 => {
                        t.terrain_size *= 2;
                        t.avoid_hot_spots = 0;
                    }
                    _ => {}
                }
            }
        } else {
            for t in &mut self.terrain {
                if t.terrain_type == 6 {
                    t.avoid_hot_spots = 0;
                } else if t.terrain_type == 10 || t.terrain_type == 13 {
                    t.avoid_hot_spots = 2;
                }
            }
        }
        g.rnd();
    }

    /// RGE + TRIBE `add_object_module`.
    fn add_object_module(&mut self, g: &mut Gen<'_>, map: &DatRandomMap) {
        use map_type::*;
        let (w, h, n) = (self.w, self.h, self.n);
        self.objects = map
            .objects
            .iter()
            .map(|o| ObjLine {
                obj_id: o.obj_id,
                terrain: o.terrain,
                group_flag: o.group_flag,
                scale_flag: o.scale_flag,
                per_group: o.object_number_per_group,
                variance: o.object_number_variance,
                groups: o.number_of_groups,
                group_area: o.group_area,
                player_id: o.player_id,
                land_id: o.land_id,
                inner: o.land_inner_radius,
                outer: o.land_outer_radius,
                exclusion: 1,
            })
            .collect();
        self.lands.clear();
        let by_player = |i: usize| map.lands.get(i).is_some_and(|l| l.by_player_flag != 0);
        let mut player = if by_player(0) { 1 } else { 0 };
        let mut mli = 0usize;
        for i in 0..self.land.land_num.max(0) as usize {
            let l = self.land.land[i];
            self.lands.push(LandPoint { x: l.x, y: l.y, id: map.lands.get(mli).map_or(0, |m| m.land_id), player_id: player });
            if player > 0 {
                player += 1;
                if player > n {
                    player = 0;
                }
            }
            if player == 0 {
                mli += 1;
                if by_player(mli) {
                    player = 1;
                }
            }
        }
        // TRIBE part.
        g.rnd();
        if self.map_type == LAKE {
            let ln = self.land.land_num.max(0) as usize;
            for i in (1..=ln).rev() {
                self.land.land[i] = self.land.land[i - 1];
            }
            let edge = w / 6;
            let lake = &mut self.land.land[0];
            lake.zone = ln as u8;
            lake.terrain_type = 1;
            lake.area = 7;
            lake.base_size = 2;
            lake.land_size = (((h - edge * 2) * (w - edge * 2)) as f64 * 0.7) as i32;
            lake.clumpiness = 10;
            lake.x = w / 2;
            lake.y = h / 2;
            lake.wall = [edge, edge, w - edge, h - edge];
            lake.wall_fade = 10;
            self.land.land_num += 1;
        }
        if self.map_type < WATER_AND_LAND {
            let mut count = g.rnd() * 4 / 0x7fff + 1;
            if count + n > 10 {
                count = 10 - n;
            }
            let ln = self.land.land_num;
            let adj = (w + h) * count / ln.max(1);
            for l in &mut self.land.land[..ln.max(0) as usize] {
                l.land_size -= adj;
            }
            let mut index = 0;
            while index < count {
                let li = (index + ln) as usize;
                let wall = self.land.wall;
                let fade = self.land.wall_fade;
                {
                    let l = &mut self.land.land[li];
                    l.terrain_type = 0;
                    l.area = 7;
                    l.base_size = 3;
                    l.zone = li as u8;
                    l.land_size = ((w + h) as f64 * 1.25) as i32;
                    l.clumpiness = 10;
                    l.wall = wall;
                    l.wall_fade = fade;
                }
                let mut tries = 0;
                let (mut x, mut y);
                loop {
                    tries += 1;
                    let mut done = true;
                    x = g.rnd() * (w - 16) / 0x7fff + 8;
                    y = g.rnd() * (h - 16) / 0x7fff + 8;
                    for prior in 0..ln as usize {
                        let (dx, dy) = (x - self.land.land[prior].x, y - self.land.land[prior].y);
                        if dx * dx + dy * dy < 400 {
                            done = false;
                            break;
                        }
                    }
                    if done || tries >= 1000 {
                        break;
                    }
                }
                if tries >= 1000 {
                    count = index;
                }
                self.land.land[li].x = x;
                self.land.land[li].y = y;
                let obj_id = if g.rnd() < 0x3fff { 0x66 } else { 0x42 };
                self.objects.push(ObjLine {
                    obj_id,
                    terrain: -1,
                    group_flag: 2,
                    scale_flag: 0,
                    per_group: 8,
                    variance: 0,
                    groups: 1,
                    group_area: 4,
                    player_id: 0,
                    land_id: li as i32,
                    inner: 0,
                    outer: 26,
                    exclusion: 0,
                });
                self.lands.push(LandPoint { x, y, id: li as i32, player_id: 0 });
                index += 1;
            }
            self.land.land_num += count;
        }
        for o in &mut self.objects {
            if o.land_id >= 0 {
                if matches!(o.obj_id, 0x3b | 0x41 | 0x42 | 0x66) {
                    o.exclusion = 12;
                }
            } else if o.land_id == -2 {
                match o.obj_id {
                    0x41 => o.exclusion = w / 8,
                    0x3b | 0x42 | 0x66 => o.exclusion = w / 6,
                    _ => {}
                }
            }
        }
        g.rnd();
    }

    /// RGE + TRIBE `add_elevation_module` (the four levels are fixed in the RGE code).
    fn add_elevation_module(&mut self, g: &mut Gen<'_>, map: &DatRandomMap) {
        let la = self.w * map.grown_land_percent * self.h / 100;
        let mk = |e, size, clumps, be, spacing| ElevLine {
            elevation_size: size,
            elevation: e,
            clumps,
            spacing,
            base_elevation: be,
            base_terrain_type: 0,
        };
        self.elev = vec![
            mk(1, la * 10 / 100, 10, 0, 2),
            mk(2, la * 8 / 100, 8, 1, 1),
            mk(3, la * 6 / 100, 6, 2, 1),
            mk(4, la * 4 / 100, 4, 3, 1),
        ];
        self.elev_hot = hot_spots_for(map, &self.land, self.n);
        let r = g.rnd();
        let mut scale = (70.0f32 - r as f32 * -0.0018311106f32) * 0.01f32;
        if self.map_type == map_type::HILLY {
            scale *= 5.0;
        }
        for e in &mut self.elev {
            e.elevation_size = (e.elevation_size as f32 * scale) as i32;
        }
        g.rnd();
    }

    /// Cliff setup at the end of `TRIBE_RMM_Database_Controller::init`.
    fn add_cliffs(&mut self, g: &mut Gen<'_>) {
        use map_type::*;
        if g.rnd() <= 0x1fff {
            return;
        }
        let w = self.w;
        let (mut size, mut length) = match w {
            ..=72 => (3, 10),
            ..=96 => (4, 12),
            ..=120 => (6, 14),
            ..=144 => (8, 16),
            ..=200 => (18, 20),
            _ => (28, 20),
        };
        match self.map_type {
            ALL_WATER => {
                size = 0;
                length = 0;
            }
            MOSTLY_WATER => {
                size -= 5;
                length -= 6;
            }
            WATER_AND_LAND => {
                size -= 3;
                length -= 2;
            }
            CONTINENTAL | LAKE | ISTHMAS => length -= 4,
            _ => {}
        }
        if length < 3 {
            length = 3;
        }
        let size_variance = if length - 3 <= 0 { 0 } else { (length - 3) / 2 };
        let info = CliffInfo {
            number: size,
            average_size: length - size_variance,
            size_variance,
            terrain_spacing: 2,
            cliff_spacing: 2,
            hot_spots: self.terrain_hot.iter().map(|h| (h.x, h.y, h.radius)).collect(),
        };
        if info.average_size > 0 && info.number > 0 {
            self.cliffs = Some(info);
        }
    }
}

/// Runs `RGE_Map::map_generate2` with the TRIBE random-map database.
pub fn generate(p: &RmmParams<'_>) -> Option<RmmMap> {
    let map = p.dat.random_maps.get(p.map_type as usize)?;
    let size = p.size.max(9);
    let n = p.players.len() as i32;
    let mut civ = vec![0usize];
    civ.extend(p.players.iter().map(|pl| pl.civ_index));
    let cells = (size * size) as usize;
    let mut g = Gen {
        dat: p.dat,
        w: size,
        h: size,
        terr: vec![0; cells],
        hgt: vec![1; cells],
        ttype: vec![0; cells],
        search: vec![0; cells],
        nodes: (0..cells as i32)
            .map(|i| Node { x: i % size, y: i / size, cost: 0.0, tot: 0.0, next: NIL, prev: NIL })
            .collect(),
        rand: MsvcRand::new(p.seed),
        civ,
        objs: Vec::new(),
        tile_objs: vec![Vec::new(); cells],
        zone_cache: HashMap::new(),
    };
    let teams: Vec<u8> = p.players.iter().map(|pl| pl.team).collect();
    // `RGE_Player::isAlly`-style check at setup: only a shared team above 1 is an alliance.
    let allied = |a: usize, b: usize| {
        a != b
            && matches!((teams.get(a - 1), teams.get(b - 1)), (Some(&ta), Some(&tb)) if ta == tb && ta > 1)
    };

    // srand(seed); clear_map (terrain 0, no objects).
    g.rand.srand(p.seed);
    // srand(seed); init.
    g.rand.srand(p.seed);
    let mut ctl = Ctl::new(p.map_type, n, size, size);
    ctl.add_land_module(&mut g, map, p.fixed_positions, &allied);
    ctl.add_terrain_module(&mut g, map);
    ctl.add_object_module(&mut g, map);
    ctl.add_elevation_module(&mut g, map);
    ctl.add_cliffs(&mut g);
    let land_origins: Vec<(i32, i32)> = ctl.land.land[..n.max(0) as usize].iter().map(|l| (l.x, l.y)).collect();

    // srand(seed); generate(): modules by schedule, rand() after the sort and after each.
    g.rand.srand(p.seed);
    g.rnd();
    let land = ctl.land.clone();
    g.land_generate(&land);
    g.rnd();
    if let Some(pts) = ctl.shallows.clone() {
        g.shallows_generate(&pts);
        g.rnd();
    }
    let (elev, ehot) = (ctl.elev.clone(), ctl.elev_hot.clone());
    g.elevation_generate(&elev, &ehot);
    g.rnd();
    if let Some(ci) = ctl.cliffs.clone() {
        g.cliffs_generate(&ci);
        g.rnd();
    }
    let (terr, thot) = (ctl.terrain.clone(), ctl.terrain_hot.clone());
    g.terrain_generate(&terr, &thot);
    g.rnd();
    let mut objects = ctl.objects.clone();
    let lands = ctl.lands.clone();
    g.objects_generate(&mut objects, &lands);
    g.rnd();
    // TRIBE generate: cliff marker terrain 16 back to grass.
    for t in &mut g.terr {
        if *t == 0x10 {
            *t = 0;
        }
    }
    let after_rand = g.rnd();

    // TRIBE_World::new_game: `RGE_RMM_Object_Generator(map, 0, world, 0, 0)` with
    // `add_quick_obj(id, 5, map_width / 5)` lines (land_id -1, exclusion zone width/5).
    let (mut artifact_count, mut ruin_count) = (0, 0);
    if p.random_game {
        let quick = |obj_id: i32, count: i32, er: i32| ObjLine {
            obj_id,
            terrain: -1,
            group_flag: 0,
            scale_flag: 0,
            per_group: 1,
            variance: 1,
            groups: count,
            group_area: 2,
            player_id: 0,
            land_id: -1,
            inner: 0,
            outer: 1,
            exclusion: er,
        };
        let mut lines = Vec::new();
        // `victory_type == 3 || rand() % 100 < 50` (standard victory: the rand is drawn).
        if g.rnd() % 100 < 50 {
            lines.push(quick(0x9f, 5, size / 5));
            artifact_count = 5;
        }
        if g.rnd() % 100 < 50 {
            lines.push(quick(0x9e, 5, size / 5));
            ruin_count = 5;
        }
        g.clear_stack();
        for line in &mut lines {
            g.generate_objects(line, &[]);
        }
        g.zone_cache.clear();
    }
    Some(RmmMap {
        width: size as usize,
        height: size as usize,
        terrain: g.terr,
        heights: g.hgt,
        objects: g.objs,
        land_origins,
        after_rand,
        artifact_count,
        ruin_count,
    })
}
