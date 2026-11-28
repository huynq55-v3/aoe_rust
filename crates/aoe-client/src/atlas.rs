use aoe_assets::{AoeAssets, DecodedSprite, SlpFile};
use aoe_core::{TerrainKind, UnitKind};
use std::collections::HashMap;

pub const ATLAS_SIZE: u32 = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AtlasKey {
    pub slp_id: u32,
    pub frame: u16,
    pub player_color: u8,
    pub flip_x: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct AtlasRegion {
    pub page: usize,
    pub uv_rect: [f32; 4],
    pub width: u32,
    pub height: u32,
    pub hotspot_x: i32,
    pub hotspot_y: i32,
}

#[derive(Debug, Clone)]
pub struct PendingUpload {
    pub page: usize,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

struct PageShelf {
    cur_x: u32,
    cur_y: u32,
    row_h: u32,
}

pub struct SpriteAtlas {
    entries: HashMap<AtlasKey, Option<AtlasRegion>>,
    pages: Vec<PageShelf>,
    pub pending_uploads: Vec<PendingUpload>,
    pub solid_region: AtlasRegion,
    slp_frame_counts: HashMap<u32, usize>,
}

impl SpriteAtlas {
    pub fn new() -> Self {
        let mut atlas = Self {
            entries: HashMap::new(),
            pages: vec![PageShelf {
                cur_x: 0,
                cur_y: 0,
                row_h: 0,
            }],
            pending_uploads: Vec::new(),
            solid_region: AtlasRegion {
                page: 0,
                uv_rect: [0.0, 0.0, 0.0, 0.0],
                width: 1,
                height: 1,
                hotspot_x: 0,
                hotspot_y: 0,
            },
            slp_frame_counts: HashMap::new(),
        };

        let white = vec![255, 255, 255, 255];
        let solid = atlas.allocate_and_queue(1, 1, 0, 0, white);
        atlas.solid_region = solid;
        atlas
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub fn slp_frame_count(&mut self, assets: Option<&AoeAssets>, slp_id: u32) -> usize {
        *self.slp_frame_counts.entry(slp_id).or_insert_with(|| {
            assets
                .and_then(|a| a.get_slp_bytes(slp_id))
                .and_then(|b| SlpFile::parse(b).ok())
                .map(|s| s.num_frames as usize)
                .unwrap_or(1)
                .max(1)
        })
    }

    pub fn get_or_load(
        &mut self,
        key: AtlasKey,
        assets: Option<&AoeAssets>,
        fallback_kind: Option<UnitKind>,
        fallback_terrain: Option<TerrainKind>,
    ) -> Option<AtlasRegion> {
        if let Some(cached) = self.entries.get(&key) {
            return *cached;
        }

        let decoded = if let Some(assets) = assets {
            assets.decode_slp_frame(key.slp_id, key.frame as usize, key.player_color, key.flip_x)
        } else if let Some(tk) = fallback_terrain {
            Some(procedural_terrain_tile(tk))
        } else {
            fallback_kind.map(|k| procedural_unit_sprite(k, key.player_color))
        };

        let region = decoded.map(|sp| {
            self.allocate_and_queue(sp.width, sp.height, sp.hotspot_x, sp.hotspot_y, sp.rgba)
        });
        self.entries.insert(key, region);
        region
    }

    pub fn get_procedural_terrain(&mut self, terrain: TerrainKind) -> AtlasRegion {
        let key = AtlasKey {
            slp_id: 900_000 + terrain as u32,
            frame: 0,
            player_color: 0,
            flip_x: false,
        };
        if let Some(Some(reg)) = self.entries.get(&key) {
            return *reg;
        }
        let sp = procedural_terrain_tile(terrain);
        let reg = self.allocate_and_queue(sp.width, sp.height, sp.hotspot_x, sp.hotspot_y, sp.rgba);
        self.entries.insert(key, Some(reg));
        reg
    }

    pub fn get_procedural_unit(&mut self, kind: UnitKind, player_color: u8) -> AtlasRegion {
        let key = AtlasKey {
            slp_id: 910_000 + kind as u32,
            frame: 0,
            player_color,
            flip_x: false,
        };
        if let Some(Some(reg)) = self.entries.get(&key) {
            return *reg;
        }
        let sp = procedural_unit_sprite(kind, player_color);
        let reg = self.allocate_and_queue(sp.width, sp.height, sp.hotspot_x, sp.hotspot_y, sp.rgba);
        self.entries.insert(key, Some(reg));
        reg
    }

    fn allocate_and_queue(
        &mut self,
        w: u32,
        h: u32,
        hotspot_x: i32,
        hotspot_y: i32,
        rgba: Vec<u8>,
    ) -> AtlasRegion {
        let pad = 1u32;
        let alloc_w = (w + pad * 2).min(ATLAS_SIZE);
        let alloc_h = (h + pad * 2).min(ATLAS_SIZE);

        let mut page_idx = self.pages.len() - 1;
        {
            let shelf = &mut self.pages[page_idx];
            if shelf.cur_x + alloc_w > ATLAS_SIZE {
                shelf.cur_x = 0;
                shelf.cur_y += shelf.row_h;
                shelf.row_h = 0;
            }
            if shelf.cur_y + alloc_h > ATLAS_SIZE {
                self.pages.push(PageShelf {
                    cur_x: 0,
                    cur_y: 0,
                    row_h: 0,
                });
                page_idx = self.pages.len() - 1;
            }
        }

        let shelf = &mut self.pages[page_idx];
        let px = shelf.cur_x + pad;
        let py = shelf.cur_y + pad;
        shelf.cur_x += alloc_w;
        shelf.row_h = shelf.row_h.max(alloc_h);

        self.pending_uploads.push(PendingUpload {
            page: page_idx,
            x: px,
            y: py,
            width: w,
            height: h,
            rgba,
        });

        let inv = 1.0 / ATLAS_SIZE as f32;
        AtlasRegion {
            page: page_idx,
            uv_rect: [
                px as f32 * inv,
                py as f32 * inv,
                (px + w) as f32 * inv,
                (py + h) as f32 * inv,
            ],
            width: w,
            height: h,
            hotspot_x,
            hotspot_y,
        }
    }
}

fn procedural_terrain_tile(terrain: TerrainKind) -> DecodedSprite {
    let w = 65u32;
    let h = 33u32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let base = terrain.minimap_rgb();
    for y in 0..h as i32 {
        let dy = (y - 16).abs();
        let half_w = 32 - dy * 2;
        for x in (32 - half_w)..=(32 + half_w) {
            let edge = x == 32 - half_w || x == 32 + half_w;
            let mul = if edge { 0.88 } else { 1.0 };
            let p = ((y as u32 * w + x as u32) * 4) as usize;
            rgba[p] = (base[0] as f32 * mul) as u8;
            rgba[p + 1] = (base[1] as f32 * mul) as u8;
            rgba[p + 2] = (base[2] as f32 * mul) as u8;
            rgba[p + 3] = 255;
        }
    }
    DecodedSprite {
        width: w,
        height: h,
        hotspot_x: 0,
        hotspot_y: 0,
        rgba,
    }
}

fn procedural_unit_sprite(kind: UnitKind, player_color: u8) -> DecodedSprite {
    let (w, h, col): (u32, u32, [u8; 4]) = if kind.is_building() {
        let c = if player_color == 0 {
            [70, 130, 220, 255]
        } else {
            [210, 65, 55, 255]
        };
        (80, 56, c)
    } else if kind.is_gaia_resource() || kind.is_wildlife() {
        let c = match kind {
            UnitKind::Tree => [34, 108, 38, 255],
            UnitKind::BerryBush => [175, 45, 75, 255],
            UnitKind::GoldMine => [230, 190, 45, 255],
            UnitKind::StoneMine => [155, 160, 168, 255],
            _ => [180, 135, 80, 255],
        };
        (28, 36, c)
    } else {
        let c = if player_color == 0 {
            [75, 145, 240, 255]
        } else {
            [225, 70, 60, 255]
        };
        (22, 32, c)
    };
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    for y in 0..h {
        for x in 0..w {
            let dx = (x as f32 - cx) / (w as f32 * 0.45);
            let dy = (y as f32 - cy) / (h as f32 * 0.45);
            let d = dx * dx + dy * dy;
            if d <= 1.0 {
                let border = d > 0.72;
                let p = ((y * w + x) * 4) as usize;
                rgba[p] = if border { 20 } else { col[0] };
                rgba[p + 1] = if border { 20 } else { col[1] };
                rgba[p + 2] = if border { 20 } else { col[2] };
                rgba[p + 3] = 255;
            }
        }
    }
    DecodedSprite {
        width: w,
        height: h,
        hotspot_x: (w / 2) as i32,
        hotspot_y: (h - 6) as i32,
        rgba,
    }
}
