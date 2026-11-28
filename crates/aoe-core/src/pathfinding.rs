use crate::map::TileMap;
use glam::Vec2;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

const CELL_SIZE: usize = 4;

/// Standard corner/wall clearance radius (in tiles) for line-of-sight string-pulling.
pub const PATH_CLEARANCE: f32 = 0.25;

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
}

#[derive(Copy, Clone, Eq, PartialEq)]
struct Node {
    f_cost: i32,
    g_cost: i32,
    tile: (i32, i32),
}

impl Ord for Node {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .f_cost
            .cmp(&self.f_cost)
            .then_with(|| other.g_cost.cmp(&self.g_cost))
            .then_with(|| self.tile.cmp(&other.tile))
    }
}

impl PartialOrd for Node {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Returns `true` when world point `p` is inside map bounds and maintains at least
/// `clearance` distance from every blocked or water tile.
pub fn is_point_clear(map: &TileMap, p: Vec2, clearance: f32) -> bool {
    if p.x < clearance
        || p.y < clearance
        || p.x > map.width as f32 - clearance
        || p.y > map.height as f32 - clearance
    {
        return false;
    }
    let tx = p.x.floor() as i32;
    let ty = p.y.floor() as i32;
    if !map.is_walkable(tx, ty) {
        return false;
    }
    let eff_c = (clearance - 1e-3).max(0.0);
    if eff_c <= 0.0 {
        return true;
    }
    let c_sq = eff_c * eff_c;
    let min_cx = (p.x - clearance).floor() as i32;
    let max_cx = (p.x + clearance).floor() as i32;
    let min_cy = (p.y - clearance).floor() as i32;
    let max_cy = (p.y + clearance).floor() as i32;

    for cy in min_cy..=max_cy {
        for cx in min_cx..=max_cx {
            if map.is_walkable(cx, cy) {
                continue;
            }
            let closest = Vec2::new(
                p.x.clamp(cx as f32, cx as f32 + 1.0),
                p.y.clamp(cy as f32, cy as f32 + 1.0),
            );
            if p.distance_squared(closest) < c_sq {
                return false;
            }
        }
    }
    true
}

/// Deterministic supercover/clearance raycast from `from` to `to` without diagonal corner cutting.
pub fn has_line_of_sight(map: &TileMap, from: Vec2, to: Vec2, clearance: f32) -> bool {
    let delta = to - from;
    let dist = delta.length();
    if dist < 1e-4 {
        return is_point_clear(map, to, clearance);
    }

    // Step < PATH_CLEARANCE so consecutive samples cannot skip over a sealed diagonal corner.
    let step_len = 0.16_f32;
    let steps = (dist / step_len).ceil().max(1.0) as usize;
    let mut prev_tile = (from.x.floor() as i32, from.y.floor() as i32);

    for s in 1..=steps {
        let t = s as f32 / steps as f32;
        let p = from + delta * t;
        let cur_tile = (p.x.floor() as i32, p.y.floor() as i32);

        if cur_tile.0 != prev_tile.0
            && cur_tile.1 != prev_tile.1
            && (!map.is_walkable(cur_tile.0, prev_tile.1)
                || !map.is_walkable(prev_tile.0, cur_tile.1))
        {
            return false;
        }
        if !is_point_clear(map, p, clearance) {
            return false;
        }
        prev_tile = cur_tile;
    }
    true
}

/// Continuous circle-vs-tile collision solver that slides smoothly along obstacles
/// while strictly forbidding sealed diagonal corner crossing.
pub fn resolve_tile_collision(map: &TileMap, old_pos: Vec2, desired_pos: Vec2, radius: f32) -> Vec2 {
    let r = radius.clamp(0.18, 0.36);
    let max_x_bound = (map.width as f32 - r).max(r);
    let max_y_bound = (map.height as f32 - r).max(r);

    let mut cand = Vec2::new(
        desired_pos.x.clamp(r, max_x_bound),
        desired_pos.y.clamp(r, max_y_bound),
    );

    let old_tx = old_pos.x.floor() as i32;
    let old_ty = old_pos.y.floor() as i32;
    let old_walkable = map.is_walkable(old_tx, old_ty);

    if old_walkable {
        let new_tx = cand.x.floor() as i32;
        let new_ty = cand.y.floor() as i32;
        if old_tx != new_tx
            && old_ty != new_ty
            && (!map.is_walkable(new_tx, old_ty) || !map.is_walkable(old_tx, new_ty))
        {
            if map.is_walkable(new_tx, old_ty) {
                cand.y = old_pos.y;
            } else if map.is_walkable(old_tx, new_ty) {
                cand.x = old_pos.x;
            } else {
                cand = old_pos;
            }
        }
    }

    let mut p = cand;
    for _ in 0..2 {
        let min_x = (p.x - r - 0.05).floor() as i32;
        let max_x = (p.x + r + 0.05).floor() as i32;
        let min_y = (p.y - r - 0.05).floor() as i32;
        let max_y = (p.y + r + 0.05).floor() as i32;

        for ty in min_y..=max_y {
            for tx in min_x..=max_x {
                if map.is_walkable(tx, ty) {
                    continue;
                }
                let cx = p.x.clamp(tx as f32, tx as f32 + 1.0);
                let cy = p.y.clamp(ty as f32, ty as f32 + 1.0);
                let diff = Vec2::new(p.x - cx, p.y - cy);
                let d_sq = diff.length_squared();
                if d_sq < r * r {
                    if d_sq > 1e-8 {
                        let d = d_sq.sqrt();
                        p += (diff / d) * (r - d);
                    } else {
                        let left = p.x - tx as f32;
                        let right = (tx + 1) as f32 - p.x;
                        let top = p.y - ty as f32;
                        let bot = (ty + 1) as f32 - p.y;
                        let m = left.min(right).min(top).min(bot);
                        if (m - left).abs() < 1e-5 {
                            p.x = tx as f32 - r;
                        } else if (m - right).abs() < 1e-5 {
                            p.x = (tx + 1) as f32 + r;
                        } else if (m - top).abs() < 1e-5 {
                            p.y = ty as f32 - r;
                        } else {
                            p.y = (ty + 1) as f32 + r;
                        }
                    }
                }
            }
        }
        p.x = p.x.clamp(r, max_x_bound);
        p.y = p.y.clamp(r, max_y_bound);
    }

    let px = p.x.floor() as i32;
    let py = p.y.floor() as i32;
    if old_walkable {
        if !map.is_walkable(px, py) {
            return old_pos;
        }
        if px != old_tx
            && py != old_ty
            && (!map.is_walkable(px, old_ty) || !map.is_walkable(old_tx, py))
        {
            return old_pos;
        }
    }
    p
}

/// Bounded 8-directional A* pathfinder with LOS string-pulling and automatic blocked-goal snapping.
pub fn find_path(map: &TileMap, start: Vec2, goal: Vec2, max_nodes: usize) -> Vec<Vec2> {
    let _prof = crate::prof::PathTimer::new();
    let sx = (start.x.floor() as i32).clamp(0, map.width as i32 - 1);
    let sy = (start.y.floor() as i32).clamp(0, map.height as i32 - 1);
    let gx_raw = (goal.x.floor() as i32).clamp(0, map.width as i32 - 1);
    let gy_raw = (goal.y.floor() as i32).clamp(0, map.height as i32 - 1);

    let start_tile = if map.is_walkable(sx, sy) {
        (sx, sy)
    } else {
        nearest_walkable(map, (sx, sy), 3).unwrap_or((sx, sy))
    };

    let exact_goal_walkable = map.is_walkable(gx_raw, gy_raw);
    let goal_tile = if exact_goal_walkable {
        (gx_raw, gy_raw)
    } else {
        match nearest_walkable_from(map, (gx_raw, gy_raw), start_tile, 5) {
            Some(t) => t,
            None => return Vec::new(),
        }
    };

    let safe_goal = if exact_goal_walkable {
        let tile_center = Vec2::new(gx_raw as f32 + 0.5, gy_raw as f32 + 0.5);
        resolve_tile_collision(map, tile_center, goal, PATH_CLEARANCE)
    } else {
        Vec2::new(goal_tile.0 as f32 + 0.5, goal_tile.1 as f32 + 0.5)
    };

    if start_tile == goal_tile {
        return vec![safe_goal];
    }

    // Fast straight-line path on unobstructed terrain (true 360-degree movement with zero grid zig-zag).
    if map.is_walkable(sx, sy)
        && is_point_clear(map, start, 0.14)
        && start.distance(safe_goal) <= 36.0
        && has_line_of_sight(map, start, safe_goal, PATH_CLEARANCE)
    {
        return vec![safe_goal];
    }

    let mut open = BinaryHeap::new();
    let mut g_scores: HashMap<(i32, i32), i32> = HashMap::new();
    let mut came_from: HashMap<(i32, i32), (i32, i32)> = HashMap::new();

    let h0 = octile(start_tile, goal_tile);
    open.push(Node {
        f_cost: h0,
        g_cost: 0,
        tile: start_tile,
    });
    g_scores.insert(start_tile, 0);

    let mut best_tile = start_tile;
    let mut best_h = h0;
    let mut expanded = 0usize;

    const DIRS: [(i32, i32, i32); 8] = [
        (1, 0, 10),
        (-1, 0, 10),
        (0, 1, 10),
        (0, -1, 10),
        (1, 1, 14),
        (1, -1, 14),
        (-1, 1, 14),
        (-1, -1, 14),
    ];

    while let Some(cur) = open.pop() {
        if cur.tile == goal_tile {
            best_tile = goal_tile;
            break;
        }
        if let Some(&known_g) = g_scores.get(&cur.tile)
            && cur.g_cost > known_g
        {
            continue;
        }

        expanded += 1;
        if expanded >= max_nodes {
            break;
        }

        for (dx, dy, step_cost) in DIRS {
            let nx = cur.tile.0 + dx;
            let ny = cur.tile.1 + dy;
            if !map.is_walkable(nx, ny) {
                continue;
            }
            if dx != 0 && dy != 0 {
                // Prevent diagonal corner clipping around blocked tiles
                if !map.is_walkable(cur.tile.0 + dx, cur.tile.1)
                    || !map.is_walkable(cur.tile.0, cur.tile.1 + dy)
                {
                    continue;
                }
            }
            let ng = cur.g_cost + step_cost;
            let ntile = (nx, ny);
            if g_scores.get(&ntile).is_none_or(|&old| ng < old) {
                g_scores.insert(ntile, ng);
                came_from.insert(ntile, cur.tile);
                let h = octile(ntile, goal_tile);
                if h < best_h {
                    best_h = h;
                    best_tile = ntile;
                }
                open.push(Node {
                    f_cost: ng + h,
                    g_cost: ng,
                    tile: ntile,
                });
            }
        }
    }

    crate::prof::with(|c| c.path_expanded += expanded as u64);
    if best_tile == start_tile {
        crate::prof::with(|c| c.path_empty += 1);
        return Vec::new();
    }

    let mut rev_tiles = Vec::new();
    let mut cur = best_tile;
    while cur != start_tile {
        rev_tiles.push(cur);
        let Some(&prev) = came_from.get(&cur) else {
            break;
        };
        cur = prev;
    }
    rev_tiles.reverse();

    let mut raw: Vec<Vec2> = rev_tiles
        .into_iter()
        .map(|(x, y)| Vec2::new(x as f32 + 0.5, y as f32 + 0.5))
        .collect();
    if best_tile == goal_tile && !raw.is_empty() {
        *raw.last_mut().unwrap() = safe_goal;
    }

    smooth_waypoints(map, start, &raw)
}

/// Greedy forward string-pulling collapsing stair-stepped grid paths into minimal smooth corners.
fn smooth_waypoints(map: &TileMap, start: Vec2, raw: &[Vec2]) -> Vec<Vec2> {
    if raw.len() <= 1 {
        return raw.to_vec();
    }
    let mut smoothed = Vec::with_capacity(raw.len().min(16));
    let mut anchor = start;
    let mut i = 0usize;
    while i < raw.len() {
        let lookahead_end = (i + 32).min(raw.len() - 1);
        let mut furthest = i;
        for j in ((i + 1)..=lookahead_end).rev() {
            if has_line_of_sight(map, anchor, raw[j], PATH_CLEARANCE) {
                furthest = j;
                break;
            }
        }
        smoothed.push(raw[furthest]);
        anchor = raw[furthest];
        i = furthest + 1;
    }
    smoothed
}

fn nearest_walkable(map: &TileMap, center: (i32, i32), max_r: i32) -> Option<(i32, i32)> {
    nearest_walkable_from(map, center, center, max_r)
}

fn nearest_walkable_from(
    map: &TileMap,
    center: (i32, i32),
    ref_tile: (i32, i32),
    max_r: i32,
) -> Option<(i32, i32)> {
    let mut best: Option<((i32, i32), i32, i32)> = None;
    for r in 1..=max_r {
        for dy in -r..=r {
            for dx in -r..=r {
                let tx = center.0 + dx;
                let ty = center.1 + dy;
                if !map.is_walkable(tx, ty) {
                    continue;
                }
                let d_center = dx * dx + dy * dy;
                let rx = tx - ref_tile.0;
                let ry = ty - ref_tile.1;
                let d_ref = rx * rx + ry * ry;
                if best.is_none_or(|(_, bc, br)| (d_center, d_ref) < (bc, br)) {
                    best = Some(((tx, ty), d_center, d_ref));
                }
            }
        }
        if best.is_some() {
            break;
        }
    }
    best.map(|(t, _, _)| t)
}

#[inline]
fn octile(a: (i32, i32), b: (i32, i32)) -> i32 {
    let dx = (a.0 - b.0).abs();
    let dy = (a.1 - b.1).abs();
    let min = dx.min(dy);
    let max = dx.max(dy);
    14 * min + 10 * (max - min)
}
