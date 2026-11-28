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
    pub units: HashMap<i16, DatUnit>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatFile {
    pub version: String,
    pub graphics: HashMap<u16, DatGraphic>,
    pub terrains: Vec<DatTerrain>,
    pub civs: Vec<DatCiv>,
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

        let num_tr = r.read_u16()? as usize;
        let num_terrains = r.read_u16()? as usize;
        r.skip(4 * num_tr + 4 * num_tr * num_terrains)?;

        let num_pc = r.read_u16()? as usize;
        r.skip(num_pc * 36)?;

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
            let _seq_type = r.read_u8()?;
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
                    deltas,
                },
            );
        }

        // Terrain block header (140 bytes) followed by 32 terrain slots (408 bytes each).
        let terrain_block_pos = r.pos;
        r.skip(140)?;
        let mut terrains = Vec::with_capacity(32);
        for i in 0..32 {
            let slot_start = r.pos;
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

        // Locate the Civilization table cleanly at `"Gaia\0"` (after TerrainBlock).
        let gaia_offset = find_subslice(&data[terrain_block_pos..], b"Gaia\0")
            .ok_or("Could not locate Gaia civilization table in empires.dat")?
            + terrain_block_pos;
        if gaia_offset < 3 {
            return Err("Invalid Gaia offset in empires.dat".to_string());
        }
        r.pos = gaia_offset - 3;
        let num_civs = r.read_u16()? as usize;

        let mut civs = Vec::with_capacity(num_civs);
        for ci in 0..num_civs {
            let _player_type = r.read_u8()?;
            let name = r.read_cstr(20)?;
            let res_count = r.read_u16()? as usize;
            let tech_tree_id = r.read_i16()?;
            let mut starting_resources = [0.0f32; 4];
            for ri in 0..res_count {
                let v = r.read_f32()?;
                if ri < 4 {
                    starting_resources[ri] = v;
                }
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
                units,
            });
        }

        Ok(Self {
            version,
            graphics,
            terrains,
            civs,
        })
    }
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

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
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
}
