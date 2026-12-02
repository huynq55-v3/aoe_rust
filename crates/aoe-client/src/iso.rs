use aoe_core::TileMap;
use egui::{Pos2, Rect};
use glam::Vec2;

pub const TILE_W: f32 = 64.0;
pub const TILE_H: f32 = 32.0;
pub const ELEV_PX: f32 = 16.0;

#[derive(Debug, Clone)]
pub struct Camera {
    /// Center of the viewport in isometric pixel coordinates.
    pub pos: Vec2,
    pub zoom: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            pos: Vec2::ZERO,
            zoom: 1.0,
        }
    }
}

impl Camera {
    pub fn center_on_world(&mut self, world_pos: Vec2, elev: f32) {
        let mut iso = world_to_iso(world_pos);
        iso.y -= elev * ELEV_PX;
        self.pos = iso;
    }

    pub fn set_zoom_keeping_screen_point(
        &mut self,
        new_zoom: f32,
        screen_pos: Pos2,
        viewport: Rect,
    ) {
        let clamped = new_zoom.clamp(0.45, 2.5);
        let rel_before = Vec2::new(
            (screen_pos.x - viewport.center().x) / self.zoom,
            (screen_pos.y - viewport.center().y) / self.zoom,
        );
        let iso_under_cursor = self.pos + rel_before;
        self.zoom = clamped;
        let rel_after = Vec2::new(
            (screen_pos.x - viewport.center().x) / self.zoom,
            (screen_pos.y - viewport.center().y) / self.zoom,
        );
        self.pos = iso_under_cursor - rel_after;
    }
}

#[inline]
pub fn world_to_iso(w: Vec2) -> Vec2 {
    Vec2::new(
        (w.x - w.y) * (TILE_W * 0.5),
        (w.x + w.y) * (TILE_H * 0.5),
    )
}

#[inline]
pub fn iso_to_world(iso: Vec2) -> Vec2 {
    Vec2::new(iso.x / TILE_W + iso.y / TILE_H, iso.y / TILE_H - iso.x / TILE_W)
}

#[inline]
pub fn world_to_screen_elev(w: Vec2, elev: f32, cam: &Camera, viewport: Rect) -> Pos2 {
    let mut iso = world_to_iso(w);
    iso.y -= elev * ELEV_PX;
    let rel = (iso - cam.pos) * cam.zoom;
    Pos2::new(viewport.center().x + rel.x, viewport.center().y + rel.y)
}

#[inline]
pub fn screen_to_world(s: Pos2, cam: &Camera, viewport: Rect) -> Vec2 {
    let rel = Vec2::new(
        (s.x - viewport.center().x) / cam.zoom,
        (s.y - viewport.center().y) / cam.zoom,
    );
    iso_to_world(cam.pos + rel)
}

/// Accounts for 3D terrain elevation via fixed-point refinement for accurate hill clicking.
pub fn screen_to_world_elev(s: Pos2, cam: &Camera, viewport: Rect, map: &TileMap) -> Vec2 {
    let rel = Vec2::new(
        (s.x - viewport.center().x) / cam.zoom,
        (s.y - viewport.center().y) / cam.zoom,
    );
    let iso_screen = cam.pos + rel;
    let mut w = iso_to_world(iso_screen);
    for _ in 0..3 {
        let elev = map.elevation_at_world(w);
        let iso_flat = Vec2::new(iso_screen.x, iso_screen.y + elev * ELEV_PX);
        w = iso_to_world(iso_flat);
    }
    w
}

/// Computes conservative `(min_x, max_x, min_y, max_y)` tile bounds visible inside `viewport`.
pub fn visible_tile_bounds(
    cam: &Camera,
    viewport: Rect,
    map_w: usize,
    map_h: usize,
) -> (i32, i32, i32, i32) {
    let corners = [
        screen_to_world(viewport.left_top(), cam, viewport),
        screen_to_world(viewport.right_top(), cam, viewport),
        screen_to_world(viewport.left_bottom(), cam, viewport),
        screen_to_world(viewport.right_bottom(), cam, viewport),
    ];
    let mut min_x = f32::MAX;
    let mut max_x = f32::MIN;
    let mut min_y = f32::MAX;
    let mut max_y = f32::MIN;
    for c in corners {
        min_x = min_x.min(c.x);
        max_x = max_x.max(c.x);
        min_y = min_y.min(c.y);
        max_y = max_y.max(c.y);
    }
    (
        (min_x.floor() as i32 - 4).max(0),
        (max_x.ceil() as i32 + 5).min(map_w as i32 - 1),
        (min_y.floor() as i32 - 4).max(0),
        (max_y.ceil() as i32 + 5).min(map_h as i32 - 1),
    )
}

/// Shortest-path angular interpolation in radians.
#[inline]
pub fn lerp_angle(from: f32, to: f32, t: f32) -> f32 {
    let diff = (to - from + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
        - std::f32::consts::PI;
    from + diff * t
}

#[inline]
fn world_angle_to_screen_angle(facing_angle: f32) -> f32 {
    let dx = facing_angle.cos();
    let dy = facing_angle.sin();
    let sx = dx - dy;
    let sy = (dx + dy) * 0.5;
    (-sx).atan2(sy).rem_euclid(std::f32::consts::TAU)
}

#[inline]
fn octant_to_slp_facet(octant: usize, angle_count: u16, mirroring_mode: i8) -> (usize, bool) {
    if angle_count >= 5 && mirroring_mode > 0 {
        match octant {
            0 => (0, false),
            1 => (1, false),
            2 => (2, false),
            3 => (3, false),
            4 => (4, false),
            5 => (3, true),
            6 => (2, true),
            _ => (1, true),
        }
    } else {
        let idx = (octant * angle_count as usize / 8) % angle_count as usize;
        (idx, false)
    }
}

/// Maps world-space facing angle to AoE1 SLP `(stored_angle_index, flip_x, octant)`
/// with +/-8 degree boundary hysteresis to eliminate sprite direction flickering.
pub fn angle_to_slp_facet_hysteresis(
    facing_angle: f32,
    prev_octant: Option<u8>,
    angle_count: u16,
    mirroring_mode: i8,
) -> (usize, bool, u8) {
    if angle_count <= 1 {
        return (0, false, 0);
    }
    let scr_ang = world_angle_to_screen_angle(facing_angle);
    let fresh = ((scr_ang / std::f32::consts::TAU) * 8.0).round() as usize % 8;
    let octant = if let Some(prev) = prev_octant {
        let prev_idx = (prev as usize) % 8;
        let prev_center = (prev_idx as f32) * (std::f32::consts::TAU / 8.0);
        let diff = (scr_ang - prev_center + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
            - std::f32::consts::PI;
        if diff.abs() <= (std::f32::consts::TAU / 16.0) + 8.0_f32.to_radians() {
            prev_idx
        } else {
            fresh
        }
    } else {
        fresh
    };
    let (idx, flip_x) = octant_to_slp_facet(octant, angle_count, mirroring_mode);
    (idx, flip_x, octant as u8)
}

/// Computes normalized 2:1 isometric diamond edge-pan direction when pointer crosses any edge.
/// Strip along the bottom edge of the screen (under the HUD) where the pointer pans the map
/// down; elsewhere over the HUD the map never pans.
pub const BOTTOM_PAN_STRIP: f32 = 8.0;

pub fn diamond_edge_pan_dir(
    pos: Pos2,
    viewport: Rect,
    screen: Rect,
    block_bottom: bool,
    block_right: bool,
) -> Option<Vec2> {
    // Down pans at the bottom edge of the screen (under the HUD), like the top edge;
    // elsewhere over the HUD nothing pans.
    let on_bottom = !block_bottom && pos.y >= screen.max.y - BOTTOM_PAN_STRIP;
    if pos.y > viewport.max.y && !on_bottom {
        return None;
    }
    let on_left = pos.x <= screen.min.x + 22.0;
    let on_right = !block_right && pos.x >= screen.max.x - 22.0;
    let on_top = pos.y <= viewport.min.y + 8.0;
    if !(on_left || on_right || on_top || on_bottom) {
        return None;
    }

    let c = viewport.center();
    let hw = (viewport.width() * 0.5).max(1.0);
    let hh = (viewport.height() * 0.5).max(1.0);
    let nx = ((pos.x - c.x) / hw).clamp(-1.0, 1.0);
    let ny = ((pos.y - c.y) / hh).clamp(-1.0, 1.0);
    let v = Vec2::new(nx * 2.0, ny);
    if v.length_squared() < 1e-6 {
        None
    } else {
        Some(v.normalize())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_screen_and_viewport() -> (Rect, Rect) {
        let screen = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1600.0, 900.0));
        let viewport = Rect::from_min_max(Pos2::new(0.0, 32.0), Pos2::new(1600.0, 728.0));
        (screen, viewport)
    }

    #[test]
    fn diamond_edge_pan_interior_is_none() {
        let (screen, viewport) = test_screen_and_viewport();
        assert_eq!(
            diamond_edge_pan_dir(viewport.center(), viewport, screen, false, false),
            None
        );
    }

    #[test]
    fn diamond_edge_pan_top_and_diagonal_vectors() {
        let (screen, viewport) = test_screen_and_viewport();
        let top_center = Pos2::new(viewport.center().x, viewport.min.y);
        let dir_top = diamond_edge_pan_dir(top_center, viewport, screen, false, false).unwrap();
        assert!(dir_top.x.abs() < 1e-4 && (dir_top.y + 1.0).abs() < 1e-4);

        let top_slight_left = Pos2::new(
            viewport.center().x - viewport.width() * 0.5 * 0.25,
            viewport.min.y,
        );
        let dir_sl = diamond_edge_pan_dir(top_slight_left, viewport, screen, false, false).unwrap();
        assert!(dir_sl.x < -0.35 && dir_sl.y < -0.8, "got {dir_sl:?}");

        let top_left_corner = Pos2::new(viewport.min.x, viewport.min.y);
        let dir_nw = diamond_edge_pan_dir(top_left_corner, viewport, screen, false, false).unwrap();
        let want_nw = Vec2::new(-2.0, -1.0).normalize();
        assert!(dir_nw.distance(want_nw) < 1e-4, "got {dir_nw:?}");
    }

    #[test]
    fn diamond_edge_pan_left_corner_and_blocks() {
        let (screen, viewport) = test_screen_and_viewport();
        let left_mid = Pos2::new(screen.min.x, viewport.center().y);
        let dir_l = diamond_edge_pan_dir(left_mid, viewport, screen, false, false).unwrap();
        assert!((dir_l.x + 1.0).abs() < 1e-4 && dir_l.y.abs() < 1e-4);

        let bot_right = Pos2::new(screen.max.x, screen.max.y);
        let dir_se = diamond_edge_pan_dir(bot_right, viewport, screen, false, false).unwrap();
        let want_se = Vec2::new(2.0, 1.0).normalize();
        assert!(dir_se.distance(want_se) < 1e-4, "got {dir_se:?}");

        let bot_mid = Pos2::new(viewport.center().x, screen.max.y);
        assert_eq!(
            diamond_edge_pan_dir(bot_mid, viewport, screen, true, false),
            None
        );

        // The screen's bottom edge (under the HUD) pans down; the map's bottom and the rest
        // of the HUD do not.
        let strip = Pos2::new(viewport.center().x, screen.max.y - BOTTOM_PAN_STRIP * 0.5);
        let d = diamond_edge_pan_dir(strip, viewport, screen, false, false).unwrap();
        assert!(d.y > 0.99, "got {d:?}");
        let map_bottom = Pos2::new(viewport.center().x, viewport.max.y - 2.0);
        assert_eq!(diamond_edge_pan_dir(map_bottom, viewport, screen, false, false), None);
        let above = Pos2::new(viewport.center().x, screen.max.y - BOTTOM_PAN_STRIP - 4.0);
        assert_eq!(diamond_edge_pan_dir(above, viewport, screen, false, false), None);
        let hud = Pos2::new(viewport.center().x, viewport.max.y + 2.0);
        assert_eq!(diamond_edge_pan_dir(hud, viewport, screen, false, false), None);
        let hud_left = Pos2::new(screen.min.x, viewport.max.y + 30.0);
        assert_eq!(diamond_edge_pan_dir(hud_left, viewport, screen, false, false), None);
    }
}

/// Stored frame of a sprite with `angle_count` facets for a world angle, as the original
/// picks it: `RGE_Moving_Object::set_angle` (`facet = (angle - π/4)·n/2π + 0.5`) then
/// `RGE_Sprite::get_facetindex` (DAT `mirroring_mode` is the sprite's `mirror_flag`).
/// This view is the original's turned 90°, so the angle is turned by 90° first to get
/// the frame that shows the same screen direction here.
pub fn angle_to_facet_n(facing_angle: f32, angle_count: u16, mirroring_mode: i8) -> (usize, bool) {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, TAU};
    let n = angle_count.max(1) as i32;
    if n <= 1 {
        return (0, false);
    }
    let a = (facing_angle + FRAC_PI_2).rem_euclid(TAU);
    let mut t = (a - FRAC_PI_4) * n as f32 / TAU + 0.5;
    if t < 0.0 {
        t += n as f32;
    }
    let facet = (t as i32).rem_euclid(n);
    let mirror = mirroring_mode as i32;
    if mirror == 0 {
        return (facet as usize, false);
    }
    if n == 2 {
        return (0, facet != 0);
    }
    let q = n >> 2;
    if facet > mirror || facet < q {
        let half = n >> 1;
        let i = if facet > half { half - facet + n } else { half - facet };
        ((i - q).max(0) as usize, true)
    } else {
        ((facet - q) as usize, false)
    }
}
