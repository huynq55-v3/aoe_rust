pub mod dat;
pub mod drs;
pub mod palette;
pub mod slp;

use std::fs;
use std::path::{Path, PathBuf};

pub use dat::{
    DatBuildingExt, DatCiv, DatCombatExt, DatCost, DatEffect, DatEffectCommand, DatFile,
    DatGraphic, DatMissileExt, DatPlayerColor, DatRandomMap, DatRmmElevation, DatRmmLand, DatRmmObject,
    DatRmmTerrain, DatTech,
    DatMovingExt, DatStaticExt, DatTask, DatTerrain, DatTileSet, DatUnit, ElevationGraphic, GraphicDelta,
};
pub use drs::DrsArchive;
pub use palette::{PLAYER_COLOR_BASES, Palette};
pub use slp::{DecodedSprite, SlpFile, SlpFrameInfo};

#[derive(Debug, Clone)]
pub struct ResolvedSlpLayer {
    pub graphic_id: u16,
    pub slp_id: u32,
    pub offset_x: i16,
    pub offset_y: i16,
    pub frame_count: u16,
    pub angle_count: u16,
    pub mirroring_mode: i8,
    pub frame_duration: f32,
    pub is_damage_flame: bool,
}

#[derive(Debug, Clone)]
pub struct AoeAssets {
    pub dat: DatFile,
    pub palette: Palette,
    pub terrain_drs: DrsArchive,
    pub border_drs: Option<DrsArchive>,
    pub graphics_base: DrsArchive,
    pub graphics_ror: Option<DrsArchive>,
    pub interfac_base: DrsArchive,
    pub interfac_ror: Option<DrsArchive>,
}

impl AoeAssets {
    /// Loads Rise of Rome assets from `root` (e.g. `~/AOE1`), overlaying `data2/` on top of `data/`.
    pub fn load_from_dir(root: &Path) -> Result<Self, String> {
        let data_dir = find_child_ci(root, "data")
            .ok_or_else(|| format!("Missing 'data' directory in {}", root.display()))?;
        let data2_dir = find_child_ci(root, "data2");

        let terrain_path = find_child_ci(&data_dir, "terrain.drs")
            .ok_or_else(|| format!("Missing Terrain.drs in {}", data_dir.display()))?;
        let graphics_path = find_child_ci(&data_dir, "graphics.drs")
            .ok_or_else(|| format!("Missing graphics.drs in {}", data_dir.display()))?;
        let interfac_path = find_child_ci(&data_dir, "interfac.drs")
            .ok_or_else(|| format!("Missing Interfac.drs in {}", data_dir.display()))?;

        let terrain_drs = DrsArchive::load_file(&terrain_path)?;
        let border_drs = find_child_ci(&data_dir, "border.drs")
            .and_then(|p| DrsArchive::load_file(&p).ok());
        let graphics_base = DrsArchive::load_file(&graphics_path)?;
        let interfac_base = DrsArchive::load_file(&interfac_path)?;

        let graphics_ror = data2_dir
            .as_ref()
            .and_then(|d2| find_child_ci(d2, "graphics.drs"))
            .and_then(|p| DrsArchive::load_file(&p).ok());
        let interfac_ror = data2_dir
            .as_ref()
            .and_then(|d2| find_child_ci(d2, "interfac.drs"))
            .and_then(|p| DrsArchive::load_file(&p).ok());

        let dat_path = data2_dir
            .as_ref()
            .and_then(|d2| find_child_ci(d2, "empires.dat"))
            .or_else(|| find_child_ci(&data_dir, "empires.dat"))
            .ok_or_else(|| format!("Missing empires.dat in {}", root.display()))?;
        let dat = DatFile::load_file(&dat_path)?;

        let pal_bytes = interfac_base
            .get_bina(50500)
            .or_else(|| interfac_ror.as_ref().and_then(|a| a.get_bina(50501)))
            .ok_or("Missing JASC-PAL 50500 in Interfac.drs")?;
        let palette = Palette::from_jasc_pal(pal_bytes)?;

        Ok(Self {
            dat,
            palette,
            terrain_drs,
            border_drs,
            graphics_base,
            graphics_ror,
            interfac_base,
            interfac_ror,
        })
    }

    /// Looks up raw SLP bytes across RoR overlay -> base graphics -> terrain -> border -> interface.
    pub fn get_slp_bytes(&self, slp_id: u32) -> Option<&[u8]> {
        self.graphics_ror
            .as_ref()
            .and_then(|a| a.get_slp(slp_id))
            .or_else(|| self.graphics_base.get_slp(slp_id))
            .or_else(|| self.terrain_drs.get_slp(slp_id))
            .or_else(|| self.border_drs.as_ref().and_then(|a| a.get_slp(slp_id)))
            .or_else(|| self.interfac_ror.as_ref().and_then(|a| a.get_slp(slp_id)))
            .or_else(|| self.interfac_base.get_slp(slp_id))
    }

    /// Resolves a `DatGraphic` ID into all concrete SLP layers (primary sprite + delta overlays/flags).
    pub fn resolve_graphic(&self, graphic_id: i16) -> Vec<ResolvedSlpLayer> {
        let Ok(gid) = u16::try_from(graphic_id) else {
            return Vec::new();
        };
        let Some(g) = self.dat.graphics.get(&gid) else {
            return Vec::new();
        };

        let mut out = Vec::new();
        if g.slp_id >= 0 {
            let sid = g.slp_id as u32;
            if self.get_slp_bytes(sid).is_some() {
                out.push(ResolvedSlpLayer {
                    graphic_id: gid,
                    slp_id: sid,
                    offset_x: 0,
                    offset_y: 0,
                    frame_count: g.frame_count.max(1),
                    angle_count: g.angle_count.max(1),
                    mirroring_mode: g.mirroring_mode,
                    frame_duration: g.frame_duration.max(0.05),
                    is_damage_flame: is_flame_graphic(gid, &g.name),
                });
            }
        }

        for d in &g.deltas {
            if let Ok(dgid) = u16::try_from(d.graphic_id)
                && let Some(dg) = self.dat.graphics.get(&dgid)
                && dg.slp_id >= 0
            {
                let sid = dg.slp_id as u32;
                if self.get_slp_bytes(sid).is_some() {
                    out.push(ResolvedSlpLayer {
                        graphic_id: dgid,
                        slp_id: sid,
                        offset_x: d.offset_x,
                        offset_y: d.offset_y,
                        frame_count: dg.frame_count.max(1),
                        angle_count: dg.angle_count.max(1),
                        mirroring_mode: dg.mirroring_mode,
                        frame_duration: dg.frame_duration.max(0.05),
                        is_damage_flame: is_flame_graphic(dgid, &dg.name),
                    });
                }
            }
        }
        out
    }

    /// Parses an SLP by ID and decodes `frame` with `player_color_idx` (`0..8`) and optional `flip_x`.
    pub fn decode_slp_frame(
        &self,
        slp_id: u32,
        frame: usize,
        player_color_idx: u8,
        flip_x: bool,
    ) -> Option<DecodedSprite> {
        let bytes = self.get_slp_bytes(slp_id)?;
        let slp = SlpFile::parse(bytes).ok()?;
        let base = Palette::player_base(player_color_idx);
        slp.decode_frame(frame, &self.palette, base, flip_x)
    }

    /// Returns `(start_frame_index, flat_frame_count)` from `empires.dat` `elevation_graphics[0]`.
    pub fn terrain_flat_frames(&self, terrain_id: u16) -> (usize, usize) {
        if let Some(t) = self.dat.terrains.iter().find(|t| t.id == terrain_id) {
            let eg = t.elevation_graphics[0];
            let fc = eg.frame_count.max(1) as usize;
            let fi = eg.frame_index as usize;
            return (fi, fc);
        }
        match terrain_id {
            1 | 22 => (0, 4),
            _ => (0, 9),
        }
    }

    /// Returns the SLP frame index for a sloped terrain tile (`elev_idx` in `1..=16`).
    pub fn terrain_slope_frame(&self, terrain_id: u16, elev_idx: usize) -> Option<usize> {
        let t = self.dat.terrains.iter().find(|t| t.id == terrain_id)?;
        let eg = t.elevation_graphics.get(elev_idx)?;
        if eg.frame_count > 0 {
            Some(eg.frame_index as usize)
        } else {
            None
        }
    }
}

fn is_flame_graphic(gid: u16, name: &str) -> bool {
    gid == 324 || name.starts_with("Flame")
}

fn find_child_ci(dir: &Path, target_lower: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().eq_ignore_ascii_case(target_lower) {
            return Some(entry.path());
        }
    }
    None
}
