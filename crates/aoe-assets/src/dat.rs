use flate2::read::DeflateDecoder;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphicDelta {
    pub graphic_id: i16,
    pub offset_x: i16,
    pub offset_y: i16,
    pub display_angle: i16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatGraphic {
    pub id: u16,
    pub name: String,
    pub filename: String,
    pub slp_id: i32,
    pub layer: u8,
    pub frame_count: u16,
    pub angle_count: u16,
    pub speed_mult: f32,
    pub frame_duration: f32,
    pub replay_delay: f32,
    pub mirroring_mode: i8,
    /// `RGE_Sprite::flags` (bit 1 = random facing on creation, `move_obj.cpp:153`).
    #[serde(default)]
    pub flags: u8,
    pub deltas: Vec<GraphicDelta>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct ElevationGraphic {
    pub frame_count: u16,
    pub anim_count: u16,
    pub frame_index: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatTerrain {
    pub id: u16,
    pub enabled: bool,
    pub name: String,
    pub filename: String,
    pub slp_id: i32,
    pub colors: [u8; 3],
    pub elevation_graphics: [ElevationGraphic; 19],
}

/// One `RGE_Color_Table` entry of the DAT.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatPlayerColor {
    pub name: String,
    pub id: i16,
    pub resource_id: i16,
    pub map_color: u8,
    pub kind: u8,
}

/// `RGE_Tile_Set` fields used by map generation (`map.h`, 408 bytes in the DAT).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatTileSet {
    pub loaded: u8,
    pub slp_id: i32,
    pub passable_terrain: u8,
    pub impassable_terrain: u8,
    /// `tiles[tile_type].count`: frames per slope type (0 = terrain can't take that slope).
    pub tile_counts: [i16; 19],
    pub terrain_to_draw: i16,
    /// Terrain objects (`obj_types`, `obj_density` per 1000, `obj_placement_flag`): all 30
    /// slots; the first `num_obj_type` are in use.
    pub obj_types: Vec<i16>,
    pub obj_density: Vec<i16>,
    pub obj_placement_flag: Vec<u8>,
    pub num_obj_type: i16,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct DatTask {
    pub action_type: i16,
    pub class_id: i16,
    pub unit_id: i16,
    pub moving_graphic: i16,
    pub proceeding_graphic: i16,
    pub working_graphic: i16,
    pub carrying_graphic: i16,
    /// Remaining `RGE_Task` fields (`task.cpp` load order).
    pub task_type: i16,
    pub id: i16,
    pub is_default: u8,
    pub terrain_id: i16,
    /// `attribute_type` .. `attribute_type4` (resource read / modifier / deposit / extra).
    pub attribute_types: [i16; 4],
    pub work_val1: f32,
    pub work_val2: f32,
    pub work_range: f32,
    pub search_flag: u8,
    pub search_wait_time: f32,
    pub combat_level: u8,
    pub combat_level_flag: u8,
    pub work_flag: i16,
    pub work_flag2: i16,
    pub owner_type: u8,
    pub holding_attr: u8,
    pub state_building: u8,
}

/// One `RGE_Effect_Command` (`effects.cpp` load order). Meaning of the fields depends on
/// `command` (see `RGE_Effects::do_effect` / `TRIBE_Effects::do_effect`):
/// - 0 set, 4 add, 5 multiply a master-object attribute: `a` = unit id (or -1), `b` = class
///   (used when `a < 0`), `c` = attribute index, `amount` = value.
/// - 1 player resource/attribute: `a` = attribute, `b` = 0 set / 1 add.
/// - 2 enable/disable unit: `a` = unit id, `b` = on/off.
/// - 3 upgrade unit: copy master `b` into `a`.
/// - 101 tech cost (no-op in the shipped game), 102 disable tech `amount`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct DatEffectCommand {
    pub command: u8,
    pub a: i16,
    pub b: i16,
    pub c: i16,
    pub amount: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatEffect {
    pub id: usize,
    pub name: String,
    pub commands: Vec<DatEffectCommand>,
}

/// One research (`Tech_Tree` in `tech.cpp`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatTech {
    pub id: usize,
    pub name: String,
    pub required_techs: [i16; 4],
    /// (resource, amount, used flag).
    pub costs: [(i16, i16, u8); 3],
    pub required_count: i16,
    /// Building that researches it (-1: none, e.g. civ/age effects).
    pub location: i16,
    pub string_id: i16,
    pub string_id2: i16,
    /// Research time in seconds.
    pub research_time: i16,
    /// Index into `DatFile::effects`.
    pub effect: i16,
    pub track: i16,
    pub icon: i16,
    pub button_location: u8,
}

/// `RGE_Land_Data_Entry` (`rmm_dbct.h`, 0x2C bytes with MSVC padding).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct DatRmmLand {
    pub land_id: i32,
    pub terrain_type: u8,
    pub land_avoidance_tiles: i32,
    pub base_square_radius: i32,
    pub zone: u8,
    pub placement_type: u8,
    pub x: i32,
    pub y: i32,
    pub amount_of_land_used_percent: u8,
    pub by_player_flag: u8,
    pub radius: i32,
    pub fade: i32,
    pub clumpiness_factor: i32,
}

/// `RGE_Terrain_Data_Entry`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct DatRmmTerrain {
    pub terrain_percent: i32,
    pub terrain_type: i32,
    pub clumps: i32,
    pub spacing: i32,
    pub base_terrain_type: i32,
    pub clumpiness_factor: i32,
}

/// `RGE_Object_Data_Entry` (0x2C bytes).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct DatRmmObject {
    pub obj_id: i32,
    pub terrain: i32,
    pub group_flag: u8,
    pub scale_flag: u8,
    pub object_number_per_group: i32,
    pub object_number_variance: i32,
    pub number_of_groups: i32,
    pub group_area: i32,
    pub player_id: i32,
    pub land_id: i32,
    pub land_inner_radius: i32,
    pub land_outer_radius: i32,
}

/// `RGE_Elevation_Data_Entry`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct DatRmmElevation {
    pub elevation_percent: i32,
    pub elevation: i32,
    pub clumps: i32,
    pub spacing: i32,
    pub base_terrain_type: i32,
    pub base_elevation_type: i32,
}

/// One random-map script from the DAT (`RGE_Map_Data_Entry` + its lists).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatRandomMap {
    pub map_id: i32,
    pub map_edge_buffer: [i32; 4],
    pub map_edge_fade: i32,
    pub land_placement_edge: i32,
    pub base_terrain: i32,
    pub grown_land_percent: i32,
    pub land_data_id: i32,
    pub lands: Vec<DatRmmLand>,
    pub terrains: Vec<DatRmmTerrain>,
    pub objects: Vec<DatRmmObject>,
    pub elevations: Vec<DatRmmElevation>,
}

/// `RGE_Master_Static_Object` fields not in `DatUnit`'s top level (`m_s_obj.cpp` setup).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DatStaticExt {
    pub undead_graphic: i16,
    pub undead_flag: u8,
    pub obj_max: u8,
    pub radius_z: f32,
    pub created_sound: i16,
    pub death_spawn_obj_id: i16,
    pub sort_number: u8,
    pub can_be_built_on: u8,
    pub button_pict: i16,
    pub hide_in_scenario_editor: u8,
    pub portrait_pict: i16,
    pub available: u8,
    pub tile_req: [i16; 2],
    pub center_tile_req: [i16; 2],
    pub construction_radius: (f32, f32),
    pub elevation_flag: u8,
    pub fog_flag: u8,
    /// Row of the terrain table (passability and speed multipliers).
    pub terrain: i16,
    pub movement_type: u8,
    pub area_effect_object_level: u8,
    pub combat_level: u8,
    pub select_level: u8,
    pub map_draw_level: u8,
    pub unit_level: u8,
    pub multiple_attribute_mod: f32,
    pub map_color: u8,
    pub help_string_id: i32,
    pub help_page_id: i32,
    pub hotkey_id: i32,
    pub recyclable: u8,
    pub track_as_resource: u8,
    pub create_doppleganger_on_death: u8,
    pub resource_group: u8,
    pub draw_flag: u8,
    pub draw_color: u8,
    pub outline_radius: (f32, f32, f32),
    pub attack_reaction: u8,
    pub convert_terrain_flag: u8,
    pub copy_id: i16,
}

/// `RGE_Master_Moving_Object` / `RGE_Master_Action_Object` fields (type >= 30 / >= 40).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DatMovingExt {
    pub turn_speed: f32,
    pub size_class: u8,
    pub obj_trail_id: i16,
    pub obj_trail_options: u8,
    pub obj_trail_spacing: f32,
    pub move_algorithm: u8,
    pub default_task: i16,
    pub search_radius: f32,
    pub work_rate: f32,
    pub drop_site: i16,
    pub backup_drop_site: i16,
    pub task_by_group: u8,
    pub run_pattern: u8,
}

/// `RGE_Master_Combat_Object` / `TRIBE_Master_Combat_Object` fields (type >= 50 / >= 70).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DatCombatExt {
    pub base_armor: u8,
    pub defense_terrain_bonus: i16,
    pub area_effect_range: f32,
    pub missile_id: i16,
    pub base_hit_chance: i16,
    pub break_off_combat: u8,
    pub fire_missile_at_frame: i16,
    pub weapon_offset: (f32, f32, f32),
    pub area_effect_level: u8,
    pub minimum_weapon_range: f32,
    pub orig_armor: i16,
    pub orig_weapon: i16,
    pub orig_weapon_range: f32,
    pub orig_speed_of_attack: f32,
    pub button_location: u8,
    pub orig_pierce_armor: i16,
}

/// `RGE_Master_Missile_Object` fields (type 60).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DatMissileExt {
    pub missile_type: u8,
    pub targetting_type: u8,
    pub missile_hit_info: u8,
    pub missile_die_info: u8,
    pub area_effect_specials: u8,
    pub ballistics_ratio: f32,
}

/// `TRIBE_Master_Building_Object` fields (type 80).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DatBuildingExt {
    pub connect_flag: u8,
    pub building_facet: i16,
    pub build_and_go_away: u8,
    pub on_build_make_obj: i16,
    pub on_build_make_tile: i16,
    pub on_build_make_overlay: i16,
    pub on_build_make_tech: i16,
    pub construction_sound: i16,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct DatCost {
    pub resource_type: i16,
    pub amount: i16,
    pub paid: i16,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct DatResourceStorage {
    pub resource_type: i16,
    pub amount: f32,
    pub flag: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatUnit {
    pub id: i16,
    pub unit_type: u8,
    pub name: String,
    pub class: i16,
    pub standing_graphic: i16,
    pub dying_graphic: i16,
    pub walking_graphic: i16,
    pub running_graphic: i16,
    pub attack_graphic: i16,
    pub construction_graphic: i16,
    pub hp: i16,
    pub los: f32,
    pub speed: f32,
    pub collision_size: (f32, f32),
    pub max_range: f32,
    pub reload_time: f32,
    pub attacks: Vec<(i16, i16)>,
    pub armors: Vec<(i16, i16)>,
    pub tasks: Vec<DatTask>,
    pub costs: [DatCost; 3],
    pub train_time: i16,
    pub train_location: i16,
    pub resource_capacity: i16,
    pub resource_decay: f32,
    pub resource_storages: [DatResourceStorage; 3],
    pub static_ext: DatStaticExt,
    pub moving_ext: DatMovingExt,
    pub combat_ext: DatCombatExt,
    pub missile_ext: Option<DatMissileExt>,
    pub building_ext: Option<DatBuildingExt>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatCiv {
    pub id: usize,
    pub name: String,
    pub icon_set: u8,
    pub tech_tree_id: i16,
    pub starting_resources: [f32; 4],
    /// Every player attribute (`RGE_Master_Player::attributes`), index = `PLAYER_ATTRIBUTE_*`.
    pub attributes: Vec<f32>,
    pub units: HashMap<i16, DatUnit>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatFile {
    pub version: String,
    pub graphics: HashMap<u16, DatGraphic>,
    pub terrains: Vec<DatTerrain>,
    /// All 32 `RGE_Map::terrain_types` slots, by terrain id.
    pub tile_sets: Vec<DatTileSet>,
    /// `RGE_Game_World::terrains`: per restriction id, a multiplier per terrain (> 0 = passable).
    pub terrain_restrictions: Vec<Vec<f32>>,
    /// `RGE_World::color_tables`: player color remaps (sprite base = `(id + 1) * 16`).
    #[serde(default)]
    pub player_colors: Vec<DatPlayerColor>,
    pub random_maps: Vec<DatRandomMap>,
    pub effects: Vec<DatEffect>,
    pub civs: Vec<DatCiv>,
    pub techs: Vec<DatTech>,
}

impl DatFile {
    /// Decompresses and parses an AoE1 / Rise of Rome `empires.dat` (`VER 3.7`) file.
    pub fn load_file(path: &Path) -> Result<Self, String> {
        let compressed = fs::read(path)
            .map_err(|e| format!("Failed to read DAT file {}: {e}", path.display()))?;
        Self::from_compressed_bytes(&compressed)
    }

    pub fn from_compressed_bytes(compressed: &[u8]) -> Result<Self, String> {
        let mut decoder = DeflateDecoder::new(compressed);
        let mut decompressed = Vec::with_capacity(1_500_000);
        decoder
            .read_to_end(&mut decompressed)
            .map_err(|e| format!("Failed to inflate empires.dat: {e}"))?;
        Self::from_decompressed_bytes(&decompressed)
    }

    pub fn from_decompressed_bytes(data: &[u8]) -> Result<Self, String> {
        let mut r = Reader::new(data);
        let version = r.read_cstr(8)?;
        if !version.starts_with("VER 3.7") {
            return Err(format!("Unsupported DAT version: {version:?}"));
        }

        // Terrain restriction tables (`world->terrains[i][terrain]`: passability/speed).
        let num_tr = r.read_u16()? as usize;
        let num_terrains = r.read_u16()? as usize;
        r.skip(4 * num_tr)?;
        let mut terrain_restrictions = Vec::with_capacity(num_tr);
        for _ in 0..num_tr {
            let mut row = Vec::with_capacity(num_terrains);
            for _ in 0..num_terrains {
                row.push(r.read_f32()?);
            }
            terrain_restrictions.push(row);
        }

        // Player color tables (`RGE_Color_Table`): name[30], id, resource_id, map_color, type.
        let num_pc = r.read_u16()? as usize;
        let mut player_colors = Vec::with_capacity(num_pc);
        for _ in 0..num_pc {
            let name = r.read_cstr(30)?;
            let id = r.read_i16()?;
            let resource_id = r.read_i16()?;
            let map_color = r.read_u8()?;
            let kind = r.read_u8()?;
            player_colors.push(DatPlayerColor { name, id, resource_id, map_color, kind });
        }

        let num_sounds = r.read_u16()? as usize;
        for _ in 0..num_sounds {
            r.skip(4)?; // id + delay
            let num_items = r.read_u16()? as usize;
            r.skip(4)?; // cache_time
            r.skip(num_items * 19)?;
        }

        let num_graphics = r.read_u16()? as usize;
        let mut g_ptrs = Vec::with_capacity(num_graphics);
        for _ in 0..num_graphics {
            g_ptrs.push(r.read_u32()?);
        }

        let mut graphics = HashMap::with_capacity(num_graphics);
        for ptr in g_ptrs {
            if ptr == 0 {
                continue;
            }
            let name = r.read_cstr(21)?;
            let filename = r.read_cstr(13)?;
            let slp_id = r.read_i32()?;
            let _is_loaded = r.read_u8()?;
            let _old_color = r.read_u8()?;
            let layer = r.read_u8()?;
            r.skip(3)?; // player_color, adapt_color, replay
            r.skip(8)?; // coordinates[4] i16
            let delta_count = r.read_u16()? as usize;
            let _sound_id = r.read_i16()?;
            let atk_snd_used = r.read_u8()?;
            let frame_count = r.read_u16()?;
            let angle_count = r.read_u16()?;
            let speed_mult = r.read_f32()?;
            let frame_duration = r.read_f32()?;
            let replay_delay = r.read_f32()?;
            let flags = r.read_u8()?;
            let id = r.read_u16()?;
            let mirroring_mode = r.read_i8()?;

            let mut deltas = Vec::with_capacity(delta_count);
            for _ in 0..delta_count {
                let graphic_id = r.read_i16()?;
                r.skip(6)?;
                let offset_x = r.read_i16()?;
                let offset_y = r.read_i16()?;
                let display_angle = r.read_i16()?;
                r.skip(2)?;
                deltas.push(GraphicDelta {
                    graphic_id,
                    offset_x,
                    offset_y,
                    display_angle,
                });
            }
            if atk_snd_used != 0 {
                r.skip(angle_count as usize * 12)?;
            }

            graphics.insert(
                id,
                DatGraphic {
                    id,
                    name,
                    filename,
                    slp_id,
                    layer,
                    frame_count,
                    angle_count,
                    speed_mult,
                    frame_duration,
                    replay_delay,
                    mirroring_mode,
                    flags,
                    deltas,
                },
            );
        }

        // Terrain block header (140 bytes) followed by 32 terrain slots (408 bytes each).
        let terrain_block_pos = r.pos;
        r.skip(140)?;
        let mut terrains = Vec::with_capacity(32);
        let mut tile_sets = Vec::with_capacity(32);
        for i in 0..32 {
            let slot_start = r.pos;
            {
                let b = &data[slot_start..slot_start + 408];
                let i16_at = |o: usize| i16::from_le_bytes([b[o], b[o + 1]]);
                let mut tile_counts = [0i16; 19];
                for (k, c) in tile_counts.iter_mut().enumerate() {
                    *c = i16_at(70 + k * 6);
                }
                let n = i16_at(404);
                tile_sets.push(DatTileSet {
                    loaded: b[0],
                    slp_id: i32::from_le_bytes([b[28], b[29], b[30], b[31]]),
                    passable_terrain: b[45],
                    impassable_terrain: b[46],
                    tile_counts,
                    terrain_to_draw: i16_at(184),
                    obj_types: (0..30).map(|k| i16_at(254 + k * 2)).collect(),
                    obj_density: (0..30).map(|k| i16_at(314 + k * 2)).collect(),
                    obj_placement_flag: (0..30).map(|k| b[374 + k]).collect(),
                    num_obj_type: n,
                });
            }
            let enabled = r.read_u8()? != 0;
            let _random = r.read_u8()?;
            let name = r.read_cstr(13)?;
            let filename = r.read_cstr(13)?;
            let slp_id = r.read_i32()?;
            r.skip(8)?;
            let c0 = r.read_u8()?;
            let c1 = r.read_u8()?;
            let c2 = r.read_u8()?;
            r.pos = slot_start + 70;
            let mut elevation_graphics = [ElevationGraphic::default(); 19];
            for eg in &mut elevation_graphics {
                eg.frame_count = r.read_u16()?;
                eg.anim_count = r.read_u16()?;
                eg.frame_index = r.read_u16()?;
            }
            r.pos = slot_start + 408;
            if enabled || !name.is_empty() {
                terrains.push(DatTerrain {
                    id: i as u16,
                    enabled,
                    name,
                    filename,
                    slp_id,
                    colors: [c0, c1, c2],
                    elevation_graphics,
                });
            }
        }

        // `RGE_Map::RGE_Map(int)`: the map header is read as one 36304-byte block, then
        // the random-map database (`RGE_RMM_Database_Controller(int)`), then effects
        // (`RGE_Effects(int)`), master players (civs) and techs (`TRIBE_Tech(int)`).
        r.pos = terrain_block_pos + 36304;
        let random_maps = parse_random_maps(&mut r)?;
        let effects = parse_effects(&mut r)?;
        let num_civs = r.read_u16()? as usize;

        let mut civs = Vec::with_capacity(num_civs);
        for ci in 0..num_civs {
            let _player_type = r.read_u8()?;
            let name = r.read_cstr(20)?;
            let res_count = r.read_u16()? as usize;
            let tech_tree_id = r.read_i16()?;
            let mut starting_resources = [0.0f32; 4];
            let mut attributes = Vec::with_capacity(res_count);
            for ri in 0..res_count {
                let v = r.read_f32()?;
                if ri < 4 {
                    starting_resources[ri] = v;
                }
                attributes.push(v);
            }
            let icon_set = r.read_u8()?;
            let unit_count = r.read_u16()? as usize;
            let mut ptrs = Vec::with_capacity(unit_count);
            for _ in 0..unit_count {
                ptrs.push(r.read_u32()?);
            }

            let mut units = HashMap::new();
            for ptr in ptrs {
                if ptr == 0 {
                    continue;
                }
                let unit = parse_unit(&mut r)?;
                units.insert(unit.id, unit);
            }
            civs.push(DatCiv {
                id: ci,
                name,
                icon_set,
                tech_tree_id,
                starting_resources,
                attributes,
                units,
            });
        }

        let techs = parse_techs(&mut r)?;
        if r.pos != data.len() {
            return Err(format!(
                "empires.dat: {} trailing bytes after the tech table",
                data.len() - r.pos
            ));
        }

        Ok(Self {
            version,
            graphics,
            terrains,
            tile_sets,
            terrain_restrictions,
            player_colors,
            random_maps,
            effects,
            civs,
            techs,
        })
    }
}

fn parse_random_maps(r: &mut Reader<'_>) -> Result<Vec<DatRandomMap>, String> {
    let map_num = r.read_i32()?.max(0) as usize;
    r.skip(4)?; // pointer
    // RGE_Map_Data_Entry[map_num] (0x48 each): ids and list counts; the lists follow.
    let mut headers = Vec::with_capacity(map_num);
    for _ in 0..map_num {
        let start = r.pos;
        let map_id = r.read_i32()?;
        r.pos = start + 0x48;
        headers.push(map_id);
    }
    let mut maps = Vec::with_capacity(map_num);
    for map_id in headers {
        let mut edge = [0i32; 4];
        for e in &mut edge {
            *e = r.read_i32()?;
        }
        let map_edge_fade = r.read_i32()?;
        let land_placement_edge = r.read_i32()?;
        let base_terrain = r.read_i32()?;
        let grown_land_percent = r.read_i32()?;
        let land_data_id = r.read_i32()?;
        let land_num = r.read_i32()?.max(0) as usize;
        r.skip(4)?;
        let mut lands = Vec::with_capacity(land_num);
        for _ in 0..land_num {
            let s = r.pos;
            let land_id = r.read_i32()?;
            let terrain_type = r.read_u8()?;
            r.pos = s + 8;
            let land_avoidance_tiles = r.read_i32()?;
            let base_square_radius = r.read_i32()?;
            let zone = r.read_u8()?;
            let placement_type = r.read_u8()?;
            r.pos = s + 20;
            let x = r.read_i32()?;
            let y = r.read_i32()?;
            let amount_of_land_used_percent = r.read_u8()?;
            let by_player_flag = r.read_u8()?;
            r.pos = s + 32;
            let radius = r.read_i32()?;
            let fade = r.read_i32()?;
            let clumpiness_factor = r.read_i32()?;
            lands.push(DatRmmLand {
                land_id,
                terrain_type,
                land_avoidance_tiles,
                base_square_radius,
                zone,
                placement_type,
                x,
                y,
                amount_of_land_used_percent,
                by_player_flag,
                radius,
                fade,
                clumpiness_factor,
            });
        }
        let terrain_num = r.read_i32()?.max(0) as usize;
        r.skip(4)?;
        let mut terrains = Vec::with_capacity(terrain_num);
        for _ in 0..terrain_num {
            terrains.push(DatRmmTerrain {
                terrain_percent: r.read_i32()?,
                terrain_type: r.read_i32()?,
                clumps: r.read_i32()?,
                spacing: r.read_i32()?,
                base_terrain_type: r.read_i32()?,
                clumpiness_factor: r.read_i32()?,
            });
        }
        let object_num = r.read_i32()?.max(0) as usize;
        r.skip(4)?;
        let mut objects = Vec::with_capacity(object_num);
        for _ in 0..object_num {
            let s = r.pos;
            let obj_id = r.read_i32()?;
            let terrain = r.read_i32()?;
            let group_flag = r.read_u8()?;
            let scale_flag = r.read_u8()?;
            r.pos = s + 12;
            objects.push(DatRmmObject {
                obj_id,
                terrain,
                group_flag,
                scale_flag,
                object_number_per_group: r.read_i32()?,
                object_number_variance: r.read_i32()?,
                number_of_groups: r.read_i32()?,
                group_area: r.read_i32()?,
                player_id: r.read_i32()?,
                land_id: r.read_i32()?,
                land_inner_radius: r.read_i32()?,
                land_outer_radius: r.read_i32()?,
            });
        }
        let elevation_num = r.read_i32()?.max(0) as usize;
        r.skip(4)?;
        let mut elevations = Vec::with_capacity(elevation_num);
        for _ in 0..elevation_num {
            elevations.push(DatRmmElevation {
                elevation_percent: r.read_i32()?,
                elevation: r.read_i32()?,
                clumps: r.read_i32()?,
                spacing: r.read_i32()?,
                base_terrain_type: r.read_i32()?,
                base_elevation_type: r.read_i32()?,
            });
        }
        maps.push(DatRandomMap {
            map_id,
            map_edge_buffer: edge,
            map_edge_fade,
            land_placement_edge,
            base_terrain,
            grown_land_percent,
            land_data_id,
            lands,
            terrains,
            objects,
            elevations,
        });
    }
    Ok(maps)
}

fn parse_effects(r: &mut Reader<'_>) -> Result<Vec<DatEffect>, String> {
    let n = r.read_i32()?.max(0) as usize;
    let mut effects = Vec::with_capacity(n);
    for id in 0..n {
        let name = r.read_cstr(31)?;
        let cnt = r.read_i16()?.max(0) as usize;
        let mut commands = Vec::with_capacity(cnt);
        for _ in 0..cnt {
            commands.push(DatEffectCommand {
                command: r.read_u8()?,
                a: r.read_i16()?,
                b: r.read_i16()?,
                c: r.read_i16()?,
                amount: r.read_f32()?,
            });
        }
        effects.push(DatEffect { id, name, commands });
    }
    Ok(effects)
}

fn parse_techs(r: &mut Reader<'_>) -> Result<Vec<DatTech>, String> {
    let n = r.read_i16()?.max(0) as usize;
    let mut techs = Vec::with_capacity(n);
    for id in 0..n {
        let mut required_techs = [0i16; 4];
        for t in &mut required_techs {
            *t = r.read_i16()?;
        }
        let mut costs = [(0i16, 0i16, 0u8); 3];
        for c in &mut costs {
            *c = (r.read_i16()?, r.read_i16()?, r.read_u8()?);
        }
        let required_count = r.read_i16()?;
        let location = r.read_i16()?;
        let string_id = r.read_i16()?;
        let string_id2 = r.read_i16()?;
        let research_time = r.read_i16()?;
        let effect = r.read_i16()?;
        let track = r.read_i16()?;
        let icon = r.read_i16()?;
        let button_location = r.read_u8()?;
        r.skip(12)?; // help string, help page, hotkey
        let name_len = r.read_i16()?.max(0) as usize;
        let name = r.read_cstr(name_len)?;
        techs.push(DatTech {
            id,
            name,
            required_techs,
            costs,
            required_count,
            location,
            string_id,
            string_id2,
            research_time,
            effect,
            track,
            icon,
            button_location,
        });
    }
    Ok(techs)
}

fn parse_unit(r: &mut Reader<'_>) -> Result<DatUnit, String> {
    let unit_type = r.read_u8()?;
    let name_len = r.read_u16()? as usize;
    let id = r.read_i16()?;
    r.skip(4)?; // lang_name, lang_create
    let class = r.read_i16()?;
    let standing_graphic = r.read_i16()?;
    let dying_graphic = r.read_i16()?;
    let mut sx = DatStaticExt {
        undead_graphic: r.read_i16()?,
        undead_flag: r.read_u8()?,
        ..Default::default()
    };
    let hp = r.read_i16()?;
    let los = r.read_f32()?;
    sx.obj_max = r.read_u8()?;
    let cx = r.read_f32()?;
    let cy = r.read_f32()?;
    sx.radius_z = r.read_f32()?;
    sx.created_sound = r.read_i16()?;
    sx.death_spawn_obj_id = r.read_i16()?;
    sx.sort_number = r.read_u8()?;
    sx.can_be_built_on = r.read_u8()?;
    sx.button_pict = r.read_i16()?;
    sx.hide_in_scenario_editor = r.read_u8()?;
    sx.portrait_pict = r.read_i16()?;
    sx.available = r.read_u8()?;
    sx.tile_req = [r.read_i16()?, r.read_i16()?];
    sx.center_tile_req = [r.read_i16()?, r.read_i16()?];
    sx.construction_radius = (r.read_f32()?, r.read_f32()?);
    sx.elevation_flag = r.read_u8()?;
    sx.fog_flag = r.read_u8()?;
    sx.terrain = r.read_i16()?;
    sx.movement_type = r.read_u8()?;
    let resource_capacity = r.read_i16()?;
    let resource_decay = r.read_f32()?;
    sx.area_effect_object_level = r.read_u8()?;
    sx.combat_level = r.read_u8()?;
    sx.select_level = r.read_u8()?;
    sx.map_draw_level = r.read_u8()?;
    sx.unit_level = r.read_u8()?;
    sx.multiple_attribute_mod = r.read_f32()?;
    sx.map_color = r.read_u8()?;
    sx.help_string_id = r.read_i32()?;
    sx.help_page_id = r.read_i32()?;
    sx.hotkey_id = r.read_i32()?;
    sx.recyclable = r.read_u8()?;
    sx.track_as_resource = r.read_u8()?;
    sx.create_doppleganger_on_death = r.read_u8()?;
    sx.resource_group = r.read_u8()?;
    sx.draw_flag = r.read_u8()?;
    sx.draw_color = r.read_u8()?;
    sx.outline_radius = (r.read_f32()?, r.read_f32()?, r.read_f32()?);
    let mut resource_storages = [DatResourceStorage {
        resource_type: -1,
        amount: 0.0,
        flag: 0,
    }; 3];
    for slot in &mut resource_storages {
        slot.resource_type = r.read_i16()?;
        slot.amount = r.read_f32()?;
        slot.flag = r.read_u8()?;
    }
    let dmg_cnt = r.read_u8()? as usize;
    r.skip(dmg_cnt * 5 + 4)?; // damage sprites, selected/death sounds
    sx.attack_reaction = r.read_u8()?;
    sx.convert_terrain_flag = r.read_u8()?;
    let name = r.read_cstr(name_len)?;
    sx.copy_id = r.read_i16()?;
    let mut mx = DatMovingExt::default();
    let mut cxe = DatCombatExt::default();
    let mut missile_ext = None;
    let mut building_ext = None;

    let mut speed = 0.0;
    let mut walking_graphic = -1;
    let mut running_graphic = -1;
    let mut attack_graphic = -1;
    let mut construction_graphic = -1;
    let mut attacks = Vec::new();
    let mut armors = Vec::new();
    let mut tasks = Vec::new();
    let mut max_range = 0.0;
    let mut reload_time = 0.0;
    let mut costs = [DatCost {
        resource_type: -1,
        amount: 0,
        paid: 0,
    }; 3];
    let mut train_time = 0;
    let mut train_location = -1;

    // UnitType 90 (Trees) terminates after base Unit + copy_id in VER 3.7.
    if unit_type != 90 {
        if unit_type >= 20 {
            speed = r.read_f32()?;
        }
        if unit_type >= 30 {
            walking_graphic = r.read_i16()?;
            running_graphic = r.read_i16()?;
            mx.turn_speed = r.read_f32()?;
            mx.size_class = r.read_u8()?;
            mx.obj_trail_id = r.read_i16()?;
            mx.obj_trail_options = r.read_u8()?;
            mx.obj_trail_spacing = r.read_f32()?;
            mx.move_algorithm = r.read_u8()?;
        }
        if unit_type >= 40 {
            mx.default_task = r.read_i16()?;
            mx.search_radius = r.read_f32()?;
            mx.work_rate = r.read_f32()?;
            mx.drop_site = r.read_i16()?;
            mx.backup_drop_site = r.read_i16()?;
            mx.task_by_group = r.read_u8()?;
            r.skip(4)?; // command_sound, move_sound
            mx.run_pattern = r.read_u8()?;
            let task_cnt = r.read_u16()? as usize;
            tasks.reserve(task_cnt);
            for _ in 0..task_cnt {
                let task_type = r.read_i16()?;
                let id = r.read_i16()?;
                let is_default = r.read_u8()?;
                let action_type = r.read_i16()?;
                let class_id = r.read_i16()?;
                let unit_id = r.read_i16()?;
                let terrain_id = r.read_i16()?;
                let attribute_types = [r.read_i16()?, r.read_i16()?, r.read_i16()?, r.read_i16()?];
                let work_val1 = r.read_f32()?;
                let work_val2 = r.read_f32()?;
                let work_range = r.read_f32()?;
                let search_flag = r.read_u8()?;
                let search_wait_time = r.read_f32()?;
                let combat_level = r.read_u8()?;
                let combat_level_flag = r.read_u8()?;
                let work_flag = r.read_i16()?;
                let work_flag2 = r.read_i16()?;
                let owner_type = r.read_u8()?;
                let holding_attr = r.read_u8()?;
                let state_building = r.read_u8()?;
                let moving_graphic = r.read_i16()?;
                let proceeding_graphic = r.read_i16()?;
                let working_graphic = r.read_i16()?;
                let carrying_graphic = r.read_i16()?;
                r.skip(4)?; // gather_sound, deposit_sound
                tasks.push(DatTask {
                    action_type,
                    class_id,
                    unit_id,
                    moving_graphic,
                    proceeding_graphic,
                    working_graphic,
                    carrying_graphic,
                    task_type,
                    id,
                    is_default,
                    terrain_id,
                    attribute_types,
                    work_val1,
                    work_val2,
                    work_range,
                    search_flag,
                    search_wait_time,
                    combat_level,
                    combat_level_flag,
                    work_flag,
                    work_flag2,
                    owner_type,
                    holding_attr,
                    state_building,
                });
            }
        }
        if unit_type >= 50 {
            cxe.base_armor = r.read_u8()?;
            let atk_cnt = r.read_u16()? as usize;
            attacks.reserve(atk_cnt);
            for _ in 0..atk_cnt {
                attacks.push((r.read_i16()?, r.read_i16()?));
            }
            let arm_cnt = r.read_u16()? as usize;
            armors.reserve(arm_cnt);
            for _ in 0..arm_cnt {
                armors.push((r.read_i16()?, r.read_i16()?));
            }
            cxe.defense_terrain_bonus = r.read_i16()?;
            max_range = r.read_f32()?;
            cxe.area_effect_range = r.read_f32()?;
            reload_time = r.read_f32()?;
            cxe.missile_id = r.read_i16()?;
            cxe.base_hit_chance = r.read_i16()?;
            cxe.break_off_combat = r.read_u8()?;
            cxe.fire_missile_at_frame = r.read_i16()?;
            cxe.weapon_offset = (r.read_f32()?, r.read_f32()?, r.read_f32()?);
            cxe.area_effect_level = r.read_u8()?;
            cxe.minimum_weapon_range = r.read_f32()?;
            attack_graphic = r.read_i16()?;
            cxe.orig_armor = r.read_i16()?;
            cxe.orig_weapon = r.read_i16()?;
            cxe.orig_weapon_range = r.read_f32()?;
            cxe.orig_speed_of_attack = r.read_f32()?;
        }
        if unit_type == 60 {
            missile_ext = Some(DatMissileExt {
                missile_type: r.read_u8()?,
                targetting_type: r.read_u8()?,
                missile_hit_info: r.read_u8()?,
                missile_die_info: r.read_u8()?,
                area_effect_specials: r.read_u8()?,
                ballistics_ratio: r.read_f32()?,
            });
        }
        if unit_type >= 70 {
            for cost in &mut costs {
                cost.resource_type = r.read_i16()?;
                cost.amount = r.read_i16()?;
                cost.paid = r.read_i16()?;
            }
            train_time = r.read_i16()?;
            train_location = r.read_i16()?;
            cxe.button_location = r.read_u8()?;
            cxe.orig_pierce_armor = r.read_i16()?;
        }
        if unit_type == 80 {
            construction_graphic = r.read_i16()?;
            building_ext = Some(DatBuildingExt {
                connect_flag: r.read_u8()?,
                building_facet: r.read_i16()?,
                build_and_go_away: r.read_u8()?,
                on_build_make_obj: r.read_i16()?,
                on_build_make_tile: r.read_i16()?,
                on_build_make_overlay: r.read_i16()?,
                on_build_make_tech: r.read_i16()?,
                construction_sound: r.read_i16()?,
            });
        }
    }

    Ok(DatUnit {
        id,
        unit_type,
        name,
        class,
        standing_graphic,
        dying_graphic,
        walking_graphic,
        running_graphic,
        attack_graphic,
        construction_graphic,
        hp,
        los,
        speed,
        collision_size: (cx, cy),
        max_range,
        reload_time,
        attacks,
        armors,
        tasks,
        costs,
        train_time,
        train_location,
        resource_capacity,
        resource_decay,
        resource_storages,
        static_ext: sx,
        moving_ext: mx,
        combat_ext: cxe,
        missile_ext,
        building_ext,
    })
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn skip(&mut self, n: usize) -> Result<(), String> {
        let next = self
            .pos
            .checked_add(n)
            .ok_or("DAT offset overflow")?;
        if next > self.data.len() {
            return Err(format!(
                "Unexpected EOF skipping {n} bytes at {}",
                self.pos
            ));
        }
        self.pos = next;
        Ok(())
    }

    fn read_bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or("DAT offset overflow")?;
        let slice = self
            .data
            .get(self.pos..end)
            .ok_or_else(|| format!("Unexpected EOF reading {n} bytes at {}", self.pos))?;
        self.pos = end;
        Ok(slice)
    }

    fn read_u8(&mut self) -> Result<u8, String> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_i8(&mut self) -> Result<i8, String> {
        Ok(self.read_bytes(1)?[0] as i8)
    }

    fn read_u16(&mut self) -> Result<u16, String> {
        let b: [u8; 2] = self.read_bytes(2)?.try_into().unwrap();
        Ok(u16::from_le_bytes(b))
    }

    fn read_i16(&mut self) -> Result<i16, String> {
        let b: [u8; 2] = self.read_bytes(2)?.try_into().unwrap();
        Ok(i16::from_le_bytes(b))
    }

    fn read_u32(&mut self) -> Result<u32, String> {
        let b: [u8; 4] = self.read_bytes(4)?.try_into().unwrap();
        Ok(u32::from_le_bytes(b))
    }

    fn read_i32(&mut self) -> Result<i32, String> {
        let b: [u8; 4] = self.read_bytes(4)?.try_into().unwrap();
        Ok(i32::from_le_bytes(b))
    }

    fn read_f32(&mut self) -> Result<f32, String> {
        let b: [u8; 4] = self.read_bytes(4)?.try_into().unwrap();
        Ok(f32::from_le_bytes(b))
    }

    fn read_cstr(&mut self, len: usize) -> Result<String, String> {
        let bytes = self.read_bytes(len)?;
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        Ok(bytes[..end].iter().map(|&b| b as char).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::DeflateEncoder;
    use std::io::Write;

    #[test]
    fn rejects_unsupported_dat_version() {
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(b"VER 5.7\0").unwrap();
        let compressed = enc.finish().unwrap();
        let err = DatFile::from_compressed_bytes(&compressed).unwrap_err();
        assert!(err.contains("Unsupported DAT version"));
    }

    /// Full sequential parse of the installed RoR DAT (skipped when the file is absent).
    #[test]
    fn parses_installed_dat_to_the_end() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default())
            .join("AOE1/data2/empires.dat");
        if !path.exists() {
            return;
        }
        let dat = DatFile::load_file(&path).unwrap();
        assert_eq!(dat.civs[0].name, "Gaia");
        assert!(!dat.random_maps.is_empty());
        assert!(!dat.effects.is_empty());
        assert!(!dat.techs.is_empty());
        for t in &dat.techs {
            assert!(t.effect < dat.effects.len() as i16, "{t:?}");
        }
        for c in &dat.civs {
            assert!(c.tech_tree_id < dat.effects.len() as i16);
        }
    }
}
