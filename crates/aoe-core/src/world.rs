use crate::command::{Command, Observation, ObservedEntity};
use crate::config::{CivId, GameConfig, RevealMode};
use crate::fog::{FogOfWar, FogState};
use crate::map::TileMap;
use crate::pathfinding::{ObstructionMap, PathingSystem, SpatialGrid, TilePathParams, ZoneMap};
use crate::types::{
    Age, EntityId, PlayerId, ResourceType, Resources, UnitKind, UnitStatsTable, VillagerAction,
    VillagerRole,
};
use crate::sim::{AiSchedule, MsvcRand, Notify, SimClock, ai_seed};
use crate::tech::PlayerTech;
use aoe_assets::{DatEffect, DatFile, DatTech};
use std::sync::Arc;
use glam::Vec2;
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};


mod mask;
mod sight;
pub use mask::Check;
mod unit_ai;
pub use sight::Ghost;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum EntityState {
    Idle,
    Move(Vec2),
    AttackMove(Vec2),
    AttackUnit(EntityId),
    /// `RGE_Action_Attack` at a point (attack ground). `indirect` is
    /// `indirect_fire_flag`: 2 when made, one less each time the unit has to walk into
    /// range; at 0 the attack ends after the next shot.
    AttackGround { pos: Vec2, indirect: u8, fired: bool },
    Gather {
        target: EntityId,
        kind: UnitKind,
        last_pos: Vec2,
    },
    ReturnResource {
        dropoff: EntityId,
        return_to: Option<EntityId>,
        res_kind: Option<UnitKind>,
        res_pos: Vec2,
        from_hunt: bool,
    },
    Build(EntityId),
    /// `TRIBE_Action_Convert` (priest).
    Convert(EntityId),
    /// `TRIBE_Action_Heal` (priest).
    Heal(EntityId),
    Dying,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TrainJobKind {
    Unit(UnitKind),
    /// Legacy age advance (no DAT).
    AdvanceAge(Age),
    /// `TRIBE_Action_Make_Tech`: DAT tech id (age advances are techs 101 / 102 / 103).
    Research(u16),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrainJob {
    pub kind: TrainJobKind,
    pub total_sec: f32,
    pub remaining_sec: f32,
    /// A unit job only starts (its `TRIBE_Action_Make_Obj` is created) when the player has
    /// room; until then it stays at 0%. Once started it always finishes.
    #[serde(default)]
    pub started: bool,
    /// `TRIBE_Action_Make_Obj::work_done`: the building's `work_rate × dt` so far.
    #[serde(default)]
    pub work_done: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MovePhase {
    #[default]
    Inactive,
    Planning,
    Moving,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GatherPhase {
    #[default]
    MovingToTarget,
    Turning,
    Working,
    MovingToLastPos,
    Searching,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entity {
    pub id: EntityId,
    pub owner: PlayerId,
    pub kind: UnitKind,
    pub pos: Vec2,
    pub prev_pos: Vec2,
    pub vel: Vec2,
    pub home_pos: Vec2,
    pub facing_angle: f32,
    pub prev_facing: f32,
    pub hp: f32,
    pub max_hp: f32,
    pub state: EntityState,
    pub path: VecDeque<Vec2>,
    pub stuck_ticks: u16,
    #[serde(default)]
    pub move_phase: MovePhase,
    #[serde(default)]
    pub move_goal: Vec2,
    #[serde(default)]
    pub move_target_id: Option<EntityId>,
    #[serde(default)]
    pub move_target_radius: f32,
    #[serde(default)]
    pub move_action_range: f32,
    #[serde(default)]
    pub move_speed: f32,
    #[serde(default)]
    pub collision_avoidance_dist: f32,
    #[serde(default)]
    pub continue_counter: i32,
    #[serde(default)]
    pub number_wait_delays: u32,
    #[serde(default)]
    pub closest_dist_to_wp: f32,
    #[serde(default)]
    pub turn_timer: f32,
    #[serde(default)]
    pub facet: u8,
    #[serde(default)]
    pub last_facet: u8,
    #[serde(default)]
    pub last_facet2: u8,
    #[serde(default)]
    pub waiting_to_move: bool,
    #[serde(default)]
    pub pathing_group: Vec<EntityId>,
    #[serde(default)]
    pub in_obstruction_map: bool,
    #[serde(default)]
    pub ob_box: [i32; 4],
    #[serde(default)]
    pub gather_phase: GatherPhase,
    #[serde(default)]
    pub action_timer: f32,
    #[serde(default)]
    pub build_working: bool,
    #[serde(default)]
    pub attack_engaged: bool,
    pub attack_cooldown: f32,
    pub anim_time: f32,
    pub prev_anim_time: f32,
    pub hit_flash: f32,
    pub carry_type: Option<ResourceType>,
    pub carry_amount: f32,
    pub carry_from_hunt: bool,
    pub resource_left: f32,
    pub is_carcass: bool,
    pub is_skeleton_corpse: bool,
    pub is_felled: bool,
    pub build_progress: f32,
    pub building_tile: (i32, i32),
    pub train_queue: VecDeque<TrainJob>,
    pub rally_point: Vec2,
    pub variant: u8,
    pub death_timer: f32,
    pub villager_role: VillagerRole,
    pub villager_action: VillagerAction,
    pub wildlife_aggro: Option<EntityId>,
    pub aggro_timer: f32,
    pub flee_cooldown: f32,
    /// Creation order shared with projectiles; the owner's object list is updated
    /// newest-first (`RGE_Object_List::add_node` inserts at the head).
    pub seq: u64,
    /// Unit-AI notify queue, drained when the unit's AI runs.
    pub notify: Vec<Notify>,
    /// Time accumulated since this unit's AI last ran (`AiSchedule::Interval`).
    pub ai_accum_ms: u32,
    /// Timer for periodic AI scans (lion).
    pub ai_scan_ms: u32,
    /// `UnitAIModule` state (order, target, idle timer, attackers).
    #[serde(default)]
    pub ai: crate::sim::UnitAi,
    /// `RGE_Combat_Object::Unified_Map_Value` for the visible-unit lists: the players that
    /// saw this object's tile at its last update.
    #[serde(default)]
    pub vis_unified: u16,
    /// Attack-move: the enemy it last went for (a change is a new attack, with its flare).
    #[serde(default)]
    pub am_target: Option<EntityId>,
    /// The line of sight this object has added to its player's map.
    #[serde(default)]
    pub sight: crate::fog::SightArea,
    /// `TRIBE_Action_Artifact` timer: the ownership check runs when it runs out (3 s).
    #[serde(default)]
    pub artifact_timer: f32,
    /// `RGE_Combat_Object::capture_flag`: a Gaia artifact goes to the first human player
    /// who sees it (once).
    #[serde(default)]
    pub capture_flag: bool,
    /// Players that see this object's tile (`Unified_Map_Value`, bit = player id).
    #[serde(default)]
    pub seen_mask: u16,
    /// Priest faith (`attribute_amount_held`, `RGE_RESOURCE_FAITH`): 100 when made,
    /// recharged by player attribute 35, emptied by a conversion.
    #[serde(default)]
    pub faith: f32,
    /// Wall frame set by `TRIBE_Building_Object::connect` (0 east-west, 1 north-south, 2 post).
    #[serde(default)]
    pub wall_facet: u8,
    /// A building's facet (`TRIBE_Building_Object::facet`): the master's `building_facet`
    /// when placed and when finished, and set by age effects (attribute 17). It picks the
    /// age look of the standing sprite.
    #[serde(default)]
    pub bldg_facet: u8,
    /// Convert / heal action `target_x/y` (position of the target when last checked).
    #[serde(default)]
    pub action_pos: Vec2,
    /// Farm `RGE_Action_Make::timer`: food still to be produced. `resource_left` is the
    /// food left in total (timer + the produced stock waiting for a farmer).
    #[serde(default)]
    pub farm_timer: f32,
    /// `need_to_attack` of `RGE_Action_Attack` state 7: seconds until the fight sprite
    /// reaches its fire frame.
    #[serde(default)]
    pub swing: Option<f32>,
    /// Seconds since the fight sprite started (`None`: another sprite is shown).
    #[serde(default)]
    pub fight_t: Option<f32>,
}

impl Entity {
    pub fn is_completed(&self) -> bool {
        !self.kind.is_building() || self.build_progress >= 1.0
    }

    pub fn is_dying(&self) -> bool {
        matches!(self.state, EntityState::Dying)
    }

    pub fn is_alive_combat_target(&self) -> bool {
        !self.is_dying() && !self.is_carcass && self.hp > 0.0 && !self.kind.is_artifact()
    }

    pub fn is_idle(&self) -> bool {
        matches!(self.state, EntityState::Idle)
    }

    /// Gaia static resources (trees, mines, bushes) do nothing on their own until they
    /// start dying, like objects in `RGE_Player::sleeping_objects`, which are not updated.
    pub fn is_sleeping(&self) -> bool {
        self.owner.is_gaia() && !self.kind.is_mobile() && !self.is_dying()
    }
}

/// `RGE_Missile_Object` driven by `RGE_Action_Missile` (`act_misl.cpp`): the flight
/// direction is fixed at launch, the height follows the ballistic arc, and the missile
/// only does damage when its box touches a valid object (or lands, for a blast weapon).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Projectile {
    pub id: u32,
    pub seq: u64,
    pub owner: PlayerId,
    /// `target_obj2` (launcher); cleared once it is gone or dying.
    pub attacker: Option<EntityId>,
    pub start: Vec2,
    pub pos: Vec2,
    pub prev_pos: Vec2,
    /// `world_z` above the ground (the engine's ground is flat).
    #[serde(default)]
    pub z: f32,
    #[serde(default)]
    pub prev_z: f32,
    /// Aim point at launch (`intercept`).
    pub target_pos: Vec2,
    /// `target_obj`; cleared once it is gone or dying. `None` from the start for
    /// attack ground.
    pub target_entity: Option<EntityId>,
    pub damage: f32,
    /// Launcher's master id: `RGE_Action_Missile` calls the launcher's `do_attack`, so the
    /// hit uses the launcher's weapons (owner's current master).
    #[serde(default = "no_master")]
    pub src_master: i16,
    /// The missile's own master (`missile_id`); its weapons are used once the launcher
    /// is gone.
    #[serde(default = "no_master")]
    pub missile_master: i16,
    /// Missile master `speed` (tiles per second).
    pub speed: f32,
    #[serde(default)]
    pub missile_type: u8,
    #[serde(default)]
    pub hit_info: u8,
    /// Missile master `radius_x/y` and `radius_z`.
    #[serde(default)]
    pub radius: f32,
    #[serde(default)]
    pub radius_z: f32,
    /// `velocity_x/y/z`: unit direction for missile type 0, per-step for type 3.
    #[serde(default)]
    pub vel: [f32; 3],
    #[serde(default)]
    pub ballistic_velocity: f32,
    #[serde(default)]
    pub ballistic_acceleration: f32,
    /// `timer`: distance flown; the missile dies at `max_range`.
    #[serde(default)]
    pub timer: f32,
    #[serde(default)]
    pub max_range: f32,
    /// Flight direction (`new_angle(atan2(vy, vx))`), for the sprite facet.
    #[serde(default)]
    pub angle: f32,
    /// Seconds since launch (sprite animation).
    #[serde(default)]
    pub age: f32,
    /// Removed at the end of the step.
    #[serde(default)]
    pub dead: bool,
    /// Missile master `standing_graphic` (-1 without a DAT).
    #[serde(default = "no_master")]
    pub graphic: i16,
    /// Fallback SLP when there is no graphic.
    pub slp_id: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerState {
    pub id: PlayerId,
    pub is_human: bool,
    pub civ: CivId,
    pub color_idx: u8,
    pub team: u8,
    pub resources: Resources,
    pub age: Age,
    pub pop: u16,
    pub pop_cap: u16,
    pub researching_age: Option<Age>,
    /// Number of pathfinds performed by this player during the current step (`player.cpp:455`).
    #[serde(default)]
    pub pathing_attempts: u32,
    /// `TRIBE_Player::artifact_held_time` / `ruin_held_time`: -1 when not holding all,
    /// otherwise the "years" left (2000, counting down at 2 per second).
    #[serde(default = "neg_one")]
    pub artifact_held_time: f32,
    #[serde(default = "neg_one")]
    pub ruin_held_time: f32,
    /// `TRIBE_Player::update_time`: the once-a-second bookkeeping accumulator.
    #[serde(default)]
    pub update_time: f32,
    /// `game_status == 2`: the player has lost.
    #[serde(default)]
    pub defeated: bool,
    /// Bookkeeping for RL rewards and evaluation. Written only, never read by game logic.
    #[serde(default)]
    pub stats: PlayerStats,
    /// The game score (`victory_conditions` point entries), updated once a second.
    #[serde(default)]
    pub score: crate::score::Score,
}

/// Trips from a resource to its drop site shorter than this (tiles) count in
/// `PlayerStats::short_trips`.
pub const SHORT_TRIP: f32 = 10.0;

/// Per-player counters (RL rewards / evaluation). Not part of the original game; game
/// logic never reads them. "Value" is the victim's resource cost (food+wood+gold+stone).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlayerStats {
    /// HP removed from hostile, non-Gaia objects (capped at the HP they had).
    pub damage_dealt: f32,
    /// HP this player's objects lost to any attacker, Gaia included.
    pub damage_taken: f32,
    pub units_killed: u32,
    pub villagers_killed: u32,
    pub buildings_destroyed: u32,
    pub kill_value: f32,
    pub units_lost: u32,
    pub villagers_lost: u32,
    pub buildings_lost: u32,
    pub loss_value: f32,
    /// Objects this player converted / lost to enemy conversion.
    pub converted: u32,
    pub converted_lost: u32,
    pub converted_value: f32,
    /// Resources delivered to a drop site.
    pub gathered: Resources,
    /// Short trips: per delivery, the amount times how much less than `SHORT_TRIP` tiles the
    /// drop site lies from where it was gathered (0 from that far or more), per resource.
    #[serde(default)]
    pub short_trips: Resources,
    /// Tribute paid (fee included) and received.
    #[serde(default)]
    pub tribute_sent: Resources,
    #[serde(default)]
    pub tribute_received: Resources,
}

fn neg_one() -> f32 {
    -1.0
}

impl PlayerState {
    pub fn available_pathing_attempts(&self, number_wait_delays: u32) -> bool {
        self.pathing_attempts < 5 || number_wait_delays > 10
    }

    fn gaia() -> Self {
        Self {
            id: PlayerId::GAIA,
            is_human: false,
            civ: CivId::Egyptian,
            color_idx: 0,
            team: 0,
            resources: Resources::default(),
            age: Age::Stone,
            pop: 0,
            pop_cap: 0,
            researching_age: None,
            pathing_attempts: 0,
            artifact_held_time: -1.0,
            ruin_held_time: -1.0,
            update_time: 0.0,
            defeated: false,
            stats: PlayerStats::default(),
            score: crate::score::Score::default(),
        }
    }

    fn new(id: PlayerId, is_human: bool, civ: CivId, color_idx: u8, team: u8) -> Self {
        let resources = Resources::starting();
        Self {
            id,
            is_human,
            civ,
            color_idx,
            team,
            resources,
            age: Age::Stone,
            pop: 0,
            pop_cap: 4,
            researching_age: None,
            pathing_attempts: 0,
            artifact_held_time: -1.0,
            ruin_held_time: -1.0,
            update_time: 0.0,
            defeated: false,
            stats: PlayerStats::default(),
            score: crate::score::Score::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct World {
    pub tick: u64,
    pub config: GameConfig,
    pub map: TileMap,
    pub fog: FogOfWar,
    /// Base stats (DAT civ 1 / Gaia, no effects). Gameplay reads `stats_for(owner)`.
    pub stats: UnitStatsTable,
    /// Per-player master objects with effects applied (empty without a DAT).
    pub tech: Vec<PlayerTech>,
    /// Per-player stats derived from `tech` (index = player id; 0 = Gaia).
    pub pstats: Vec<UnitStatsTable>,
    /// DAT effect and tech tables (shared, read-only).
    effects: Arc<Vec<DatEffect>>,
    /// DAT techs (`TRIBE_Tech`).
    techs: Arc<Vec<DatTech>>,
    /// DAT terrain restriction tables (`world->terrains`), empty without a DAT.
    terrain_tables: Arc<Vec<Vec<f32>>>,
    /// DAT sprites: `frame_num` and seconds per frame, by graphic id.
    sprite_timing: Arc<HashMap<i16, (u16, f32)>>,
    pub players: Vec<PlayerState>, // 0 = Gaia, 1..=N = active players
    pub entities: Vec<Entity>,
    pub projectiles: Vec<Projectile>,
    pub player_spawns: Vec<Vec2>,
    pub p1_spawn: Vec2,
    pub p2_spawn: Vec2,
    pub winner: Option<PlayerId>,
    /// `TRIBE_World::artifact_count` / `ruin_count` (standard victory by holding them all).
    pub artifact_count: u32,
    pub ruin_count: u32,
    had_opposing_teams: bool,
    pub(crate) next_entity_id: u32,
    /// Sight added for good by `add_static_sight` (a drill showing its players an area).
    pub static_sights: Vec<crate::fog::SightArea>,
    next_proj_id: u32,
    id_to_index: HashMap<EntityId, usize>,
    spatial: SpatialGrid,
    static_gaia_spatial: Arc<SpatialGrid>,
    dynamic_entities: Vec<usize>,
    pub path_sys: PathingSystem,
    pub zone_map: ZoneMap,
    #[allow(dead_code)]
    rng: ChaCha8Rng,
    /// `world_time` / `world_time_delta` / `world_time_delta_seconds`.
    pub clock: SimClock,
    /// Whose turn it is to run unit AI under `AiSchedule::PlayerTurn` (index into `players`).
    pub player_turn: usize,
    /// `player_time_delta[]`: ms each player accumulated since its last AI turn.
    player_time_delta: Vec<u32>,
    /// `random_seed`: restored into `rand` at the start of every step, saved at the end.
    random_seed: u32,
    /// Game RNG (`debug_rand`), used for Genie `collisionAvoidanceDistance` waits.
    rand: MsvcRand,
    /// `VisibleUnitManager`: what each player sees, by object group.
    vis_units: unit_ai::VisUnits,
    /// Fog ghosts (`RGE_Doppleganger_Object`) of every player.
    pub ghosts: Vec<Ghost>,
    /// `RGE_Doppleganger_Creator` entries of every player.
    dop_checks: Vec<sight::DopCheck>,
    /// Population or house space changed since the last count.
    pop_dirty: bool,
    /// Flares in the game (`MASTER_OBJECT_FLARE`).
    flares: Vec<sight::Flare>,
    next_seq: u64,
}

/// Lion prey scan cadence. Engine value (was every 6 ticks); the original scans every
/// 6000 ms (`TribeLionUnitAIModule`, see docs/LOGIC_DISCREPANCIES.md 6.3).
const LION_SCAN_MS: u32 = 200;

/// Genie drop-off distance threshold (`g_gather_dropoff_distance_threshold = 1.0`, `act_gath.cpp:408`).
const GATHER_DROPOFF_DISTANCE_THRESHOLD: f32 = 1.0;

/// `RGE_Static_Object::distance_to_object`: gap between two axis-aligned boxes with
/// half-extents `ra` and `rb`.
#[inline]
fn box_gap(a: Vec2, ra: f32, b: Vec2, rb: f32) -> f32 {
    let dx = ((a.x - b.x).abs() - ra - rb).max(0.0);
    let dy = ((a.y - b.y).abs() - ra - rb).max(0.0);
    (dx * dx + dy * dy).sqrt()
}

const PRIEST_CONVERSION: usize = 27;
const BUILDING_CONVERSION: usize = 28;
const PRIEST_FAITH_RECHARGE: usize = 35;
const HEAL_RATE: usize = 56;

/// Melee hit produced by an object's update, applied right after it.
struct PendingDmg {
    target: EntityId,
    attacker: EntityId,
    amount: f32,
    /// Attacker's master id (weapons are read from the owner's master at hit time).
    src_master: i16,
}

/// Missile fired by an object's update, created right after it.
struct PendingProj {
    owner: PlayerId,
    attacker: EntityId,
    /// Attack ground (`RGE_Combat_Object::attack(x, y, z, ...)`) has no target object.
    target_id: Option<EntityId>,
    target_pos: Vec2,
    damage: f32,
    slp_id: u32,
    src_master: i16,
}

struct MissileSpec {
    master: i16,
    offset: (f32, f32, f32),
    max_range: f32,
    speed: f32,
    missile_type: u8,
    targetting_type: u8,
    hit_info: u8,
    ballistics_ratio: f32,
    radius: f32,
    radius_z: f32,
    graphic: i16,
}

fn no_master() -> i16 {
    -1
}

#[derive(Clone, Copy)]
enum ObjRef {
    Entity(usize),
    Projectile(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MoveOutcome {
    InProgress,
    Arrived,
    Failed,
}

impl World {
    pub fn new(config: GameConfig, dat: Option<&DatFile>) -> Self {
        let stats = UnitStatsTable::from_dat(dat);
        let num_players = config.players.len().clamp(1, 8);
        // `TRIBE_Game::start_game`: srand(game seed), random civs from that stream; with no
        // explicit map seed `map_generate2` takes `rand()` as the map seed.
        let mut game_rand = MsvcRand::new(crate::sim::srand_seed(config.seed));
        let civs: Vec<CivId> = config
            .players
            .iter()
            .take(num_players)
            .map(|slot| slot.civ.resolve(&mut game_rand))
            .collect();
        let map_seed = game_rand.rand() as u32;
        let placement_edge = dat
            .and_then(|d| d.random_maps.get(config.map_type.dat_index()))
            .map_or(10, |m| m.land_placement_edge);
        // With the DAT the original random map generator runs (`RGE_Map::map_generate2`);
        // without it the approximate procedural generator stands in.
        let rmm = dat.and_then(|d| {
            let players: Vec<crate::rmm::RmmPlayer> = config
                .players
                .iter()
                .take(num_players)
                .zip(&civs)
                .map(|(slot, civ)| crate::rmm::RmmPlayer { civ_index: civ.dat_civ_index(), team: slot.team })
                .collect();
            crate::rmm::generate(&crate::rmm::RmmParams {
                dat: d,
                size: config.map_size.tiles() as i32,
                map_type: config.map_type.dat_index() as u8,
                players: &players,
                seed: map_seed,
                fixed_positions: !config.randomize_positions,
                random_game: true,
            })
        });
        let (map, spawns, player_spawns) = match &rmm {
            Some(r) => TileMap::from_rmm(r, &stats, config.seed),
            None => TileMap::generate(
                &config,
                stats.tree_variant_graphics.len(),
                map_seed,
                placement_edge,
            ),
        };
        let fog = FogOfWar::new(map.width, map.height, num_players, config.reveal_mode);
        let spatial = SpatialGrid::new(map.width, map.height);
        let static_gaia_spatial = Arc::new(SpatialGrid::new(map.width, map.height));
        let path_sys = PathingSystem::new(map.width, map.height);
        let zone_map = ZoneMap::build(&map);

        let config_seed = config.seed;
        let rng = ChaCha8Rng::seed_from_u64(config.seed ^ 0xA0E1_C100_5EED);
        let mut players = Vec::with_capacity(num_players + 1);
        players.push(PlayerState::gaia());
        for (i, slot) in config.players.iter().take(num_players).enumerate() {
            let civ = civs[i];
            players.push(PlayerState::new(
                PlayerId((i + 1) as u8),
                slot.is_human,
                civ,
                slot.color_idx,
                slot.team,
            ));
        }

        // `RGE_Player::RGE_Player` copies the civ's master table; `TRIBE_World::new_game`
        // then applies the civ effect (`tribe_effect`) to every non-Gaia player
        // (`tworld.cpp:798`), or effect 210 with "full tech tree".
        let mut tech = Vec::new();
        let mut pstats = Vec::with_capacity(players.len());
        let mut effects = Vec::new();
        let mut techs = Vec::new();
        if let Some(dat) = dat {
            effects = dat.effects.clone();
            techs = dat.techs.clone();
            for p in &players {
                let civ_idx = if p.id.is_gaia() { 0 } else { p.civ.dat_civ_index() };
                let mut t = PlayerTech::new(dat, civ_idx);
                // `TRIBE_Player::TRIBE_Player` builds its `TRIBE_Player_Tech` with load = 1,
                // which runs `check_for_new_tech` (Stone Age 100, 105, 88-91, ...) before
                // `new_game` applies the civ tech-tree effect.
                t.check_for_new_tech(&dat.effects, &dat.techs);
                if !p.id.is_gaia() {
                    let eff = if config.full_tech_tree { 210 } else { dat.civs[civ_idx.min(dat.civs.len() - 1)].tech_tree_id };
                    t.do_effect(&dat.effects, eff);
                }
                pstats.push(if p.id.is_gaia() { stats.clone() } else { stats.for_player(&t) });
                tech.push(t);
            }
        } else {
            pstats = vec![stats.clone(); players.len()];
        }

        let first_team = players.get(1).map(|p| p.team).unwrap_or(1);
        let had_opposing_teams = players.iter().skip(1).any(|p| p.team != first_team);

        let p1_spawn = player_spawns.first().copied().unwrap_or(Vec2::splat(20.0));
        let p2_spawn = player_spawns.get(1).copied().unwrap_or(p1_spawn);

        let mut world = Self {
            tick: 0,
            config,
            map,
            fog,
            stats,
            tech,
            pstats,
            effects: Arc::new(effects),
            techs: Arc::new(techs),
            terrain_tables: Arc::new(dat.map_or_else(Vec::new, |d| d.terrain_restrictions.clone())),
            sprite_timing: Arc::new(dat.map_or_else(HashMap::new, |d| {
                d.graphics.iter().map(|(&id, g)| (id as i16, (g.frame_count.max(1), g.frame_duration))).collect()
            })),
            players,
            entities: Vec::with_capacity(spawns.len() + 64),
            projectiles: Vec::new(),
            player_spawns,
            p1_spawn,
            p2_spawn,
            winner: None,
            artifact_count: rmm.as_ref().map_or(0, |r| r.artifact_count),
            ruin_count: rmm.as_ref().map_or(0, |r| r.ruin_count),
            had_opposing_teams,
            next_entity_id: 1,
            static_sights: Vec::new(),
            next_proj_id: 1,
            id_to_index: HashMap::new(),
            spatial,
            static_gaia_spatial,
            dynamic_entities: Vec::with_capacity(64),
            path_sys,
            zone_map,
            rng,
            clock: SimClock::default(),
            player_turn: 0,
            player_time_delta: vec![0; num_players + 1],
            random_seed: (config_seed as u32) ^ 0x5EED,
            rand: MsvcRand::new(0),
            vis_units: Default::default(),
            ghosts: Vec::new(),
            dop_checks: Vec::new(),
            flares: Vec::new(),
            pop_dirty: true,
            next_seq: 0,
        };

        for sp in spawns {
            let building_tile = if sp.kind.is_building() {
                let fp = sp.kind.footprint();
                (
                    (sp.pos.x - fp.0 as f32 * 0.5).round() as i32,
                    (sp.pos.y - fp.1 as f32 * 0.5).round() as i32,
                )
            } else {
                (sp.pos.x.floor() as i32, sp.pos.y.floor() as i32)
            };
            world.spawn_entity(sp.owner, sp.kind, sp.pos, sp.variant, 1.0, building_tile);
        }

        for pi in 0..world.players.len() {
            world.refresh_player_masters(PlayerId(pi as u8));
        }
        if let Some(level) = world.config.resource_level {
            for p in world.players.iter_mut().skip(1) {
                p.resources = level.stock();
            }
        }
        world.recompute_pop_and_caps();
        world.update_sight();
        world.reveal_start_to_allies();
        world
    }

    pub fn new_skirmish(map_w: usize, map_h: usize, seed: u64, dat: Option<&DatFile>) -> Self {
        let mut cfg = GameConfig::default();
        cfg.seed = seed;
        cfg.map_size = if map_w <= 72 {
            crate::config::MapSize::Tiny
        } else if map_w <= 96 {
            crate::config::MapSize::Small
        } else if map_w <= 120 {
            crate::config::MapSize::Medium
        } else if map_w <= 144 {
            crate::config::MapSize::Large
        } else {
            crate::config::MapSize::Huge
        };
        let _ = map_h;
        Self::new(cfg, dat)
    }

    /// Length of one `step` in game seconds (for callers pacing steps in real time).
    pub fn step_seconds(&self) -> f32 {
        (self.config.sim.step_ms.min(crate::sim::MAX_ELAPSED_MS) as f32 * self.config.sim.game_speed)
            .max(1.0)
            * 0.001
    }

    /// Stats of `owner`'s units (civ effects and researched techs applied).
    pub fn stats_for(&self, owner: PlayerId) -> &UnitStatsTable {
        self.pstats.get(owner.0 as usize).unwrap_or(&self.stats)
    }

    /// Training/building cost for `owner`.
    pub fn unit_cost(&self, owner: PlayerId, kind: UnitKind) -> Resources {
        self.stats_for(owner).cost(kind)
    }

    /// Hunter (122) `weapon_range` and `reload_time` (DAT: 4 tiles, 1.5 s).
    fn hunter_attack(&self, owner: PlayerId) -> (f32, f32) {
        self.tech
            .get(owner.0 as usize)
            .and_then(|t| t.master(122))
            .map_or((4.0, 1.5), |m| (m.max_range, m.reload_time))
    }

    /// `TRIBE_Master_Building_Object::building_facet` of `owner`'s master of `kind`.
    pub fn master_building_facet(&self, owner: PlayerId, kind: UnitKind) -> u8 {
        self.master_of(owner, kind)
            .and_then(|m| m.building_ext.as_ref())
            .map_or(0, |b| b.building_facet.max(0) as u8)
    }

    /// Master id of an entity's current master (`RGE_Static_Object::master_obj`).
    pub fn master_id(e: &Entity) -> i16 {
        if e.kind == UnitKind::Villager {
            match e.villager_role {
                VillagerRole::Miner if e.carry_type == Some(ResourceType::Gold) => 251,
                r => r.dat_id(),
            }
        } else {
            e.kind.dat_id()
        }
    }

    /// Applies DAT effect `effect_id` to `owner` (`RGE_Effects::do_effect`): updates the
    /// player's masters and stats, then rescales live objects' HP keeping their HP ratio
    /// (`RGE_Static_Object::modify*` / `copy_obj`).
    pub fn do_effect(&mut self, owner: PlayerId, effect_id: i16) {
        let pi = owner.0 as usize;
        if pi >= self.tech.len() {
            return;
        }
        let effects = Arc::clone(&self.effects);
        self.tech[pi].do_effect(&effects, effect_id);
        self.refresh_player_masters(owner);
    }

    /// After the player's masters changed: rebuild its stats, rescale live objects' HP
    /// and read the current age (attribute 6).
    pub fn refresh_player_masters(&mut self, owner: PlayerId) {
        let pi = owner.0 as usize;
        if pi >= self.tech.len() {
            return;
        }
        let events = std::mem::take(&mut self.tech[pi].facet_events);
        for (id, group, facet) in events {
            for i in 0..self.entities.len() {
                let e = &self.entities[i];
                if e.owner != owner || !e.kind.is_building() {
                    continue;
                }
                let mid = Self::master_id(e);
                let hit = if id >= 0 { mid == id } else { group >= 0 && self.master_class(owner, mid) == group };
                if hit {
                    self.entities[i].bldg_facet = facet;
                }
            }
        }
        let new_stats = self.stats.for_player(&self.tech[pi]);
        for e in self.entities.iter_mut().filter(|e| e.owner == owner && !e.is_dying()) {
            let old_max = e.max_hp;
            let new_max = new_stats.get(e.kind).max_hp;
            if old_max > 0.0 && new_max != old_max {
                e.hp = ((e.hp * new_max / old_max) as i32 as f32).max(1.0);
                e.max_hp = new_max;
            }
        }
        self.pstats[pi] = new_stats;
        let age = Age::from_attribute(self.tech[pi].attribute(crate::tech::attr::CURRENT_AGE));
        if let Some(p) = self.players.get_mut(pi) {
            p.age = p.age.max(age);
        }
    }

    /// `owner`'s current master of `kind` (after upgrades it carries the new unit's name,
    /// stats and graphics but keeps its id).
    pub fn master_of(&self, owner: PlayerId, kind: UnitKind) -> Option<&aoe_assets::DatUnit> {
        self.tech.get(owner.0 as usize)?.master(kind.dat_id())
    }

    pub fn has_tech_tree(&self) -> bool {
        !self.techs.is_empty()
    }

    pub fn techs(&self) -> &[DatTech] {
        &self.techs
    }

    /// Makes `area` seen by its player for the rest of the game (no object sees it: a drill
    /// shows its players something), kept in `static_sights` so a replay does it again.
    pub fn add_static_sight(&mut self, area: crate::fog::SightArea) {
        self.fog.explore(area);
        self.static_sights.push(area);
    }

    /// `TRIBE_Player_Tech::get_tech_state` (-1 when there is no DAT tech tree).
    pub fn tech_state(&self, owner: PlayerId, tech: usize) -> i8 {
        self.tech.get(owner.0 as usize).map_or(-1, |t| t.state(tech))
    }

    /// Seconds researched so far.
    pub fn tech_progress(&self, owner: PlayerId, tech: usize) -> f32 {
        self.tech
            .get(owner.0 as usize)
            .and_then(|t| t.tech_done.get(tech).copied())
            .unwrap_or(0.0)
    }

    /// `TRIBE_Player_Tech::do_tech` for `owner`, then refresh its objects.
    pub fn do_tech(&mut self, owner: PlayerId, tech: usize) -> bool {
        let pi = owner.0 as usize;
        if pi >= self.tech.len() || tech >= self.techs.len() {
            return false;
        }
        let (effects, techs) = (Arc::clone(&self.effects), Arc::clone(&self.techs));
        let done = self.tech[pi].do_tech(&effects, &techs, tech);
        if done {
            self.refresh_player_masters(owner);
        }
        done
    }

    /// Paid tech cost.
    pub fn tech_cost(&self, tech: usize) -> Resources {
        if tech >= self.techs.len() {
            return Resources::default();
        }
        let [food, wood, stone, gold] = PlayerTech::tech_cost(&self.techs, tech);
        Resources { food, wood, gold, stone }
    }

    /// Techs `owner` can start at a building of `kind` now (state 1), in DAT order.
    pub fn researchable_at(&self, owner: PlayerId, kind: UnitKind) -> Vec<usize> {
        let loc = kind.dat_id();
        (0..self.techs.len())
            .filter(|&i| self.techs[i].location == loc && self.tech_state(owner, i) == crate::tech::tech_state::AVAILABLE)
            .collect()
    }

    /// Whether `owner`'s master of `kind` is enabled (`available`, set by effect command 2).
    /// Without a DAT tech tree the legacy age rules apply.
    pub fn is_unlocked(&self, owner: PlayerId, kind: UnitKind) -> bool {
        match self.tech.get(owner.0 as usize).filter(|_| self.has_tech_tree()) {
            Some(t) => t.master(kind.dat_id()).is_some_and(|m| m.static_ext.available != 0),
            None => self.player(owner).age >= kind.required_age(),
        }
    }

    /// Units `owner` can train at a building of `kind` (`train_location`, unlocked).
    pub fn trainable_at(&self, owner: PlayerId, kind: UnitKind) -> Vec<UnitKind> {
        UnitKind::trainable_at(kind)
            .iter()
            .copied()
            .chain(UnitKind::ALL.iter().copied().filter(|k| *k == UnitKind::Villager && kind == UnitKind::TownCenter))
            .filter(|&u| self.can_train_at(owner, u, kind))
            .fold(Vec::new(), |mut v, u| {
                if !v.contains(&u) {
                    v.push(u);
                }
                v
            })
    }

    fn can_train_at(&self, owner: PlayerId, unit: UnitKind, building: UnitKind) -> bool {
        if unit.is_building() {
            return false;
        }
        let location = match self.tech.get(owner.0 as usize).filter(|_| self.has_tech_tree()) {
            Some(t) => t.master(unit.dat_id()).map(|m| m.train_location),
            None => unit.train_location().map(|b| b.dat_id()),
        };
        location == Some(building.dat_id()) && self.is_unlocked(owner, unit)
    }

    /// Why `kind` cannot be built / trained yet: the unmet conditions of the tech that
    /// enables its master (effect command 2). Empty when it is unlocked.
    pub fn unlock_reasons(&self, owner: PlayerId, kind: UnitKind) -> Vec<String> {
        if self.is_unlocked(owner, kind) {
            return Vec::new();
        }
        if !self.has_tech_tree() {
            return vec![format!("reach the {}", kind.required_age().display_name())];
        }
        let id = kind.dat_id();
        let enabling: Vec<usize> = (0..self.techs.len())
            .filter(|&i| {
                let e = self.techs[i].effect;
                e >= 0
                    && self.effects.get(e as usize).is_some_and(|ef| {
                        ef.commands.iter().any(|c| c.command == 2 && c.a == id && c.b == 1)
                    })
            })
            .filter(|&i| self.tech_state(owner, i) != crate::tech::tech_state::DISABLED)
            .collect();
        let Some(&t) = enabling.first() else {
            return vec!["not available to your civilization".into()];
        };
        let missing = self.missing_reqs(owner, t, 0);
        if self.techs[t].location >= 0 {
            // Enabled by a research: name it, then what that research still needs.
            let first = self.describe_tech_req(owner, t, 0);
            return if missing.is_empty() {
                vec![first]
            } else {
                vec![format!("{first}, which needs: {}", missing.join(", "))]
            };
        }
        if missing.is_empty() {
            // A building's own tech: build it.
            return vec![self.describe_tech_req(owner, t, 0)];
        }
        missing
    }

    /// Why `player` cannot place `kind` now; empty when it can.
    pub fn build_reasons(&self, player: PlayerId, kind: UnitKind) -> Vec<String> {
        let mut out = self.unlock_reasons(player, kind);
        if !out.is_empty() {
            return out;
        }
        if let Err(e) = self.can_build(player, kind) {
            if e != "Not enough resources" && e != "Not available yet" {
                out.push(e.to_string());
            }
        }
        out.extend(self.shortfall(player, self.unit_cost(player, kind)));
        out
    }

    /// Why `player` cannot train `kind` at `building` now; empty when it can.
    pub fn train_reasons(&self, player: PlayerId, building: EntityId, kind: UnitKind) -> Vec<String> {
        let mut out = self.unlock_reasons(player, kind);
        if !out.is_empty() {
            return out;
        }
        if let Some(b) = self.entity(building) {
            if b.train_queue.iter().any(|j| !matches!(j.kind, TrainJobKind::Unit(_))) {
                out.push("the building is researching".into());
            }
        }
        out.extend(self.shortfall(player, self.unit_cost(player, kind)));
        out
    }

    /// Short form of [`Self::unlock_reasons`] (first reason, or empty).
    pub fn unlock_hint(&self, owner: PlayerId, kind: UnitKind) -> String {
        let r = self.unlock_reasons(owner, kind);
        if r.is_empty() { String::new() } else { format!("Needs: {}", r.join("; ")) }
    }

    /// Why `player` cannot research `tech` at `building` now; empty when it can.
    pub fn research_reasons(&self, player: PlayerId, building: EntityId, tech: usize) -> Vec<String> {
        use crate::tech::tech_state as ts;
        let mut out = Vec::new();
        match self.tech_state(player, tech) {
            ts::DONE => return vec!["already researched".into()],
            ts::RESEARCHING => return vec!["being researched".into()],
            ts::DISABLED => return vec!["not available to your civilization".into()],
            ts::UNAVAILABLE => out.extend(self.missing_reqs(player, tech, 0)),
            _ => {}
        }
        if let Some(b) = self.entity(building) {
            if !b.is_completed() {
                out.push("the building is not finished".into());
            } else if b.train_queue.iter().any(|j| !matches!(j.kind, TrainJobKind::Unit(_))) {
                out.push("the building is busy".into());
            }
        }
        if let Some(s) = self.shortfall(player, self.tech_cost(tech)) {
            out.push(s);
        }
        out
    }

    /// Why `player` cannot advance to the next age now; empty when it can.
    pub fn advance_age_reasons(&self, player: PlayerId) -> Vec<String> {
        let p = self.player(player);
        let Some(next) = p.age.next() else { return vec!["already at the last age".into()] };
        if p.researching_age.is_some() {
            return vec!["already advancing".into()];
        }
        match self.age_tech_id(player, next).filter(|_| self.has_tech_tree()) {
            Some(t) => {
                let tc = self
                    .entities
                    .iter()
                    .find(|e| e.owner == player && e.kind == UnitKind::TownCenter && e.is_completed())
                    .map(|e| e.id);
                match tc {
                    Some(tc) => self.research_reasons(player, tc, t),
                    None => vec!["needs a Town Center".into()],
                }
            }
            None => self.can_advance_age(player).err().map(|e| vec![e.to_string()]).unwrap_or_default(),
        }
    }

    /// "need 30 more wood, 20 more gold" when `cost` is not affordable.
    pub fn shortfall(&self, player: PlayerId, cost: Resources) -> Option<String> {
        let r = self.player(player).resources;
        let parts: Vec<String> = [
            (cost.food - r.food, "food"),
            (cost.wood - r.wood, "wood"),
            (cost.gold - r.gold, "gold"),
            (cost.stone - r.stone, "stone"),
        ]
        .into_iter()
        .filter(|(m, _)| *m > 0.0)
        .map(|(m, n)| format!("{} more {n}", m.ceil() as i32))
        .collect();
        (!parts.is_empty()).then(|| format!("need {}", parts.join(", ")))
    }

    /// Unmet prerequisites of `tech` (`check_for_new_tech`: `required_count` of the
    /// `required_techs` must be done).
    fn missing_reqs(&self, owner: PlayerId, tech: usize, depth: u8) -> Vec<String> {
        let t = &self.techs[tech];
        let reqs: Vec<usize> = t
            .required_techs
            .iter()
            .filter(|&&r| r >= 0 && (r as usize) < self.techs.len())
            .map(|&r| r as usize)
            .collect();
        let done = reqs.iter().filter(|&&r| self.tech_state(owner, r) == crate::tech::tech_state::DONE).count() as i16;
        let need = t.required_count - done;
        if need <= 0 {
            return Vec::new();
        }
        let missing: Vec<String> = reqs
            .iter()
            .filter(|&&r| self.tech_state(owner, r) != crate::tech::tech_state::DONE)
            .filter(|&&r| self.tech_state(owner, r) != crate::tech::tech_state::DISABLED)
            .map(|&r| self.describe_tech_req(owner, r, depth + 1))
            .collect();
        if missing.len() as i16 <= need {
            missing
        } else {
            vec![format!("{need} more of: {}", missing.join(" / "))]
        }
    }

    /// One prerequisite in words: build a building, reach an age, research a tech, or the
    /// conditions of a hidden (shadow) tech.
    fn describe_tech_req(&self, owner: PlayerId, tech: usize, depth: u8) -> String {
        let t = &self.techs[tech];
        if self.age_tech_ids(owner).contains(&tech) {
            return format!("reach the {}", t.name);
        }
        if t.location >= 0 {
            let at = UnitKind::ALL
                .iter()
                .find(|k| k.dat_id() == t.location)
                .map_or_else(|| "?".to_string(), |k| k.display_name().to_string());
            return format!("research {} at the {at}", t.name);
        }
        // A building's own tech (`on_build_make_tech`): no prerequisites, set when built.
        if t.required_count <= 0 {
            let building = UnitKind::ALL.iter().find(|k| {
                k.is_building()
                    && self
                        .master_of(owner, **k)
                        .and_then(|m| m.building_ext.as_ref())
                        .is_some_and(|b| b.on_build_make_tech as i32 == tech as i32)
            });
            return match building {
                Some(k) => format!("build a {}", k.display_name()),
                None => format!("build a {}", t.name),
            };
        }
        if depth > 3 {
            return t.name.clone();
        }
        self.missing_reqs(owner, tech, depth).join(" and ")
    }

    fn age_tech_ids(&self, owner: PlayerId) -> Vec<usize> {
        [Age::Tool, Age::Bronze, Age::Iron].into_iter().filter_map(|a| self.age_tech_id(owner, a)).collect()
    }

    /// `set_object_state(ACTIVE)` of a building: `do_tech(on_build_make_tech)`.
    fn on_building_completed(&mut self, idx: usize) {
        self.pop_dirty = true;
        let (owner, kind) = (self.entities[idx].owner, self.entities[idx].kind);
        if kind == UnitKind::Farm {
            // The default task's `RGE_Action_Make::first_in_stack`: timer = attribute 36.
            self.entities[idx].farm_timer = self.stats_for(owner).work.farm_food;
        }
        // `TRIBE_Building_Object::set_object_state(ACTIVE)`: facet = master's building_facet.
        self.entities[idx].bldg_facet = self.master_building_facet(owner, kind);
        if kind.is_wall() {
            self.wall_connect(idx);
        }
        let tech = self
            .tech
            .get(owner.0 as usize)
            .and_then(|t| t.master(kind.dat_id()))
            .and_then(|m| m.building_ext.as_ref())
            .map_or(-1, |b| b.on_build_make_tech);
        if tech > -1 {
            self.do_tech(owner, tech as usize);
        }
    }

    /// Age tech id for advancing `owner` to `age` (attributes 25 / 23 / 24).
    pub fn age_tech_id(&self, owner: PlayerId, age: Age) -> Option<usize> {
        let t = self.tech.get(owner.0 as usize)?;
        let slot = match age {
            Age::Tool => crate::tech::attr::TOOL_AGE_TECH,
            Age::Bronze => crate::tech::attr::BRONZE_AGE_TECH,
            Age::Iron => crate::tech::attr::IRON_AGE_TECH,
            Age::Stone => return None,
        };
        let id = t.attribute(slot) as usize;
        (id < self.techs.len()).then_some(id)
    }

    /// DAT tech that advances `owner` to `age` (player attributes 25 / 23 / 24 hold the
    /// Tool / Bronze / Iron age tech ids).
    fn age_tech(&self, owner: PlayerId, age: Age) -> Option<&DatTech> {
        let t = self.tech.get(owner.0 as usize)?;
        let slot = match age {
            Age::Tool => crate::tech::attr::TOOL_AGE_TECH,
            Age::Bronze => crate::tech::attr::BRONZE_AGE_TECH,
            Age::Iron => crate::tech::attr::IRON_AGE_TECH,
            Age::Stone => return None,
        };
        self.techs.get(t.attribute(slot) as usize)
    }

    /// Cost and research time (s) of advancing `owner` from its current age.
    pub fn age_advance_cost(&self, owner: PlayerId) -> Option<(Resources, f32)> {
        let cur = self.player(owner).age;
        let next = cur.next()?;
        if let Some(t) = self.age_tech(owner, next) {
            let mut c = Resources::default();
            for &(res, amount, used) in &t.costs {
                if used == 0 {
                    continue;
                }
                let a = amount as f32;
                match res {
                    0 => c.food += a,
                    1 => c.wood += a,
                    2 => c.stone += a,
                    3 => c.gold += a,
                    _ => {}
                }
            }
            return Some((c, t.research_time as f32));
        }
        Some((
            Resources { food: cur.advance_food_cost(), ..Default::default() },
            cur.research_ticks() as f32 / crate::types::TICK_RATE,
        ))
    }

    /// Age reached: run the age tech's effect (building upgrades, scout LOS, ...).
    fn on_age_reached(&mut self, owner: PlayerId, age: Age) {
        if let Some(effect) = self.age_tech(owner, age).map(|t| t.effect) {
            self.do_effect(owner, effect);
        }
    }

    pub fn num_players(&self) -> usize {
        self.players.len().saturating_sub(1)
    }

    pub fn player(&self, id: PlayerId) -> &PlayerState {
        let idx = (id.0 as usize).min(self.players.len().saturating_sub(1));
        &self.players[idx]
    }

    pub fn player_mut(&mut self, id: PlayerId) -> &mut PlayerState {
        let max = self.players.len().saturating_sub(1);
        let idx = (id.0 as usize).min(max);
        &mut self.players[idx]
    }

    pub fn is_hostile(&self, a: PlayerId, b: PlayerId) -> bool {
        if a.is_gaia() || b.is_gaia() {
            return false;
        }
        self.player(a).team != self.player(b).team
    }

    pub fn entity(&self, id: EntityId) -> Option<&Entity> {
        self.id_to_index.get(&id).and_then(|&i| self.entities.get(i))
    }

    pub fn entity_index(&self, id: EntityId) -> Option<usize> {
        self.id_to_index.get(&id).copied()
    }

    pub fn spawn_entity(
        &mut self,
        owner: PlayerId,
        kind: UnitKind,
        pos: Vec2,
        variant: u8,
        build_progress: f32,
        building_tile: (i32, i32),
    ) -> EntityId {
        let id = EntityId(self.next_entity_id);
        self.next_entity_id += 1;

        let max_hp = self.stats_for(owner).get(kind).max_hp;
        let initial_hp = if kind.is_building() && build_progress < 1.0 {
            // `TRIBE_Building_Object::setup`: a foundation starts at 1 HP.
            (max_hp * build_progress).max(1.0)
        } else {
            max_hp
        };
        let mut initial_res = self.stats.get(kind).initial_resource;
        if kind == UnitKind::Farm && !owner.is_gaia() {
            // Player attribute 36 (250, +civ effects), `RGE_Action_Make`.
            initial_res = self.stats_for(owner).work.farm_food;
        } else if kind == UnitKind::Tree {
            if let Some(&wood) = self.stats.tree_variant_wood.get(variant as usize) {
                initial_res = wood;
            } else if variant < 5 {
                // Forest trees hold 40 wood, open/straggler trees hold 75 wood
                initial_res = 40.0;
            }
        }

        // AoE1 has no gather point: a trained unit stays where `place_obj` put it unless
        // the player set one (`SetRally`, an engine extra).
        let rally_point = pos;
        let seq = self.alloc_seq();
        let idx = self.entities.len();
        self.entities.push(Entity {
            id,
            owner,
            kind,
            pos,
            prev_pos: pos,
            vel: Vec2::ZERO,
            home_pos: pos,
            facing_angle: 0.75,
            prev_facing: 0.75,
            hp: initial_hp,
            max_hp,
            state: EntityState::Idle,
            path: VecDeque::new(),
            stuck_ticks: 0,
            move_phase: MovePhase::Inactive,
            move_goal: Vec2::ZERO,
            move_target_id: None,
            move_target_radius: 0.0,
            move_action_range: 0.4,
            move_speed: 0.0,
            collision_avoidance_dist: 0.0,
            continue_counter: 0,
            number_wait_delays: 0,
            closest_dist_to_wp: 100_000.0,
            turn_timer: 0.0,
            facet: 0,
            last_facet: 0xFF,
            last_facet2: 0xFF,
            waiting_to_move: false,
            pathing_group: Vec::new(),
            in_obstruction_map: false,
            ob_box: [0; 4],
            gather_phase: GatherPhase::MovingToTarget,
            action_timer: 0.0,
            build_working: false,
            attack_engaged: false,
            attack_cooldown: 0.0,
            anim_time: 0.0,
            prev_anim_time: 0.0,
            hit_flash: 0.0,
            carry_type: None,
            carry_amount: 0.0,
            carry_from_hunt: false,
            resource_left: initial_res,
            is_carcass: false,
            is_skeleton_corpse: false,
            is_felled: false,
            build_progress,
            building_tile,
            train_queue: VecDeque::new(),
            rally_point,
            variant,
            death_timer: 0.0,
            villager_role: VillagerRole::Idle,
            villager_action: VillagerAction::Idle,
            wildlife_aggro: None,
            aggro_timer: 0.0,
            flee_cooldown: 0.0,
            seq,
            notify: Vec::new(),
            ai_accum_ms: 0,
            ai_scan_ms: 0,
            ai: crate::sim::UnitAi::default(),
            vis_unified: 0,
            sight: Default::default(),
            am_target: None,
            artifact_timer: 3.0,
            capture_flag: owner.is_gaia() && kind.is_artifact(),
            seen_mask: 0,
            faith: if kind == UnitKind::Priest { 100.0 } else { 0.0 },
            wall_facet: 2,
            bldg_facet: self.master_building_facet(owner, kind),
            action_pos: Vec2::ZERO,
            farm_timer: 0.0,
            swing: None,
            fight_t: None,
        });
        self.id_to_index.insert(id, idx);
        if Self::is_static_gaia(owner, kind) {
            Arc::make_mut(&mut self.static_gaia_spatial).insert(idx, pos);
        } else {
            self.dynamic_entities.push(idx);
        }
        self.add_entity_to_obstruction(idx);
        self.register_static_tiles(kind, pos, building_tile, true);
        if kind.is_building() {
            // `TRIBE_Building_Object` constructor.
            self.check_destructables(idx);
            self.add_dop_check(idx);
        }
        self.pop_dirty = true;
        // `setup` → `new_location`: the object sees from its first tile.
        self.sync_sight(idx);
        if kind.is_building() && build_progress >= 1.0 {
            self.on_building_completed(idx);
        }
        id
    }

    /// `TRIBE_World::check_destructables(player, obj_id, x, y, delete_flag 0)`, run when a
    /// building object is made (a foundation placed): every object on the tiles within 3
    /// of it whose master `can_be_built_on` (trees, stumps, corpses, rubble) and that
    /// overlaps its radius is removed (`destroy_obj`: no stump, no wood left).
    fn check_destructables(&mut self, b_idx: usize) {
        let (owner, kind, col, row) = {
            let b = &self.entities[b_idx];
            (b.owner, b.kind, b.pos.x, b.pos.y)
        };
        let me = self.stats_for(owner).placement(kind, 0);
        let (rx, ry) = me.radius;
        if !(rx > 0.0 || ry > 0.0) {
            return;
        }
        let (w, h) = (self.map.width as i32, self.map.height as i32);
        let (x_min, y_min) = (((col - 3.0) as i32).max(0), ((row - 3.0) as i32).max(0));
        let (x_max, y_max) = (((col + 3.0) as i32).min(w - 1), ((row + 3.0) as i32).min(h - 1));
        let mut hit = Vec::new();
        for (i, e) in self.entities.iter().enumerate() {
            if i == b_idx || e.kind == kind {
                continue;
            }
            let (tx, ty) = (e.pos.x as i32, e.pos.y as i32);
            if tx < x_min || tx > x_max || ty < y_min || ty > y_max {
                continue;
            }
            // A felled tree, a carcass or a corpse is the master's death object
            // (stump, `Dead_*`, rubble) in the original.
            let dead = e.is_felled || e.is_carcass || e.is_skeleton_corpse;
            let (flag, (orx, ory)) = if dead {
                let Some(m) = self
                    .tech
                    .get(e.owner.0 as usize)
                    .and_then(|t| t.master(Self::master_id(e)))
                    .and_then(|m| self.tech.get(e.owner.0 as usize)?.master(m.static_ext.death_spawn_obj_id))
                else {
                    continue;
                };
                (m.static_ext.can_be_built_on, m.collision_size)
            } else {
                let p = self.stats_for(e.owner).placement(e.kind, e.variant);
                (p.can_be_built_on, p.radius)
            };
            if flag == 0 {
                continue;
            }
            if (e.pos.x - col).abs() < orx + rx && (e.pos.y - row).abs() < ory + ry {
                hit.push(i);
            }
        }
        if hit.is_empty() {
            return;
        }
        for i in hit {
            self.mark_entity_dying(i, 99.0, self.entities[i].is_skeleton_corpse);
            self.entities[i].death_timer = 99.0;
            self.entities[i].resource_left = 0.0;
        }
        // A removed tree unblocked its tile: the new building's footprint stays.
        let (tile, fp) = (self.entities[b_idx].building_tile, kind.footprint());
        self.map.set_building_footprint(tile, fp, kind, true);
    }

    /// Why `player` cannot research `tech` at `building` now (None: it can).
    pub fn research_blocker(&self, player: PlayerId, building: EntityId, tech: usize) -> Option<&'static str> {
        let Some(b) = self.entity(building) else { return Some("No building") };
        let t = self.techs.get(tech)?;
        if b.owner != player || !b.is_completed() || b.is_dying() || t.location != b.kind.dat_id() {
            return Some("Not researched here");
        }
        if self.tech_state(player, tech) != crate::tech::tech_state::AVAILABLE {
            return Some("Not available");
        }
        if let Some(m) = self.config.max_age
            && [Age::Tool, Age::Bronze, Age::Iron].into_iter().any(|a| a > m && self.age_tech_id(player, a) == Some(tech))
        {
            return Some("Age locked");
        }
        // `do_command_research`: a building researching is busy; its unit queue is not (it is
        // cancelled when the research starts).
        if b.train_queue.iter().any(|j| !matches!(j.kind, TrainJobKind::Unit(_))) {
            return Some("Building is busy");
        }
        if !self.player(player).resources.can_afford(self.tech_cost(tech)) {
            return Some("Not enough resources");
        }
        None
    }

    /// `TRIBE_Command::do_command_research` → `TRIBE_Action_Make_Tech::first_in_stack`
    /// → `start_research(id, charge = 1)`: pay now, state 2, work at the building.
    fn start_research(&mut self, player: PlayerId, building: EntityId, tech: usize) {
        if self.research_blocker(player, building, tech).is_some() {
            return;
        }
        let cost = self.tech_cost(tech);
        if !self.player_mut(player).resources.spend(cost) {
            return;
        }
        let pi = player.0 as usize;
        self.tech[pi].tech_state[tech] = crate::tech::tech_state::RESEARCHING;
        let total = self.techs[tech].research_time as f32;
        let age = [Age::Tool, Age::Bronze, Age::Iron]
            .into_iter()
            .find(|&a| self.age_tech_id(player, a) == Some(tech));
        if age.is_some() {
            self.player_mut(player).researching_age = age;
        }
        if let Some(bi) = self.entity_index(building) {
            // `update_production_queue` with a make-tech action: the unit queue is removed,
            // refunded.
            self.cancel_unit_queue(bi);
            self.entities[bi].train_queue.push_back(TrainJob {
                kind: TrainJobKind::Research(tech as u16),
                total_sec: total,
                remaining_sec: total,
                started: true,
                work_done: 0.0,
            });
        }
    }

    /// `closestObject(group, own, UNBUILT)` within the builder's sight.
    fn next_foundation(&self, idx: usize, wall_first: bool) -> Option<EntityId> {
        let me = &self.entities[idx];
        // `UnitAIModule::search`: a builder (master 118) searches twice its LOS,
        // `GetVisibleUnits` caps the range at 15 tiles.
        let los = (self.stats_for(me.owner).get(me.kind).los.trunc() * 2.0).min(15.0);
        for walls in [wall_first, !wall_first] {
            let best = self
                .entities
                .iter()
                .filter(|b| {
                    b.owner == me.owner
                        && b.kind.is_building()
                        && b.kind.is_wall() == walls
                        && !b.is_completed()
                        && !b.is_dying()
                        && b.pos.distance(me.pos) <= los
                })
                .min_by(|a, b| a.pos.distance_squared(me.pos).total_cmp(&b.pos.distance_squared(me.pos)));
            if let Some(b) = best {
                return Some(b.id);
            }
        }
        None
    }

    /// `debug_rand() * 100 / 0x7FFF <= base_hit_chance` (every attack rolls, `com_obj.cpp:379`).
    fn hit_roll(&mut self, owner: PlayerId, master: i16) -> bool {
        // Without a DAT there is no `base_hit_chance`: every attack hits, no roll.
        let Some(hc) = self
            .tech
            .get(owner.0 as usize)
            .and_then(|t| t.master(master))
            .filter(|m| m.unit_type >= 50)
            .map(|m| m.combat_ext.base_hit_chance as i32)
        else {
            return true;
        };
        let chance = self.rand.rand() * 100 / 0x7FFF;
        chance <= hc
    }

    fn player_attribute(&self, owner: PlayerId, attr: usize) -> f32 {
        self.tech.get(owner.0 as usize).map_or(0.0, |t| t.attribute(attr))
    }

    /// Player attribute 46 (`PLAYER_ATTRIBUTE_TRIBUTE_FEE`): 0.25 in the DAT for every civ
    /// but Palmyra (0); Coinage sets it to 0. Without a DAT: 0.25.
    pub fn tribute_fee(&self, player: PlayerId) -> f32 {
        match self.tech.get(player.0 as usize) {
            Some(t) => t.attribute(crate::tech::attr::TRIBUTE_FEE).max(0.0),
            None => 0.25,
        }
    }

    /// (received by `to`, paid by `player`) for a tribute, as `do_command_give_attribute`
    /// computes them; `None` when nothing would move.
    pub fn tribute_amounts(&self, player: PlayerId, to: PlayerId, res: ResourceType, amount: f32) -> Option<(f32, f32)> {
        if player == to || player.is_gaia() || to.is_gaia() || to.0 as usize >= self.players.len() || player.0 as usize >= self.players.len() {
            return None;
        }
        if !(amount > 0.0) {
            return None;
        }
        let r = self.player(player).resources;
        let have = match res {
            ResourceType::Food => r.food,
            ResourceType::Wood => r.wood,
            ResourceType::Gold => r.gold,
            ResourceType::Stone => r.stone,
        };
        let fee = self.tribute_fee(player);
        let (give, pay) = if amount * (1.0 + fee) > have { (have - have * fee, have) } else { (amount, amount * (1.0 + fee)) };
        (give > 0.0).then_some((give, pay))
    }

    /// Same player or the same team (`isAlly`).
    pub fn is_ally(&self, a: PlayerId, b: PlayerId) -> bool {
        a == b || (!a.is_gaia() && !b.is_gaia() && !self.is_hostile(a, b))
    }

    /// `TRIBE_Action_Make_Tech::stop` (Stop on a building): `cancel_research(id, refund = 1)`
    /// gives back the paid cost and the tech returns to state 1.
    /// `TRIBE_Building_Object::stop`: the current action stops and every queued unit is
    /// refunded (`remove_from_production_queue` → `reimburse_obj_cost`).
    ///
    /// A farm's action is its `RGE_Action_Make`. Stopping it deletes the action; the
    /// next update makes a new one from the default task, and `first_in_stack` resets the
    /// timer to attribute 36. The farm gets a full load again on top of the food already
    /// made. This is the original "stop the farm" trick.
    fn refund(&mut self, player: PlayerId, c: Resources) {
        let r = &mut self.player_mut(player).resources;
        r.food += c.food;
        r.wood += c.wood;
        r.gold += c.gold;
        r.stone += c.stone;
    }

    /// `remove_from_production_queue` for every queued unit: each one refunded.
    fn cancel_unit_queue(&mut self, idx: usize) {
        let owner = self.entities[idx].owner;
        let mut refunds = Vec::new();
        self.entities[idx].train_queue.retain(|j| match j.kind {
            TrainJobKind::Unit(k) => {
                refunds.push(k);
                false
            }
            _ => true,
        });
        for k in refunds {
            self.refund(owner, self.unit_cost(owner, k));
        }
    }

    fn stop_building(&mut self, idx: usize) {
        let owner = self.entities[idx].owner;
        if self.entities[idx].kind == UnitKind::Farm && self.entities[idx].is_completed() {
            let full = self.stats_for(owner).work.farm_food;
            let e = &mut self.entities[idx];
            let stock = (e.resource_left - e.farm_timer).max(0.0);
            e.farm_timer = full;
            e.resource_left = full + stock;
            return;
        }
        if matches!(self.entities[idx].train_queue.front().map(|j| &j.kind), Some(TrainJobKind::Research(_))) {
            self.stop_research(idx);
        }
        let jobs: Vec<TrainJobKind> = self.entities[idx].train_queue.drain(..).map(|j| j.kind).collect();
        for j in jobs {
            let cost = match j {
                TrainJobKind::Unit(k) => self.unit_cost(owner, k),
                TrainJobKind::AdvanceAge(_) => {
                    self.player_mut(owner).researching_age = None;
                    self.age_advance_cost(owner).map(|(c, _)| c).unwrap_or_default()
                }
                TrainJobKind::Research(_) => continue,
            };
            let r = &mut self.player_mut(owner).resources;
            r.food += cost.food;
            r.wood += cost.wood;
            r.gold += cost.gold;
            r.stone += cost.stone;
        }
    }

    fn stop_research(&mut self, idx: usize) {
        let Some(TrainJobKind::Research(t)) = self.entities[idx].train_queue.front().map(|j| j.kind.clone()) else {
            return;
        };
        let t = t as usize;
        let owner = self.entities[idx].owner;
        let pi = owner.0 as usize;
        if self.tech.get(pi).is_some_and(|pt| pt.state(t) == crate::tech::tech_state::RESEARCHING) {
            let cost = self.tech_cost(t);
            let r = &mut self.player_mut(owner).resources;
            r.food += cost.food;
            r.wood += cost.wood;
            r.gold += cost.gold;
            r.stone += cost.stone;
            self.tech[pi].cancel_research(t);
        }
        self.entities[idx].train_queue.pop_front();
        if [Age::Tool, Age::Bronze, Age::Iron].into_iter().any(|a| self.age_tech_id(owner, a) == Some(t)) {
            self.players[pi].researching_age = None;
        }
    }

    /// `(work_val1, work_val2, work_range, work_rate)` of `owner`'s priest task `action`
    /// (104 convert, 105 heal).
    fn priest_task(&self, owner: PlayerId, action: i16) -> (f32, f32, f32, f32) {
        let m = self.master_of(owner, UnitKind::Priest);
        let rate = m.map_or(1.0, |m| m.moving_ext.work_rate);
        let task = m.and_then(|m| m.tasks.iter().find(|t| t.action_type == action));
        match task {
            Some(t) => (t.work_val1, t.work_val2, t.work_range, rate),
            None if action == 104 => (0.3, 3.0, 0.0, rate),
            None => (3.0, 0.0, 0.0, rate),
        }
    }

    /// Why a priest of `owner` with `faith` cannot convert `t_idx`
    /// (`TRIBE_Action_Convert::first_in_stack`, `TribePriestUnitAIModule::canConvert`).
    fn convert_blocker(&self, owner: PlayerId, faith: f32, t_idx: usize) -> Option<&'static str> {
        let t = &self.entities[t_idx];
        if t.kind == UnitKind::TownCenter || t.kind.is_wall() || t.kind.is_artifact() {
            return Some("Cannot convert");
        }
        if t.owner.is_gaia() || !self.is_hostile(owner, t.owner) || !t.is_alive_combat_target() {
            return Some("Not an enemy");
        }
        if faith < 100.0 {
            return Some("Not enough faith");
        }
        if t.kind == UnitKind::Priest && self.player_attribute(owner, PRIEST_CONVERSION) <= 0.0 {
            return Some("Needs Monotheism");
        }
        if t.kind.is_building() && self.player_attribute(owner, BUILDING_CONVERSION) <= 0.0 {
            return Some("Needs Monotheism");
        }
        None
    }

    fn priest_idle(&mut self, idx: usize) {
        self.stop_moving(idx);
        let e = &mut self.entities[idx];
        e.state = EntityState::Idle;
        e.attack_engaged = false;
    }

    /// `TRIBE_Action_Convert` constructor + `first_in_stack(1)`: walk into range.
    fn start_convert(&mut self, idx: usize, target: EntityId) {
        let Some(t_idx) = self.entity_index(target) else { return };
        let owner = self.entities[idx].owner;
        if self.convert_blocker(owner, self.entities[idx].faith, t_idx).is_some() {
            return;
        }
        let range = self.convert_range(owner, t_idx);
        let tpos = self.entities[t_idx].pos;
        let e = &mut self.entities[idx];
        e.state = EntityState::Convert(target);
        e.attack_engaged = false;
        e.stuck_ticks = 0;
        e.action_pos = tpos;
        self.start_move_to(idx, tpos, Some(target), range);
    }

    /// `requiredRange`: 1 for a building, else the priest's `weapon_range`.
    fn convert_range(&self, owner: PlayerId, t_idx: usize) -> f32 {
        if self.entities[t_idx].kind.is_building() {
            1.0
        } else {
            self.stats_for(owner).get(UnitKind::Priest).range.max(0.4)
        }
    }

    /// `TRIBE_Action_Convert::update`: move (4) → turn (6) → convert (7). Every `work_val2`
    /// seconds in state 7 one roll: `rand × 1/32767` (×4 for a Macedonian owner, ×2 for
    /// priests, ×8 for chariots) ≤ `work_val1 × work_rate` converts.
    fn update_convert(&mut self, idx: usize, target: EntityId, dt: f32) {
        let owner = self.entities[idx].owner;
        let Some(t_idx) = self
            .entity_index(target)
            .filter(|&t| self.entities[t].is_alive_combat_target() && self.entities[t].is_completed())
        else {
            self.priest_idle(idx);
            return;
        };
        let t_owner = self.entities[t_idx].owner;
        if self.is_ally(owner, t_owner) {
            // The target became an ally (another priest converted it): faith is lost.
            self.entities[idx].faith = 0.0;
            self.priest_idle(idx);
            return;
        }
        let tpos = self.entities[t_idx].pos;
        if !self.entities[idx].attack_engaged {
            let range = self.convert_range(owner, t_idx);
            match self.step_move_to(idx, tpos, Some(target), range) {
                MoveOutcome::InProgress => return,
                MoveOutcome::Failed => {
                    self.priest_idle(idx);
                    return;
                }
                MoveOutcome::Arrived => {
                    self.stop_moving(idx);
                    // State 7: a flare for the target's owner; `timer = work_val2`.
                    let ppos = self.entities[idx].pos;
                    self.make_flare(t_owner, ppos);
                    let (_, v2, _, _) = self.priest_task(owner, 104);
                    let e = &mut self.entities[idx];
                    e.attack_engaged = true;
                    e.action_timer = v2;
                    e.facing_angle = angle_between(e.pos, tpos);
                }
            }
        }
        let my_id = self.entities[idx].id;
        if self.has_unit_ai(t_idx) {
            self.entities[t_idx].notify.push(Notify::Attacked { attacker: my_id });
        }
        self.entities[idx].action_timer -= dt;
        if self.entities[idx].action_timer > 0.0 {
            return;
        }
        let ppos = self.entities[idx].pos;
        self.make_flare(t_owner, ppos);
        let (v1, _, _, rate) = self.priest_task(owner, 104);
        let mut chance = self.rand.rand() as f32 * 3.051851e-05;
        // Resistance by the target's group: boats and priests 2, chariots 8; the
        // Macedonian owner (4) comes first.
        let group = self.egroup(t_idx);
        if self.player(t_owner).civ == crate::config::CivId::Macedonian {
            chance *= 4.0;
        } else if matches!(group, 0x15 | 0x02 | 0x14 | 0x16 | 0x12) {
            chance += chance;
        } else if matches!(group, 0x23 | 0x17) {
            chance *= 8.0;
        }
        if chance <= v1 * rate {
            self.convert_entity(t_idx, owner);
            self.entities[idx].faith = 0.0;
            self.priest_idle(idx);
            return;
        }
        // `set_state(4)`: back into range, then another `work_val2` seconds.
        self.entities[idx].attack_engaged = false;
        let range = self.convert_range(owner, t_idx);
        self.start_move_to(idx, tpos, Some(target), range);
    }

    /// `RGE_Static_Object::change_ownership` for a converted object.
    fn convert_entity(&mut self, idx: usize, new_owner: PlayerId) {
        self.pop_dirty = true;
        let old = self.entities[idx].owner;
        {
            let c = self.unit_cost(old, self.entities[idx].kind);
            let v = c.food + c.wood + c.gold + c.stone;
            if let Some(p) = self.players.get_mut(new_owner.0 as usize) {
                p.stats.converted += 1;
                p.stats.converted_value += v;
            }
            if let Some(p) = self.players.get_mut(old.0 as usize) {
                p.stats.converted_lost += 1;
            }
        }
        let was_in = self.entities[idx].in_obstruction_map;
        if was_in {
            self.remove_entity_from_obstruction(idx);
        }
        // A building loses its queue; a research in it is cancelled without refund.
        let jobs: Vec<TrainJobKind> = self.entities[idx].train_queue.drain(..).map(|j| j.kind).collect();
        for j in jobs {
            match j {
                TrainJobKind::Research(t) => {
                    if let Some(pt) = self.tech.get_mut(old.0 as usize) {
                        pt.cancel_research(t as usize);
                    }
                    if let Some(p) = self.players.get_mut(old.0 as usize) {
                        p.researching_age = None;
                    }
                }
                TrainJobKind::AdvanceAge(_) => {
                    if let Some(p) = self.players.get_mut(old.0 as usize) {
                        p.researching_age = None;
                    }
                }
                TrainJobKind::Unit(_) => {}
            }
        }
        self.stop_moving(idx);
        let kind = self.entities[idx].kind;
        let max_hp = self.stats_for(new_owner).get(kind).max_hp;
        let e = &mut self.entities[idx];
        e.owner = new_owner;
        e.state = EntityState::Idle;
        e.attack_engaged = false;
        e.pathing_group.clear();
        e.max_hp = max_hp;
        e.hp = e.hp.min(max_hp);
        e.carry_amount = 0.0;
        e.carry_type = None;
        if kind == UnitKind::Villager {
            e.villager_role = VillagerRole::Idle;
            e.villager_action = VillagerAction::Idle;
        }
        if was_in {
            self.add_entity_to_obstruction(idx);
        }
        if kind.is_building() && self.entities[idx].is_completed() {
            self.on_building_completed(idx);
        }
        self.recompute_pop_and_caps();
    }

    /// `TRIBE_Action_Heal::first_in_stack`: move to within 0.4 of the target.
    fn start_heal(&mut self, idx: usize, target: EntityId) {
        let Some(t_idx) = self.entity_index(target) else { return };
        let tpos = self.entities[t_idx].pos;
        let e = &mut self.entities[idx];
        e.state = EntityState::Heal(target);
        e.attack_engaged = false;
        e.stuck_ticks = 0;
        e.action_pos = tpos;
        self.start_move_to(idx, tpos, Some(target), 0.4);
    }

    /// `TRIBE_Action_Heal::update`: in state 7 heal `work_val1 × work_rate × dt` (× attribute
    /// 56 above 0.1) per step; a moved target is followed (or dropped beyond 0.5 tiles).
    /// When the target is whole, `bestUnitToHeal` picks the next wounded unit within 4 tiles.
    fn update_heal(&mut self, idx: usize, target: EntityId, dt: f32) {
        let owner = self.entities[idx].owner;
        let Some(t_idx) = self.entity_index(target).filter(|&t| self.entities[t].is_alive_combat_target()) else {
            self.heal_next_or_idle(idx);
            return;
        };
        if !self.is_ally(owner, self.entities[t_idx].owner) {
            self.priest_idle(idx);
            return;
        }
        let tpos = self.entities[t_idx].pos;
        if !self.entities[idx].attack_engaged {
            match self.step_move_to(idx, tpos, Some(target), 0.4) {
                MoveOutcome::InProgress => return,
                MoveOutcome::Failed => {
                    self.priest_idle(idx);
                    return;
                }
                MoveOutcome::Arrived => {
                    self.stop_moving(idx);
                    let e = &mut self.entities[idx];
                    e.attack_engaged = true;
                    e.action_pos = tpos;
                    e.facing_angle = angle_between(e.pos, tpos);
                    return;
                }
            }
        }
        let (v1, _, work_range, rate) = self.priest_task(owner, 105);
        if tpos != self.entities[idx].action_pos {
            let st = self.stats_for(owner).get(UnitKind::Priest).radius;
            let tr = self.stats_for(self.entities[t_idx].owner).get(self.entities[t_idx].kind).radius;
            let d = box_gap(self.entities[idx].pos, st, tpos, tr);
            if work_range < d && 0.5 < d {
                self.heal_next_or_idle(idx);
            } else {
                self.entities[idx].action_pos = tpos;
            }
            return;
        }
        let mut work = v1 * rate * dt;
        let heal_rate = self.player_attribute(owner, HEAL_RATE);
        if heal_rate > 0.1 {
            work *= heal_rate;
        }
        let t = &mut self.entities[t_idx];
        t.hp += work;
        if t.hp >= t.max_hp {
            t.hp = t.max_hp;
            self.heal_next_or_idle(idx);
        }
    }

    /// Heal state 3 → `UNIT_AI_NOTIFY_REQUEST_TASK` → `bestUnitToHeal(0)`.
    fn heal_next_or_idle(&mut self, idx: usize) {
        match self.best_unit_to_heal(idx, false) {
            Some(id) => {
                self.start_heal(idx, id);
                let pos = self.entity(id).map_or(Vec2::ZERO, |e| e.pos);
                let ai = &mut self.entities[idx].ai;
                ai.action = crate::sim::AI_ACTION_HEAL;
                ai.target = Some(id);
                ai.target_pos = pos;
            }
            None => self.priest_idle(idx),
        }
    }

    /// `TRIBE_Command::do_command_build_wall` (`tcommand.cpp:239`): a straight or diagonal
    /// line, else an L (the long leg first); every tile that passes `check_placement` gets a
    /// foundation paid in full, until money runs out. The builders go to the first one.
    /// Tiles of a wall drag in placement order (`do_command_build_wall` legs walked by
    /// `place_line_of_walls`): diagonal when |dx| = |dy|, else an L whose long leg comes first.
    pub fn wall_line_tiles(from: (i32, i32), to: (i32, i32)) -> Vec<(i32, i32)> {
        let (x1, y1, x2, y2) = (from.0, from.1, to.0, to.1);
        let dy = (y2 - y1).abs();
        let dx = (x2 - x1).abs();
        let mut legs: Vec<(i32, i32, i32, i32)> = Vec::new();
        if dy == dx {
            legs.push((x1, y1, x2, y2));
        } else if dy >= dx {
            legs.push((x1, y1, x1, y2));
            if x1 != x2 {
                legs.push((x1 + (x2 - x1).signum(), y2, x2, y2));
            }
        } else {
            legs.push((x1, y1, x2, y1));
            if y1 != y2 {
                legs.push((x2, y1 + (y2 - y1).signum(), x2, y2));
            }
        }
        let mut out = Vec::new();
        for (ax, ay, bx, by) in legs {
            let (sx, sy) = ((bx - ax).signum(), (by - ay).signum());
            let (mut x, mut y) = (ax, ay);
            loop {
                out.push((x, y));
                if x == bx && y == by {
                    break;
                }
                x += sx;
                y += sy;
            }
        }
        out
    }

    /// The wall line's tiles with the facet `TRIBE_Main_View::draw_wall_outline` draws
    /// each one with while placing: a diagonal is all posts (2); a leg along y is facet 1,
    /// along x facet 0, with a post where it meets the drag's start or end column / row.
    pub fn wall_line_outline(from: (i32, i32), to: (i32, i32)) -> Vec<((i32, i32), u8)> {
        let diagonal = (to.0 - from.0).abs() == (to.1 - from.1).abs();
        let tiles = Self::wall_line_tiles(from, to);
        let y_major = (to.1 - from.1).abs() > (to.0 - from.0).abs();
        tiles
            .into_iter()
            .map(|(x, y)| {
                let f = if diagonal {
                    2
                } else {
                    // The tile is on the y leg when it shares the leg's column.
                    let on_y_leg = if y_major { x == from.0 } else { x == to.0 && y != from.1 };
                    if on_y_leg {
                        if y == from.1 || y == to.1 { 2 } else { 1 }
                    } else if x == from.0 || x == to.0 {
                        2
                    } else {
                        0
                    }
                };
                ((x, y), f)
            })
            .collect()
    }

    fn do_command_build_wall(&mut self, player: PlayerId, builders: &[EntityId], from: (i32, i32), to: (i32, i32)) {
        let kind = UnitKind::Wall;
        if self.can_build(player, kind).is_err() {
            return;
        }
        let mut first = None;
        for (x, y) in Self::wall_line_tiles(from, to) {
            if x >= 0 && y >= 0 && self.check_build_placement(player, kind, (x, y)) == 0 {
                let cost = self.unit_cost(player, kind);
                if !self.player_mut(player).resources.spend(cost) {
                    break;
                }
                self.map.set_building_footprint((x, y), (1, 1), kind, true);
                let c = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let id = self.spawn_entity(player, kind, c, 0, 0.0, (x, y));
                first.get_or_insert(id);
            }
        }
        let Some(first) = first else { return };
        self.apply_command(player, &Command::RepairOrBuild { builders: builders.to_vec(), target: first });
    }

    /// `TRIBE_Building_Object::connect` / `connect2`: neighbours are this player's objects of
    /// the same master on the four side tiles (north = y-1, west, east, south).
    fn wall_connect(&mut self, idx: usize) {
        let facet_of = |w: &World, i: usize| -> (u8, [Option<usize>; 4]) {
            let e = &w.entities[i];
            let (x, y) = (e.pos.x as i32, e.pos.y as i32);
            let find = |tx: i32, ty: i32| {
                w.entities.iter().position(|o| {
                    o.kind == e.kind && o.owner == e.owner && !o.is_dying() && o.pos.x as i32 == tx && o.pos.y as i32 == ty
                })
            };
            let c = [find(x, y - 1), find(x - 1, y), find(x + 1, y), find(x, y + 1)];
            let f = if c[0].is_some() && c[3].is_some() && c[1].is_none() && c[2].is_none() {
                1
            } else if c[1].is_some() && c[2].is_some() && c[0].is_none() && c[3].is_none() {
                0
            } else {
                2
            };
            (f, c)
        };
        let (f, n) = facet_of(self, idx);
        self.entities[idx].wall_facet = f;
        for j in n.into_iter().flatten() {
            let (fj, _) = facet_of(self, j);
            self.entities[j].wall_facet = fj;
        }
    }

    pub fn can_build(&self, player: PlayerId, kind: UnitKind) -> Result<(), &'static str> {
        if !kind.is_building() {
            return Err("Not a building");
        }
        if self.config.no_walls_or_towers && (kind == UnitKind::WatchTower || kind.is_wall()) {
            return Err("Towers disabled by match rules");
        }
        let p = self.player(player);
        if !self.is_unlocked(player, kind) {
            return Err("Not available yet");
        }
        if !self.has_tech_tree() && kind == UnitKind::Farm {
            let has_market = self.entities.iter().any(|e| {
                e.owner == player
                    && e.kind == UnitKind::Market
                    && e.is_completed()
                    && !e.is_dying()
            });
            if !has_market {
                return Err("Requires Market");
            }
        }
        let cost = self.unit_cost(p.id, kind);
        if !p.resources.can_afford(cost) {
            return Err("Not enough resources");
        }
        Ok(())
    }

    pub fn can_advance_age(&self, player: PlayerId) -> Result<Age, &'static str> {
        let p = self.player(player);
        let Some(next_age) = p.age.next() else {
            return Err("Already at maximum age");
        };
        if self.config.max_age.is_some_and(|m| next_age > m) {
            return Err("Age locked");
        }
        if p.researching_age.is_some() {
            return Err("Age advance already in progress");
        }
        if let Some(t) = self.age_tech_id(player, next_age).filter(|_| self.has_tech_tree()) {
            return match self.tech_state(player, t) {
                crate::tech::tech_state::AVAILABLE => {
                    if p.resources.can_afford(self.tech_cost(t)) {
                        Ok(next_age)
                    } else {
                        Err("Not enough resources")
                    }
                }
                crate::tech::tech_state::RESEARCHING => Err("Age advance already in progress"),
                _ => Err("Requires 2 buildings of the current age"),
            };
        }
        let (cost, _) = self.age_advance_cost(player).unwrap_or_default();
        if !p.resources.can_afford(cost) {
            return Err("Need more Food to advance age");
        }
        let qual_count = self
            .entities
            .iter()
            .filter(|e| e.owner == player && e.is_completed() && !e.is_dying())
            .filter(|e| match p.age {
                Age::Stone => matches!(
                    e.kind,
                    UnitKind::Barracks | UnitKind::Granary | UnitKind::StoragePit
                ),
                Age::Tool => matches!(
                    e.kind,
                    UnitKind::ArcheryRange
                        | UnitKind::Stable
                        | UnitKind::Market
                        | UnitKind::WatchTower
                ),
                Age::Bronze | Age::Iron => false,
            })
            .count();
        if qual_count < 2 {
            return match p.age {
                Age::Stone => Err("Requires 2 Stone Age buildings (Barracks/Granary/Storage Pit)"),
                Age::Tool => Err("Requires 2 Tool Age buildings (Range/Stable/Market/Tower)"),
                Age::Bronze | Age::Iron => Err("Max age reached"),
            };
        }
        Ok(next_age)
    }

    /// One simulation step, ordered like `RGE_Game_World::update()` (`world.cpp:1206`):
    /// clock → commands → each player's objects in turn (Gaia first, newest object first)
    /// → unit AI → cleanup → game-state check.
    pub fn step(&mut self, commands: &[(PlayerId, Command)]) {
        if self.winner.is_some() {
            return;
        }
        self.clock.advance(self.config.sim.step_ms, self.config.sim.game_speed);
        if self.clock.delta_ms == 0 {
            return;
        }
        self.tick += 1;
        self.rand.srand(self.random_seed);
        for p in &mut self.players {
            p.pathing_attempts = 0;
        }

        for e in &mut self.entities {
            e.prev_pos = e.pos;
            e.prev_facing = e.facing_angle;
            e.prev_anim_time = e.anim_time;
        }
        for pr in &mut self.projectiles {
            pr.prev_pos = pr.pos;
        }

        for (player, cmd) in commands {
            self.apply_command(*player, cmd);
            self.ai_tasked_by_player(*player, cmd);
        }

        self.rebuild_spatial();
        let schedule = self.config.sim.ai_schedule;
        let delta = self.clock.delta_ms;
        let mut nearby_buf = Vec::with_capacity(32);
        // Snapshot: objects created during the passes are not updated until next step.
        // (Ownership changes mid-step are not possible yet, so one snapshot serves all
        // players.)
        let (orders, ai_units) = self.update_orders();
        for (p, order) in orders.into_iter().enumerate() {
            self.player_time_delta[p] = self.player_time_delta[p].saturating_add(delta);
            let inline_ai = schedule == AiSchedule::PlayerTurn && p == self.player_turn;
            let ai_time = self.player_time_delta[p];
            for obj in order {
                match obj {
                    ObjRef::Entity(idx) => {
                        self.update_entity(idx, &mut nearby_buf);
                        self.sync_sight(idx);
                        self.update_vis_record(idx);
                        if inline_ai {
                            self.run_unit_ai(idx, ai_time, &mut nearby_buf);
                        }
                    }
                    ObjRef::Projectile(i) => self.update_projectile(i),
                }
            }
        }
        match schedule {
            AiSchedule::PlayerTurn => {
                self.player_time_delta[self.player_turn] = 0;
                self.player_turn = (self.player_turn + 1) % self.players.len();
            }
            AiSchedule::Interval { period_ms } => {
                self.unit_ai_phase(period_ms, &ai_units, &mut nearby_buf)
            }
        }

        self.projectiles.retain(|pr| !pr.dead);
        self.prune_dead_and_rebuild_index();
        self.recompute_pop_and_caps();

        self.update_sight();
        self.update_artifacts();
        self.check_winner();
        self.check_artifact_victory();
        self.random_seed = self.rand.rand() as u32;
    }

    fn alloc_seq(&mut self) -> u64 {
        self.next_seq += 1;
        self.next_seq
    }

    /// Every player's objects (units, buildings, resources, missiles), newest-first, as of
    /// now. `entities` and `projectiles` are only appended to and `retain`ed, so both stay
    /// sorted by ascending `seq`; walking them backwards and merging gives creation order
    /// without sorting.
    ///
    /// Also returns the units with unit AI, grouped by player, newest-first.
    fn update_orders(&self) -> (Vec<Vec<ObjRef>>, Vec<usize>) {
        let n = self.players.len();
        let mut ents: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (i, e) in self.entities.iter().enumerate().rev() {
            if !e.is_sleeping() {
                ents[(e.owner.0 as usize).min(n - 1)].push(i);
            }
        }
        let ai: Vec<usize> =
            ents.iter().flatten().copied().filter(|&i| self.has_unit_ai(i)).collect();
        let mut projs: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (i, pr) in self.projectiles.iter().enumerate().rev() {
            if !pr.dead {
                projs[(pr.owner.0 as usize).min(n - 1)].push(i);
            }
        }
        let mut out = Vec::with_capacity(n);
        for p in 0..n {
            let (es, ps) = (&ents[p], &projs[p]);
            if ps.is_empty() {
                out.push(es.iter().map(|&i| ObjRef::Entity(i)).collect());
                continue;
            }
            let mut order = Vec::with_capacity(es.len() + ps.len());
            let (mut i, mut j) = (0, 0);
            while i < es.len() || j < ps.len() {
                let take_entity = j >= ps.len()
                    || (i < es.len() && self.entities[es[i]].seq > self.projectiles[ps[j]].seq);
                if take_entity {
                    order.push(ObjRef::Entity(es[i]));
                    i += 1;
                } else {
                    order.push(ObjRef::Projectile(ps[j]));
                    j += 1;
                }
            }
            out.push(order);
        }
        (out, ai)
    }

    /// AI period in ms for `AiSchedule::Interval`; 0 means the original average latency
    /// (one turn per player incl. Gaia).
    fn ai_period_ms(&self, period_ms: u32) -> u32 {
        if period_ms == 0 {
            self.players.len() as u32 * self.config.sim.step_ms
        } else {
            period_ms
        }
        .max(1)
    }

    /// Separate unit-AI phase: all objects have updated, so every unit decides on the same
    /// world state. Each unit runs once per period, phase-shifted by its spawn sequence.
    /// `units`: snapshot from the start of the step, so units created during it start
    /// next step.
    fn unit_ai_phase(&mut self, period_ms: u32, units: &[usize], nearby_buf: &mut Vec<usize>) {
        let period = self.ai_period_ms(period_ms);
        let (now, delta) = (self.clock.world_time_ms, self.clock.delta_ms);
        for &idx in units {
            if !self.has_unit_ai(idx) {
                continue;
            }
            let e = &mut self.entities[idx];
            e.ai_accum_ms = e.ai_accum_ms.saturating_add(delta);
            let phase = (e.seq.wrapping_mul(2_654_435_761) % period as u64) as u32;
            let due = period <= delta || now.wrapping_add(phase) % period < delta;
            if due {
                let ut = std::mem::take(&mut e.ai_accum_ms);
                self.run_unit_ai(idx, ut, nearby_buf);
            }
        }
    }

    fn has_unit_ai(&self, idx: usize) -> bool {
        let e = &self.entities[idx];
        if e.kind.is_building() {
            // `UnitAIModule::notify` takes notifies only while the object is ACTIVE.
            return e.is_completed() && !e.is_dying();
        }
        e.kind.is_mobile() && !e.is_dying() && !e.is_carcass && !e.kind.is_artifact()
    }

    /// `UnitAIModule::update(uTime)` (`world/unit_ai.rs`).
    fn run_unit_ai(&mut self, idx: usize, ut_ms: u32, nearby_buf: &mut Vec<usize>) {
        if !self.has_unit_ai(idx) {
            self.entities[idx].notify.clear();
            return;
        }
        self.unit_ai_update(idx, ut_ms, nearby_buf);
    }

    /// Per-unit AI random seed, independent of the order units run AI in.
    fn ai_seed_for(&self, idx: usize) -> u32 {
        ai_seed(self.config.seed, self.clock.world_time_ms, self.entities[idx].seq)
    }

    fn assign_pathing_group(&mut self, valid: &[usize]) {
        if valid.len() <= 1 {
            for &idx in valid {
                self.entities[idx].waiting_to_move = false;
                self.entities[idx].pathing_group.clear();
            }
            return;
        }
        let ids: Vec<EntityId> = valid.iter().map(|&idx| self.entities[idx].id).collect();
        for (i, &idx) in valid.iter().enumerate() {
            self.entities[idx].waiting_to_move = true;
            let pg = &mut self.entities[idx].pathing_group;
            pg.clear();
            pg.reserve(ids.len() - 1);
            for (j, &oid) in ids.iter().enumerate() {
                if i != j {
                    pg.push(oid);
                }
            }
        }
    }

    /// Exact port of `RGE_Command::do_command_move` / `do_command_order` (`Command.cpp:136-461`):
    /// if the group's bounding box is `<= 8.0` tiles on both axes, preserve offsets from the
    /// centroid; otherwise converge on `target`. All members share `pathing_group`.
    fn issue_group_move(
        &mut self,
        player: PlayerId,
        units: &[EntityId],
        target: Vec2,
        attack_move: bool,
    ) {
        let tgt = self.clamp_world(target);
        let mut valid = Vec::with_capacity(units.len());
        for &uid in units {
            if let Some(idx) = self.entity_index(uid)
                && self.entities[idx].owner == player
                && self.entities[idx].kind.is_mobile()
                && !self.entities[idx].is_dying()
            {
                valid.push(idx);
            }
        }
        if valid.is_empty() {
            return;
        }

        let mut goals = vec![tgt; valid.len()];
        if valid.len() > 1 {
            // Bounds as compiled: `if (x < minX) minX = x; else if (x > maxX) maxX = x;` with
            // maxX starting at 0, so the first unit never sets the maximum and the order of
            // the selection matters (a spread group can count as compact).
            let (mut min_x, mut max_x, mut min_y, mut max_y) = (10_000.0f32, 0.0f32, 10_000.0f32, 0.0f32);
            let mut sum = Vec2::ZERO;
            for &idx in &valid {
                let p = self.entities[idx].pos;
                if p.x < min_x {
                    min_x = p.x;
                } else if p.x > max_x {
                    max_x = p.x;
                }
                if p.y < min_y {
                    min_y = p.y;
                } else if p.y > max_y {
                    max_y = p.y;
                }
                sum += p;
            }
            if max_x - min_x <= 8.0 && max_y - min_y <= 8.0 {
                // Keep each unit's offset from the centroid; clicking the centroid itself
                // sends every unit to where it stands.
                let centroid = sum / valid.len() as f32;
                let w = self.map.width as f32;
                let h = self.map.height as f32;
                let fix = |v: f32, size: f32| {
                    if v < 0.0 {
                        1.0
                    } else if v >= size {
                        size - 1.0
                    } else {
                        v
                    }
                };
                for (i, &idx) in valid.iter().enumerate() {
                    let rel = self.entities[idx].pos - centroid + tgt;
                    goals[i] = Vec2::new(fix(rel.x, w), fix(rel.y, h));
                }
            }
        }

        self.assign_pathing_group(&valid);
        for (&idx, goal) in valid.iter().zip(goals.into_iter()) {
            let e = &mut self.entities[idx];
            e.state = if attack_move {
                EntityState::AttackMove(goal)
            } else {
                EntityState::Move(goal)
            };
            e.stuck_ticks = 0;
            e.attack_engaged = false;
            if !attack_move && e.kind == UnitKind::Villager {
                e.villager_role = VillagerRole::Idle;
                e.villager_action = VillagerAction::Walking;
            }
            self.start_move_to(idx, goal, None, 0.4);
        }
    }

    fn apply_command(&mut self, player: PlayerId, cmd: &Command) {
        match cmd {
            Command::Move { units, target } => {
                self.issue_group_move(player, units, *target, false);
            }
            Command::AttackMove { units, target } => {
                self.issue_group_move(player, units, *target, true);
            }
            Command::AttackGround { units, target } => {
                let (w, h) = (self.map.width as f32, self.map.height as f32);
                let pos = Vec2::new(target.x.clamp(0.0, w - 0.001), target.y.clamp(0.0, h - 0.001));
                let mut valid = Vec::with_capacity(units.len());
                for &uid in units {
                    if let Some(idx) = self.entity_index(uid)
                        && self.entities[idx].owner == player
                        && self.entities[idx].kind.is_mobile()
                        && self.entities[idx].kind != UnitKind::Villager
                        && self.entities[idx].kind != UnitKind::Priest
                        && !self.entities[idx].is_dying()
                    {
                        valid.push(idx);
                    }
                }
                self.assign_pathing_group(&valid);
                for idx in valid {
                    let range = self.stats_for(player).get(self.entities[idx].kind).range.max(0.4);
                    let e = &mut self.entities[idx];
                    // `first_in_stack`: a unit that can move starts with a move into range
                    // (state 4), which takes the flag from 2 to 1.
                    e.state = EntityState::AttackGround { pos, indirect: 1, fired: false };
                    e.stuck_ticks = 0;
                    e.attack_engaged = false;
                    self.start_move_to(idx, pos, None, range);
                }
            }
            Command::AttackUnit { units, target } => {
                let Some(t_idx) = self.entity_index(*target) else {
                    return;
                };
                if !self.entities[t_idx].is_alive_combat_target()
                    || self.entities[t_idx].owner == player
                {
                    return;
                }
                let t_owner = self.entities[t_idx].owner;
                if t_owner.is_gaia() && !self.entities[t_idx].kind.is_wildlife() {
                    return;
                }
                if !t_owner.is_gaia() && !self.is_hostile(player, t_owner) {
                    return;
                }
                if self.config.bronze_age_combat_only
                    && !t_owner.is_gaia()
                    && self.player(player).age < Age::Bronze
                {
                    return;
                }
                let t_pos = self.entities[t_idx].pos;
                let mut valid = Vec::with_capacity(units.len());
                for &uid in units {
                    if let Some(idx) = self.entity_index(uid)
                        && self.entities[idx].owner == player
                        && self.entities[idx].kind.is_mobile()
                        && !self.entities[idx].is_dying()
                    {
                        valid.push(idx);
                    }
                }
                self.assign_pathing_group(&valid);
                for idx in valid {
                    let kind = self.entities[idx].kind;
                    // A priest's task for an enemy is convert (`get_target_task`).
                    if kind == UnitKind::Priest {
                        self.start_convert(idx, *target);
                        continue;
                    }
                    let eff_range = self.stats_for(player).get(kind).range.max(0.4);
                    self.attack_flare(idx, *target);
                    let e = &mut self.entities[idx];
                    e.state = EntityState::AttackUnit(*target);
                    e.stuck_ticks = 0;
                    e.attack_engaged = false;
                    self.start_move_to(idx, t_pos, Some(*target), eff_range);
                }
            }
            Command::Gather { units, target } => {
                let Some(t_idx) = self.entity_index(*target) else {
                    return;
                };
                let target_ent = &self.entities[t_idx];
                if target_ent.is_dying() {
                    return;
                }
                let is_harvestable = target_ent.kind.resource_yield().is_some()
                    && (target_ent.resource_left > 0.0 || target_ent.kind.is_wildlife())
                    && (!target_ent.kind.is_building()
                        || (target_ent.kind == UnitKind::Farm
                            && target_ent.owner == player
                            && target_ent.is_completed()));
                if !is_harvestable {
                    return;
                }
                let t_kind = target_ent.kind;
                let t_pos = target_ent.pos;
                let move_range = if t_kind.is_wildlife() && !target_ent.is_carcass {
                    self.hunter_attack(player).0
                } else {
                    0.4
                };
                let mut valid = Vec::with_capacity(units.len());
                for &uid in units {
                    if let Some(idx) = self.entity_index(uid)
                        && self.entities[idx].owner == player
                        && self.entities[idx].kind == UnitKind::Villager
                        && !self.entities[idx].is_dying()
                    {
                        valid.push(idx);
                    }
                }
                self.assign_pathing_group(&valid);
                for idx in valid {
                    let e = &mut self.entities[idx];
                    e.state = EntityState::Gather {
                        target: *target,
                        kind: t_kind,
                        last_pos: t_pos,
                    };
                    e.gather_phase = GatherPhase::MovingToTarget;
                    e.action_timer = 0.0;
                    e.stuck_ticks = 0;
                    e.villager_role = role_for_target(t_kind);
                    e.villager_action = VillagerAction::Walking;
                    self.start_move_to(idx, t_pos, Some(*target), move_range);
                }
            }
            Command::DropOff { units, dropoff } => {
                let Some(b_idx) = self.entity_index(*dropoff) else {
                    return;
                };
                let b = &self.entities[b_idx];
                if b.owner != player || !b.kind.is_building() || !b.is_completed() || b.is_dying() {
                    return;
                }
                let drop_pos = b.pos;
                let drop_kind = b.kind;
                let mut valid = Vec::new();
                for &uid in units {
                    let Some(idx) = self.entity_index(uid) else {
                        continue;
                    };
                    let e = &self.entities[idx];
                    if e.owner != player || e.kind != UnitKind::Villager || e.is_dying() {
                        continue;
                    }
                    let Some(rt) = e.carry_type else {
                        continue;
                    };
                    if e.carry_amount <= 0.0 || !drop_kind.accepts_dropoff(rt, e.carry_from_hunt) {
                        continue;
                    }
                    valid.push(idx);
                }
                self.assign_pathing_group(&valid);
                for idx in valid {
                    let e = &self.entities[idx];
                    let (return_to, res_kind, res_pos) = match e.state {
                        EntityState::Gather {
                            target,
                            kind,
                            last_pos,
                        } => (Some(target), Some(kind), last_pos),
                        EntityState::ReturnResource {
                            return_to,
                            res_kind,
                            res_pos,
                            ..
                        } => (return_to, res_kind, res_pos),
                        _ => (None, None, e.pos),
                    };
                    let from_hunt = e.carry_from_hunt;
                    let e_mut = &mut self.entities[idx];
                    e_mut.state = EntityState::ReturnResource {
                        dropoff: *dropoff,
                        return_to,
                        res_kind,
                        res_pos,
                        from_hunt,
                    };
                    e_mut.action_timer = 0.0;
                    e_mut.stuck_ticks = 0;
                    e_mut.villager_action = VillagerAction::Carrying;
                    self.start_move_to(idx, drop_pos, Some(*dropoff), 0.4);
                }
            }
            Command::Build {
                builders,
                kind,
                tile,
            } => {
                if self.can_build(player, *kind).is_err() {
                    return;
                }
                // `TRIBE_Command::do_command_build` (`tcommand.cpp:195`): placement check,
                // then the full cost is paid on placement (`pay_obj_cost(id, 1.0)`).
                let fp = kind.footprint();
                if self.check_build_placement(player, *kind, *tile) != 0 {
                    return;
                }
                let cost = self.unit_cost(player, *kind);
                if !self.player_mut(player).resources.spend(cost) {
                    return;
                }
                self.map.set_building_footprint(*tile, fp, *kind, true);
                let center = Vec2::new(
                    tile.0 as f32 + fp.0 as f32 * 0.5,
                    tile.1 as f32 + fp.1 as f32 * 0.5,
                );
                let b_id = self.spawn_entity(player, *kind, center, 0, 0.0, *tile);
                let mut valid = Vec::with_capacity(builders.len());
                for &uid in builders {
                    if let Some(idx) = self.entity_index(uid)
                        && self.entities[idx].owner == player
                        && self.entities[idx].kind == UnitKind::Villager
                        && !self.entities[idx].is_dying()
                    {
                        valid.push(idx);
                    }
                }
                self.assign_pathing_group(&valid);
                for idx in valid {
                    let e = &mut self.entities[idx];
                    e.state = EntityState::Build(b_id);
                    e.build_working = false;
                    e.stuck_ticks = 0;
                    e.villager_role = VillagerRole::Builder;
                    e.villager_action = VillagerAction::Walking;
                    self.start_move_to(idx, center, Some(b_id), 0.4);
                }
            }
            Command::Tribute { to, resource, amount } => {
                let Some((give, pay)) = self.tribute_amounts(player, *to, *resource, *amount) else { return };
                self.player_mut(player).resources.add(*resource, -pay);
                self.player_mut(player).stats.tribute_sent.add(*resource, pay);
                self.player_mut(*to).resources.add(*resource, give);
                self.player_mut(*to).stats.tribute_received.add(*resource, give);
            }
            Command::Delete { target } => {
                let Some(idx) = self.entity_index(*target) else { return };
                let e = &self.entities[idx];
                if e.owner != player || e.is_dying() || e.is_carcass {
                    return;
                }
                if e.kind.is_building() && !e.is_completed() {
                    // TRIBE_Building_Object::cancel_build (`t_b_obj.cpp:672`): refund
                    // `(1 - build_pts / required) × 0.5` of the cost, then hp = 0.
                    if e.hp > 0.0 {
                        let percent = ((1.0 - e.build_progress) * 0.5).clamp(0.0, 1.0);
                        let c = self.unit_cost(player, e.kind);
                        let r = &mut self.player_mut(player).resources;
                        r.food += c.food * percent;
                        r.wood += c.wood * percent;
                        r.gold += c.gold * percent;
                        r.stone += c.stone * percent;
                    }
                }
                // `die_die_die`: hp = 0, the normal death follows.
                self.entities[idx].hp = 0.0;
                self.stop_moving(idx);
                self.mark_entity_dying(idx, 0.0, false);
            }
            Command::RepairOrBuild { builders, target } => {
                let Some(t_idx) = self.entity_index(*target) else {
                    return;
                };
                let b = &self.entities[t_idx];
                // Build: own foundations. Repair (`TRIBE_Action_Repair::update`): an active
                // building of the player or an ally.
                // `TRIBE_Task_List::get_target_task` (`ttsk_lst.cpp:61-92`): an own foundation
                // gets the build task; a damaged active building (own or allied, never a
                // farm) gets the repair task; anything else has no task.
                let build = b.owner == player && !b.is_completed();
                let repair = b.is_completed()
                    && b.hp < b.max_hp
                    && b.kind != UnitKind::Farm
                    && (b.owner == player || (!b.owner.is_gaia() && !self.is_hostile(player, b.owner)));
                if !(build || repair) || !b.kind.is_building() || b.is_dying() {
                    return;
                }
                let center = b.pos;
                let mut valid = Vec::with_capacity(builders.len());
                for &uid in builders {
                    if let Some(idx) = self.entity_index(uid)
                        && self.entities[idx].owner == player
                        && self.entities[idx].kind == UnitKind::Villager
                        && !self.entities[idx].is_dying()
                    {
                        valid.push(idx);
                    }
                }
                self.assign_pathing_group(&valid);
                for idx in valid {
                    let e = &mut self.entities[idx];
                    e.state = EntityState::Build(*target);
                    e.build_working = false;
                    e.stuck_ticks = 0;
                    e.villager_role = VillagerRole::Builder;
                    e.villager_action = VillagerAction::Walking;
                    self.start_move_to(idx, center, Some(*target), 0.4);
                }
            }
            Command::Train { building, kind } => {
                if kind.is_building() {
                    return;
                }
                let Some(b_idx) = self.entity_index(*building) else {
                    return;
                };
                let b = &self.entities[b_idx];
                // A building researching cancels any queue on its next update
                // (`update_production_queue`), refunded: nothing changes.
                if b.owner != player
                    || !b.is_completed()
                    || b.is_dying()
                    || !self.can_train_at(player, *kind, b.kind)
                    || b.train_queue.iter().any(|j| !matches!(j.kind, TrainJobKind::Unit(_)))
                {
                    return;
                }
                // `add_to_production_queue`: another unit than the last record empties the
                // queue (each one refunded, the one in training loses its progress).
                let other = b.train_queue.back().is_some_and(|j| !matches!(j.kind, TrainJobKind::Unit(k) if k == *kind));
                if other {
                    self.cancel_unit_queue(b_idx);
                }
                let cost = self.unit_cost(player, *kind);
                let total_sec = self.stats_for(player).get(*kind).train_time_sec;
                if !self.player_mut(player).resources.spend(cost) {
                    return;
                }
                self.entities[b_idx].train_queue.push_back(TrainJob {
                    kind: TrainJobKind::Unit(*kind),
                    total_sec,
                    remaining_sec: total_sec,
                    started: false,
                    work_done: 0.0,
                });
            }
            Command::Untrain { building, kind } => {
                let Some(b_idx) = self.entity_index(*building) else { return };
                if self.entities[b_idx].owner != player {
                    return;
                }
                // `remove_from_production_queue(id, 1)`: from the last record of that unit.
                let q = &self.entities[b_idx].train_queue;
                let Some(i) = q.iter().rposition(|j| matches!(j.kind, TrainJobKind::Unit(k) if k == *kind)) else {
                    return;
                };
                self.entities[b_idx].train_queue.remove(i);
                self.refund(player, self.unit_cost(player, *kind));
            }
            Command::AdvanceAge { town_center } => {
                let Some(b_idx) = self.entity_index(*town_center) else {
                    return;
                };
                let b = &self.entities[b_idx];
                if b.owner != player
                    || b.kind != UnitKind::TownCenter
                    || !b.is_completed()
                    || b.is_dying()
                    || b.train_queue.len() >= 8
                {
                    return;
                }
                let Ok(next_age) = self.can_advance_age(player) else {
                    return;
                };
                if let Some(t) = self.age_tech_id(player, next_age).filter(|_| self.has_tech_tree()) {
                    self.start_research(player, *town_center, t);
                    return;
                }
                let (cost, total_sec) = self.age_advance_cost(player).unwrap_or_default();
                let p = self.player_mut(player);
                p.resources.spend(cost);
                p.researching_age = Some(next_age);
                self.entities[b_idx].train_queue.push_back(TrainJob {
                    kind: TrainJobKind::AdvanceAge(next_age),
                    total_sec,
                    remaining_sec: total_sec,
                    started: false,
                    work_done: 0.0,
                });
            }
            Command::Heal { units, target } => {
                let Some(t_idx) = self.entity_index(*target) else { return };
                let t = &self.entities[t_idx];
                if t.kind.is_building() || !t.is_alive_combat_target() || !self.is_ally(player, t.owner) {
                    return;
                }
                for &uid in units {
                    if let Some(idx) = self.entity_index(uid)
                        && self.entities[idx].owner == player
                        && self.entities[idx].kind == UnitKind::Priest
                        && !self.entities[idx].is_dying()
                        && uid != *target
                    {
                        self.start_heal(idx, *target);
                    }
                }
            }
            Command::BuildWall { builders, from, to } => {
                self.do_command_build_wall(player, builders, *from, *to);
            }
            Command::Cheat { code } => {
                if self.config.cheats && code.trim().eq_ignore_ascii_case("resource") {
                    let r = &mut self.player_mut(player).resources;
                    r.food += 1000.0;
                    r.wood += 1000.0;
                    r.gold += 1000.0;
                    r.stone += 1000.0;
                }
            }
            Command::Research { building, tech } => {
                self.start_research(player, *building, *tech as usize);
            }
            Command::SetRally { building, target } => {
                if let Some(b_idx) = self.entity_index(*building)
                    && self.entities[b_idx].owner == player
                    && self.entities[b_idx].kind.is_building()
                {
                    self.entities[b_idx].rally_point = self.clamp_world(*target);
                }
            }
            Command::Stop { units } => {
                for &uid in units {
                    if let Some(idx) = self.entity_index(uid)
                        && self.entities[idx].owner == player
                        && !self.entities[idx].is_dying()
                    {
                        if self.entities[idx].kind.is_building() {
                            self.stop_building(idx);
                            continue;
                        }
                        self.stop_moving(idx);
                        self.entities[idx].state = EntityState::Idle;
                        self.entities[idx].attack_engaged = false;
                        self.entities[idx].build_working = false;
                        if self.entities[idx].kind == UnitKind::Villager {
                            self.entities[idx].villager_role = VillagerRole::Idle;
                            self.entities[idx].villager_action = VillagerAction::Idle;
                        }
                    }
                }
            }
        }
    }

    #[inline]
    fn is_static_gaia(owner: PlayerId, kind: UnitKind) -> bool {
        owner.is_gaia() && !kind.is_mobile()
    }

    fn rebuild_placement_indices(&mut self) {
        let grid = Arc::make_mut(&mut self.static_gaia_spatial);
        grid.clear();
        self.dynamic_entities.clear();
        for (idx, e) in self.entities.iter().enumerate() {
            if Self::is_static_gaia(e.owner, e.kind) {
                grid.insert(idx, e.pos);
            } else {
                self.dynamic_entities.push(idx);
            }
        }
    }

    fn rebuild_spatial(&mut self) {
        self.spatial.clear();
        for (idx, e) in self.entities.iter().enumerate() {
            if !e.is_dying() && !Self::is_static_gaia(e.owner, e.kind) {
                self.spatial.insert(idx, e.pos);
            }
        }
    }

    /// Production queue of one building (`TRIBE_Building_Object::update_production_queue`,
    /// `TRIBE_Action_Make_Obj::update`). Runs inside the building's own update.
    fn update_production_for(&mut self, idx: usize) {
        let dt = self.clock.dt;
        let b = &mut self.entities[idx];
        if b.is_dying() || !b.is_completed() || b.train_queue.is_empty() {
            return;
        }
        let owner = b.owner;
        let pidx = (owner.0 as usize).min(self.players.len() - 1);
        let front = b.train_queue.front_mut().unwrap();
        match front.kind {
            TrainJobKind::AdvanceAge(next_age) => {
                front.remaining_sec = (front.remaining_sec - dt).max(0.0);
                if front.remaining_sec <= 0.0 {
                    b.train_queue.pop_front();
                    let p = &mut self.players[pidx];
                    let reached = p.age < next_age;
                    if reached {
                        p.age = next_age;
                    }
                    p.researching_age = None;
                    if reached {
                        self.on_age_reached(owner, next_age);
                    }
                }
            }
            TrainJobKind::Research(tech) => {
                // `TRIBE_Action_Make_Tech::update`: work = dt × the building's work_rate.
                let tech = tech as usize;
                let rate = self
                    .tech
                    .get(pidx)
                    .and_then(|t| t.master(b.kind.dat_id()))
                    .map_or(1.0, |m| m.moving_ext.work_rate);
                let work = dt * rate;
                let (effects, techs) = (Arc::clone(&self.effects), Arc::clone(&self.techs));
                let finished = self.tech[pidx].research(&effects, &techs, tech, work);
                let done = self.tech[pidx].tech_done.get(tech).copied().unwrap_or(0.0);
                let b = &mut self.entities[idx];
                if let Some(front) = b.train_queue.front_mut() {
                    front.remaining_sec = (front.total_sec - done).max(0.0);
                }
                if finished || self.tech[pidx].state(tech) == crate::tech::tech_state::DONE {
                    b.train_queue.pop_front();
                    if self.players[pidx].researching_age.is_some()
                        && [Age::Tool, Age::Bronze, Age::Iron]
                            .into_iter()
                            .any(|a| self.age_tech_id(owner, a) == Some(tech))
                    {
                        self.players[pidx].researching_age = None;
                    }
                    self.refresh_player_masters(owner);
                }
            }
            TrainJobKind::Unit(ukind) => {
                // `TRIBE_Building_Object::update_production_queue` (`t_b_obj.cpp:976`):
                // the make action is only created while population < limit and population
                // headroom (house space) > 0; otherwise the queue waits at 0% ("need
                // houses"). `TRIBE_Action_Make_Obj::update` then never checks population, so a
                // started unit finishes and spawns even if houses were lost meanwhile.
                if !front.started {
                    if self.pop_dirty {
                        // Population changes at once in the original (a unit's attributes
                        // go at DYING, a house's at completion).
                        self.recompute_pop_and_caps();
                    }
                    let (pop, pop_cap) = (self.players[pidx].pop, self.players[pidx].pop_cap);
                    if pop >= pop_cap {
                        return;
                    }
                    let b = &mut self.entities[idx];
                    b.train_queue.front_mut().unwrap().started = true;
                }
                // `TRIBE_Action_Make_Obj::update`: work_done += the building's work_rate × dt
                // until it reaches the unit's build_pts_required (read each update).
                let rate = self
                    .tech
                    .get(pidx)
                    .and_then(|t| t.master(Self::master_id(&self.entities[idx])))
                    .map_or(1.0, |m| m.moving_ext.work_rate);
                let needed = self.stats_for(owner).get(ukind).train_time_sec;
                let b = &mut self.entities[idx];
                let front = b.train_queue.front_mut().unwrap();
                front.work_done += rate * dt;
                front.total_sec = needed;
                front.remaining_sec = (needed - front.work_done).max(0.0);
                if needed <= front.work_done {
                    b.train_queue.pop_front();
                    let (near, bkind, rally) = (b.pos, b.kind, b.rally_point);
                    // `TRIBE_Action_Make_Obj::place_obj`: no room → refund, no unit.
                    let Some(spawn_pos) = self.place_obj(owner, near, bkind, ukind) else {
                        let c = self.unit_cost(owner, ukind);
                        let r = &mut self.players[pidx].resources;
                        r.food += c.food;
                        r.wood += c.wood;
                        r.gold += c.gold;
                        r.stone += c.stone;
                        return;
                    };
                    let uid = self.spawn_entity(
                        owner,
                        ukind,
                        spawn_pos,
                        0,
                        1.0,
                        (spawn_pos.x as i32, spawn_pos.y as i32),
                    );
                    // Count the new unit now so a second building finishing this step sees it.
                    self.players[pidx].pop += 1;
                    if rally.distance(near) > 2.2 {
                        if let Some(i) = self.entity_index(uid) {
                            self.entities[i].state = EntityState::Move(rally);
                            self.start_move_to(i, rally, None, 0.4);
                        }
                    }
                }
            }
        }
    }

    fn evasive_flee_goal(&self, pos: Vec2, away: Vec2, dist: f32, seed_hint: i32) -> Vec2 {
        let dir = if away.length_squared() < 1e-4 {
            Vec2::new(1.0, 0.0)
        } else {
            away.normalize()
        };
        let mut cand = self.clamp_world(pos + dir * dist);
        for attempt in 0..5i32 {
            if self.map.is_walkable(cand.x as i32, cand.y as i32) {
                return cand;
            }
            let h = seed_hint
                .wrapping_add(attempt * 37)
                .wrapping_mul(1103515245)
                .wrapping_add(12345);
            let mag_x = ((h.abs() >> 4) % 3 + 1) as f32;
            let mag_y = ((h.abs() >> 8) % 3 + 1) as f32;
            let dx = if (h & 1) == 0 { mag_x } else { -mag_x };
            let dy = if (h & 2) == 0 { mag_y } else { -mag_y };
            cand = self.clamp_world(cand + Vec2::new(dx, dy));
        }
        cand
    }

    /// Advances a unit's periodic-scan timer; true (and reset) once `period_ms` elapsed.
    /// Timed in ms so the cadence does not depend on how often unit AI runs.
    fn ai_scan_due(&mut self, idx: usize, ut_ms: u32, period_ms: u32) -> bool {
        let e = &mut self.entities[idx];
        e.ai_scan_ms = e.ai_scan_ms.saturating_add(ut_ms);
        let due = e.ai_scan_ms >= period_ms;
        if due {
            e.ai_scan_ms = 0;
        }
        due
    }

    /// Wildlife unit AI (`TribeHuntedAnimal/Elephant/LionUnitAIModule`), idle part.
    fn ai_wildlife(&mut self, idx: usize, ut_ms: u32, nearby_buf: &mut Vec<usize>) {
        let kind = self.entities[idx].kind;
        let pos = self.entities[idx].pos;
        let home = self.entities[idx].home_pos;
        let base_spd = self.stats.get(kind).speed;
        let los = self.stats.get(kind).los;

        match kind {
            UnitKind::Gazelle => {
                // Authentic TribeHuntedAnimalUnitAIModule: no random wandering;
                // stands grazing until player unit or Lion enters LOS (the DAT's 2 tiles), then flees speed * 3.0.
                if self.entities[idx].flee_cooldown <= 0.0 {
                    self.spatial.query_radius(pos, los, nearby_buf);
                    let mut closest_threat: Option<(Vec2, f32)> = None;
                    for &oi in nearby_buf.iter() {
                        if oi == idx {
                            continue;
                        }
                        let o = &self.entities[oi];
                        if o.is_dying() || o.is_carcass {
                            continue;
                        }
                        let is_threat = (!o.owner.is_gaia() && o.kind.is_mobile() && !o.kind.is_artifact())
                            || o.kind == UnitKind::Lion;
                        if !is_threat {
                            continue;
                        }
                        let d = pos.distance(o.pos);
                        if d <= los && closest_threat.is_none_or(|(_, bd)| d < bd) {
                            closest_threat = Some((o.pos, d));
                        }
                    }
                    if let Some((threat_pos, _)) = closest_threat {
                        let evasive_dist = base_spd * 3.0; // g_ai_evasive_distance_scale = 3.0
                        let goal = self.evasive_flee_goal(
                            pos,
                            pos - threat_pos,
                            evasive_dist,
                            self.ai_seed_for(idx) as i32,
                        );
                        self.entities[idx].state = EntityState::Move(goal);
                        self.entities[idx].flee_cooldown = 1.6;
                        self.start_move_to(idx, goal, None, 0.4);
                    }
                }
            }
            UnitKind::Elephant => {
                // `TribeElephantUnitAIModule`: passive (`processIdle` returns 5, no wandering);
                // attacks the closest attacker when attacked. `UnitAIModule` has no leash, no
                // chase timer and no walk home: the elephant chases until its target is gone,
                // then stands where it is.
                if let Some(tid) = self.entities[idx].wildlife_aggro {
                    let valid = self.entity_index(tid).is_some_and(|ti| self.entities[ti].is_alive_combat_target());
                    if !valid {
                        self.entities[idx].wildlife_aggro = None;
                        self.entities[idx].attack_engaged = false;
                        self.entities[idx].state = EntityState::Idle;
                        self.stop_moving(idx);
                    }
                }
            }
            UnitKind::Lion => {
                // Authentic TribeLionUnitAIModule: aggros units & gazelles in LOS, returns home after hunt,
                // rests 25s after completing a kill (idleTimeoutValue = 25000).
                if let Some(tid) = self.entities[idx].wildlife_aggro {
                    let target_alive = self
                        .entity_index(tid)
                        .filter(|&ti| self.entities[ti].is_alive_combat_target());
                    let keep = target_alive.is_some_and(|ti| {
                        let t = &self.entities[ti];
                        pos.distance(home) <= 14.0 && pos.distance(t.pos) <= los * 1.6
                    });
                    if !keep {
                        let rest_sec = if target_alive.is_none() { 25.0 } else { 1.5 };
                        self.entities[idx].wildlife_aggro = None;
                        self.entities[idx].attack_engaged = false;
                        self.entities[idx].flee_cooldown = rest_sec;
                        self.entities[idx].state = EntityState::Move(home);
                        self.start_move_to(idx, home, None, 0.4);
                    }
                } else if self.entities[idx].flee_cooldown <= 0.0
                    && self.ai_scan_due(idx, ut_ms, LION_SCAN_MS)
                {
                    self.spatial.query_radius(pos, los, nearby_buf);
                    let mut player_prey: Option<(EntityId, f32)> = None;
                    let mut gazelle_prey: Option<(EntityId, f32)> = None;
                    for &oi in nearby_buf.iter() {
                        if oi == idx {
                            continue;
                        }
                        let o = &self.entities[oi];
                        if !o.is_alive_combat_target() || !o.kind.is_mobile() {
                            continue;
                        }
                        let d = pos.distance(o.pos);
                        if !o.owner.is_gaia() {
                            if d <= los && player_prey.is_none_or(|(_, bd)| d < bd) {
                                player_prey = Some((o.id, d));
                            }
                        } else if o.kind == UnitKind::Gazelle
                            && d <= 3.2
                            && gazelle_prey.is_none_or(|(_, bd)| d < bd)
                        {
                            gazelle_prey = Some((o.id, d));
                        }
                    }
                    if let Some((pid, _)) = player_prey.or(gazelle_prey) {
                        let ppos = self.entity(pid).map_or(pos, |e| e.pos);
                        self.entities[idx].wildlife_aggro = Some(pid);
                        self.entities[idx].attack_engaged = false;
                        self.entities[idx].state = EntityState::AttackUnit(pid);
                        self.start_move_to(idx, ppos, Some(pid), 0.4);
                    }
                }
            }
            _ => {}
        }
    }

    fn update_entity(&mut self, idx: usize, nearby_buf: &mut Vec<usize>) {
        let dt = self.clock.dt;
        {
            let (pstats, base) = (&self.pstats, &self.stats);
            let e = &mut self.entities[idx];
            if e.kind.is_mobile() && !e.is_dying() && !e.is_carcass && e.vel.length_squared() > 0.02 {
                let speed = pstats.get(e.owner.0 as usize).unwrap_or(base).get(e.kind).speed.max(0.5);
                let ratio = (e.vel.length() / speed).clamp(0.4, 1.35);
                e.anim_time += dt * ratio;
            } else {
                e.anim_time += dt;
            }
            e.attack_cooldown = (e.attack_cooldown - dt).max(0.0);
            if let Some(t) = e.fight_t {
                e.fight_t = Some(t + dt);
            }
            e.hit_flash = (e.hit_flash - dt * 3.0).max(0.0);
            e.flee_cooldown = (e.flee_cooldown - dt).max(0.0);
        }
        self.update_production_for(idx);
        let mut damages = Vec::new();
        let mut projectiles = Vec::new();
        self.update_entity_body(idx, nearby_buf, &mut damages, &mut projectiles);
        self.flush_combat(damages, projectiles);
    }

    /// `RGE_Action_Attack` states 6 → 7: when `ready` (timer run out, target in range)
    /// the attack timer is reset and the fight sprite starts; the blow lands or the
    /// missile leaves when the sprite passes `fire_missile_at_frame` (its middle frame if
    /// 0). A ranged unit shows its wait sprite between shots, so its fight sprite starts
    /// over each time; a melee unit keeps looping it and strikes the next time the loop
    /// passes that frame. Returns true on the step the attack happens.
    fn attack_swing(&mut self, idx: usize, ready: bool, reload: f32, ranged: bool, master: i16) -> bool {
        let dt = self.clock.dt;
        if let Some(d) = self.entities[idx].swing {
            let d = d - dt;
            if d <= 0.0 {
                self.entities[idx].swing = None;
                return true;
            }
            self.entities[idx].swing = Some(d);
            return false;
        }
        if !ready {
            return false;
        }
        let (fire_t, cycle) = self.fight_timing(self.entities[idx].owner, master);
        let e = &mut self.entities[idx];
        e.attack_cooldown = reload;
        let delay = match e.fight_t {
            Some(t) if !ranged && cycle > 0.0 => {
                let d = (fire_t - t.rem_euclid(cycle)).rem_euclid(cycle);
                if d <= 0.0 { cycle } else { d }
            }
            _ => {
                e.fight_t = Some(0.0);
                fire_t
            }
        };
        if delay <= 0.0 {
            return true;
        }
        e.swing = Some(delay);
        false
    }

    /// Seconds from the start of `master`'s fight sprite to its fire frame, and the
    /// sprite's length (0, 0 without a DAT: the attack happens at once).
    /// The fight sprite (`attack_graphic`) of `owner`'s master `master` (-1 if none).
    pub fn master_attack_graphic(&self, owner: PlayerId, master: i16) -> i16 {
        self.tech.get(owner.0 as usize).and_then(|t| t.master(master)).map_or(-1, |m| m.attack_graphic)
    }

    pub fn fight_timing(&self, owner: PlayerId, master: i16) -> (f32, f32) {
        let Some(m) = self.tech.get(owner.0 as usize).and_then(|t| t.master(master)) else {
            return (0.0, 0.0);
        };
        let Some(&(frames, dur)) = self.sprite_timing.get(&m.attack_graphic) else {
            return (0.0, 0.0);
        };
        let mut f = m.combat_ext.fire_missile_at_frame;
        if f == 0 {
            f = (frames as f32 * 0.5) as i16;
        }
        (f.max(0) as f32 * dur, frames as f32 * dur)
    }

    fn update_entity_body(
        &mut self,
        idx: usize,
        nearby_buf: &mut Vec<usize>,
        damages: &mut Vec<PendingDmg>,
        projectiles: &mut Vec<PendingProj>,
    ) {
        let dt = self.clock.dt;
        if self.entities[idx].is_dying() {
            self.entities[idx].death_timer += dt;
            return;
        }
        let src_master = Self::master_id(&self.entities[idx]);
        // Carcass: still a resource while meat remains; rots by the master's decay rate
        // (`RGE_Static_Object::update`, DYING/DEAD branch).
        if self.entities[idx].is_carcass {
            let decay = self.stats.get(self.entities[idx].kind).decay_rate;
            let e = &mut self.entities[idx];
            e.death_timer += dt;
            e.resource_left = (e.resource_left - decay * dt).max(0.0);
            if e.resource_left <= 0.01 {
                e.resource_left = 0.0;
                self.mark_entity_dying(idx, 0.0, true);
            }
            return;
        }

        let kind = self.entities[idx].kind;
        let owner = self.entities[idx].owner;

        // Watch Tower defensive fire
        if kind == UnitKind::WatchTower {
            if !self.entities[idx].is_completed() {
                return;
            }
            // `TribeTowerUnitAIModule`: the target is the unit AI's (`bestUnitToAttack`);
            // the attack action fires at it while it stays in range and in sight.
            let st = self.stats_for(owner).get(kind).clone();
            match self.tower_ready(idx) {
                None => self.tower_attack_failed(idx),
                Some(false) => {}
                Some(true) if self.entities[idx].attack_cooldown > 0.0 => {}
                Some(true) => {
                    let tid = self.entities[idx].ai.target.unwrap();
                    let tpos = self.entity(tid).map_or(self.entities[idx].pos, |t| t.pos);
                    let tower_id = self.entities[idx].id;
                    self.entities[idx].attack_cooldown = st.reload_time;
                    projectiles.push(PendingProj {
                        owner,
                        attacker: tower_id,
                        target_pos: tpos,
                        target_id: Some(tid),
                        damage: st.attack,
                        slp_id: st.projectile_slp,
                        src_master,
                    });
                }
            }
            return;
        }

        if kind == UnitKind::Farm && self.entities[idx].is_completed() {
            // `RGE_Action_Make::update`: the farm makes food at `work_rate × work_val1`
            // until its timer runs out, farmer or not.
            if self.config.infinite_farms {
                let full = self.stats_for(owner).work.farm_food;
                let e = &mut self.entities[idx];
                e.farm_timer = full;
                e.resource_left = full;
            } else {
                let rate = self.stats_for(owner).work.farm_make_rate;
                let e = &mut self.entities[idx];
                e.farm_timer = (e.farm_timer - rate * dt).max(0.0);
            }
        }
        if !kind.is_mobile() {
            return;
        }

        // `TRIBE_Combat_Object::update`: priests regain faith at attribute 35 per second.
        if kind == UnitKind::Priest {
            let rate = self.player_attribute(owner, PRIEST_FAITH_RECHARGE);
            let e = &mut self.entities[idx];
            e.faith = (e.faith + rate * dt).min(100.0);
        }

        let state = self.entities[idx].state.clone();
        // Any other action drops a pending blow and the fight sprite.
        let attacking = match state {
            EntityState::AttackMove(_) | EntityState::AttackUnit(_) | EntityState::AttackGround { .. } => {
                self.entities[idx].attack_engaged
            }
            EntityState::Gather { .. } => self.entities[idx].villager_action == VillagerAction::Proceeding,
            _ => false,
        };
        if !attacking {
            let e = &mut self.entities[idx];
            e.swing = None;
            e.fight_t = None;
        }
        match state {
            EntityState::Idle => {
                // Target acquisition for idle units is unit AI (`run_unit_ai`).
                if kind == UnitKind::Villager {
                    self.entities[idx].villager_action = VillagerAction::Idle;
                }
            }
            EntityState::Move(goal) => {
                if kind == UnitKind::Villager {
                    self.entities[idx].villager_action = VillagerAction::Walking;
                }
                match self.step_move_to(idx, goal, None, 0.4) {
                    MoveOutcome::InProgress => {}
                    MoveOutcome::Arrived | MoveOutcome::Failed => {
                        self.stop_moving(idx);
                        self.entities[idx].state = EntityState::Idle;
                        if kind == UnitKind::Villager {
                            self.entities[idx].villager_action = VillagerAction::Idle;
                        }
                    }
                }
            }
            EntityState::AttackMove(goal) => {
                let allow_pvp = !self.config.bronze_age_combat_only
                    || self.player(owner).age >= Age::Bronze;
                let los = self.stats_for(owner).get(kind).los;
                let pos = self.entities[idx].pos;
                let enemy_opt = if allow_pvp {
                    self.find_nearest_enemy(owner, pos, los, nearby_buf)
                } else {
                    None
                };
                if let Some(enemy_id) = enemy_opt {
                    if self.entities[idx].am_target != Some(enemy_id) {
                        // A new target: `TRIBE_Combat_Object::attack` (flare for a missile unit).
                        self.entities[idx].am_target = Some(enemy_id);
                        self.attack_flare(idx, enemy_id);
                    }
                    let e_idx = self.entity_index(enemy_id).unwrap();
                    let tpos = self.entities[e_idx].pos;
                    let t_rad = self.stats.get(self.entities[e_idx].kind).radius;
                    let st = self.stats_for(owner).get(kind).clone();
                    let (eff_range, eff_reload, eff_atk) =
                        self.effective_combat_params(owner, kind, &st);
                    let move_range = eff_range.max(0.4);
                    let radius_diag = st.radius * std::f32::consts::SQRT_2;
                    let max_fight_gap = radius_diag + move_range + 0.3;
                    let gap = box_gap(pos, st.radius, tpos, t_rad);
                    let in_reach = if self.entities[idx].attack_engaged {
                        gap <= max_fight_gap
                    } else {
                        gap <= move_range
                    };
                    if in_reach {
                        self.stop_moving(idx);
                        self.entities[idx].attack_engaged = true;
                        let tgt_ang = angle_between(pos, tpos);
                        let e = &mut self.entities[idx];
                        e.facing_angle = move_angle_toward(e.facing_angle, tgt_ang, 18.0 * dt);
                        // `RGE_Action_Attack`: closer than `minimum_weapon_range` it does not fire.
                        let ready = e.attack_cooldown <= 0.0 && !(st.min_range > 0.0 && gap < st.min_range);
                        if self.attack_swing(idx, ready, eff_reload, st.is_ranged, src_master) {
                            let e = &self.entities[idx];
                            if st.is_ranged {
                                projectiles.push(PendingProj {
                                    owner,
                                    attacker: e.id,
                                    target_pos: tpos,
                                    target_id: Some(enemy_id),
                                    damage: eff_atk,
                                    slp_id: st.projectile_slp,
                                    src_master,
                                });
                            } else {
                                damages.push(PendingDmg {
                                    target: enemy_id,
                                    attacker: e.id,
                                    amount: eff_atk,
                                    src_master,
                                });
                            }
                        }
                    } else {
                        self.entities[idx].attack_engaged = false;
                        match self.step_move_to(idx, tpos, Some(enemy_id), move_range) {
                            MoveOutcome::InProgress => {}
                            MoveOutcome::Arrived => {
                                let cur_gap = box_gap(self.entities[idx].pos, st.radius, tpos, t_rad);
                                if cur_gap <= max_fight_gap {
                                    self.entities[idx].attack_engaged = true;
                                }
                            }
                            MoveOutcome::Failed => {}
                        }
                    }
                } else {
                    if self.entities[idx].move_target_id.is_some() {
                        self.entities[idx].attack_engaged = false;
                        self.start_move_to(idx, goal, None, 0.4);
                    }
                    match self.step_move_to(idx, goal, None, 0.4) {
                        MoveOutcome::InProgress => {}
                        MoveOutcome::Arrived | MoveOutcome::Failed => {
                            self.stop_moving(idx);
                            self.entities[idx].state = EntityState::Idle;
                        }
                    }
                }
            }
            EntityState::AttackGround { pos: gpos, indirect, fired } => {
                let st = self.stats_for(owner).get(kind).clone();
                let (eff_range, eff_reload, eff_atk) = self.effective_combat_params(owner, kind, &st);
                let range = eff_range.max(0.4);
                let pos = self.entities[idx].pos;
                let dist = pos.distance(gpos);
                // `ready_to_attack` for a point: `distance_to_position` against
                // `sqrt(rx² + ry²) + range + 0.3`.
                let reach = st.radius * std::f32::consts::SQRT_2 + range + 0.3;
                if !self.entities[idx].attack_engaged {
                    // State 4: the move into range.
                    if dist > reach {
                        match self.step_move_to(idx, gpos, None, range) {
                            MoveOutcome::InProgress => return,
                            MoveOutcome::Arrived | MoveOutcome::Failed => {}
                        }
                    }
                    if self.entities[idx].pos.distance(gpos) > reach {
                        // The move failed (state 13).
                        self.stop_moving(idx);
                        let e = &mut self.entities[idx];
                        e.state = EntityState::Idle;
                        return;
                    }
                } else if dist > reach {
                    // Out of range again (`set_state(4)`): walk, one step closer to ending.
                    let indirect = indirect.saturating_sub(1);
                    self.entities[idx].attack_engaged = false;
                    self.entities[idx].state = EntityState::AttackGround { pos: gpos, indirect, fired };
                    self.start_move_to(idx, gpos, None, range);
                    return;
                }
                let pos = self.entities[idx].pos;
                let dist = pos.distance(gpos);
                self.stop_moving(idx);
                self.entities[idx].attack_engaged = true;
                let tgt_ang = angle_between(pos, gpos);
                let e = &mut self.entities[idx];
                e.facing_angle = move_angle_toward(e.facing_angle, tgt_ang, 18.0 * dt);
                // Closer than `minimum_weapon_range`: "too close" (0x1FE), the unit AI stops
                // the action (`ready_to_attack`, target_obj == 0 path).
                if dist < st.min_range && e.swing.is_none() {
                    e.state = EntityState::Idle;
                    e.attack_engaged = false;
                    e.fight_t = None;
                    return;
                }
                let ready = e.attack_cooldown <= 0.0;
                if ready && e.swing.is_none() && fired && indirect == 0 {
                    // State 7 → 2: the attack is over.
                    e.state = EntityState::Idle;
                    e.attack_engaged = false;
                    return;
                }
                if self.attack_swing(idx, ready, eff_reload, st.is_ranged, src_master) {
                    let e = &mut self.entities[idx];
                    e.state = EntityState::AttackGround { pos: gpos, indirect, fired: true };
                    if st.is_ranged {
                        projectiles.push(PendingProj {
                            owner,
                            attacker: e.id,
                            target_pos: gpos,
                            target_id: None,
                            damage: eff_atk,
                            slp_id: st.projectile_slp,
                            src_master,
                        });
                    }
                }
            }
            EntityState::AttackUnit(target_id) => {
                let Some(t_idx) = self.entity_index(target_id) else {
                    self.stop_moving(idx);
                    self.entities[idx].state = EntityState::Idle;
                    self.entities[idx].attack_engaged = false;
                    return;
                };
                let t_owner = self.entities[t_idx].owner;
                // A player's unit drops a target that became its own or an ally's (converted).
                // Gaia (lions, elephants) and attacks on Gaia animals are not diplomacy.
                if !self.entities[t_idx].is_alive_combat_target()
                    || (!owner.is_gaia() && !t_owner.is_gaia() && !self.is_hostile(owner, t_owner))
                {
                    self.stop_moving(idx);
                    self.entities[idx].state = EntityState::Idle;
                    self.entities[idx].attack_engaged = false;
                    return;
                }

                let tpos = self.entities[t_idx].pos;
                let t_rad = self.stats.get(self.entities[t_idx].kind).radius;
                let st = self.stats_for(owner).get(kind).clone();
                let (eff_range, eff_reload, eff_atk) =
                    self.effective_combat_params(owner, kind, &st);
                let move_range = eff_range.max(0.4);
                let radius_diag = st.radius * std::f32::consts::SQRT_2;
                let max_fight_gap = radius_diag + move_range + 0.3;
                let pos = self.entities[idx].pos;
                let gap = box_gap(pos, st.radius, tpos, t_rad);

                let in_reach = if self.entities[idx].attack_engaged {
                    gap <= max_fight_gap
                } else {
                    gap <= move_range
                };

                if in_reach {
                    self.stop_moving(idx);
                    self.entities[idx].attack_engaged = true;
                    let tgt_ang = angle_between(pos, tpos);
                    let e = &mut self.entities[idx];
                    e.facing_angle = move_angle_toward(e.facing_angle, tgt_ang, 18.0 * dt);
                    // `RGE_Action_Attack::ready_to_attack`: a hidden target fails the action
                    // (state 13); closer than `minimum_weapon_range` it notifies 0x1FE ("too
                    // close"), and the unit AI stops the action and drops the target
                    // (`stopAction`, `removeCurrentTarget`, `stopObject`).
                    let hidden = e.swing.is_none() && self.attack_target_hidden(owner, t_idx);
                    let e = &mut self.entities[idx];
                    if hidden || (st.min_range > 0.0 && gap < st.min_range && e.swing.is_none()) {
                        self.stop_moving(idx);
                        let e = &mut self.entities[idx];
                        e.state = EntityState::Idle;
                        e.attack_engaged = false;
                        e.fight_t = None;
                        return;
                    }
                    let ready = e.attack_cooldown <= 0.0;
                    if self.attack_swing(idx, ready, eff_reload, st.is_ranged, src_master) {
                        let e = &self.entities[idx];
                        if st.is_ranged {
                            projectiles.push(PendingProj {
                                owner,
                                attacker: e.id,
                                target_pos: tpos,
                                target_id: Some(target_id),
                                damage: eff_atk,
                                slp_id: st.projectile_slp,
                                src_master,
                            });
                        } else {
                            damages.push(PendingDmg {
                                target: target_id,
                                attacker: e.id,
                                amount: eff_atk,
                                src_master,
                            });
                        }
                    }
                } else {
                    self.entities[idx].attack_engaged = false;
                    match self.step_move_to(idx, tpos, Some(target_id), move_range) {
                        MoveOutcome::InProgress => {}
                        MoveOutcome::Arrived => {
                            let cur_gap = box_gap(self.entities[idx].pos, st.radius, tpos, t_rad);
                            if cur_gap <= max_fight_gap {
                                self.entities[idx].attack_engaged = true;
                            }
                        }
                        MoveOutcome::Failed => {
                            self.stop_moving(idx);
                            self.entities[idx].state = EntityState::Idle;
                            self.entities[idx].attack_engaged = false;
                        }
                    }
                }
            }
            EntityState::Gather {
                target,
                kind: res_kind,
                last_pos,
            } => {
                let phase = self.entities[idx].gather_phase;
                let is_human = self.player(owner).is_human;
                match phase {
                    GatherPhase::Searching => {
                        self.entities[idx].villager_action = VillagerAction::Idle;
                        self.entities[idx].vel = Vec2::ZERO;
                        if self.entities[idx].action_timer < 0.0 {
                            self.entities[idx].action_timer += dt;
                            if self.entities[idx].action_timer >= 0.0 {
                                self.enter_gather_search(idx, res_kind, last_pos);
                            }
                        } else {
                            self.enter_gather_search(idx, res_kind, last_pos);
                        }
                    }
                    GatherPhase::MovingToLastPos => {
                        self.entities[idx].villager_action = VillagerAction::Walking;
                        match self.step_move_to(idx, last_pos, None, 0.4) {
                            MoveOutcome::InProgress => {}
                            MoveOutcome::Arrived => {
                                self.enter_gather_search(idx, res_kind, last_pos);
                            }
                            MoveOutcome::Failed => {
                                if !is_human {
                                    self.stop_moving(idx);
                                    self.entities[idx].state = EntityState::Idle;
                                    self.entities[idx].villager_role = VillagerRole::Idle;
                                    self.entities[idx].villager_action = VillagerAction::Idle;
                                } else {
                                    self.enter_gather_search(idx, res_kind, last_pos);
                                }
                            }
                        }
                    }
                    GatherPhase::MovingToTarget | GatherPhase::Turning => {
                        let t_opt = self.entity_index(target).filter(|&ti| {
                            !self.entities[ti].is_dying()
                                && !self.entities[ti].is_skeleton_corpse
                                && (self.entities[ti].resource_left > 0.0
                                    || (self.entities[ti].kind.is_wildlife()
                                        && self.entities[ti].is_alive_combat_target()))
                        });
                        let Some(t_idx) = t_opt else {
                            self.entities[idx].gather_phase = GatherPhase::MovingToLastPos;
                            self.start_move_to(idx, last_pos, None, 0.4);
                            return;
                        };
                        let t_pos = self.entities[t_idx].pos;
                        let t_kind = self.entities[t_idx].kind;
                        let t_is_carcass = self.entities[t_idx].is_carcass;
                        let t_hp = self.entities[t_idx].hp;
                        let t_rad = self.stats.get(t_kind).radius;
                        let pos = self.entities[idx].pos;
                        let my_id = self.entities[idx].id;
                        let my_r = self.stats.get(kind).radius;

                        if t_kind == UnitKind::Farm && self.is_farm_claimed_by_other(target, my_id) {
                            if let Some(free_farm) =
                                self.find_nearest_unclaimed_farm(owner, pos, my_id)
                            {
                                let fp = self.entity(free_farm).unwrap().pos;
                                self.entities[idx].state = EntityState::Gather {
                                    target: free_farm,
                                    kind: UnitKind::Farm,
                                    last_pos: fp,
                                };
                                self.entities[idx].gather_phase = GatherPhase::MovingToTarget;
                                self.entities[idx].villager_role = VillagerRole::Farmer;
                                self.entities[idx].villager_action = VillagerAction::Walking;
                                self.start_move_to(idx, fp, Some(free_farm), 0.4);
                            } else {
                                self.stop_moving(idx);
                                self.entities[idx].state = EntityState::Idle;
                                self.entities[idx].villager_role = VillagerRole::Idle;
                                self.entities[idx].villager_action = VillagerAction::Idle;
                            }
                            return;
                        }

                        // Hunt live wildlife (`TRIBE_Action_Hunt`)
                        if t_kind.is_wildlife() && !t_is_carcass && t_hp > 0.0 {
                            self.entities[idx].villager_role = VillagerRole::Hunter;
                            let (hunt_range, hunt_reload) = self.hunter_attack(owner);
                            if box_gap(pos, my_r, t_pos, t_rad) <= hunt_range {
                                self.stop_moving(idx);
                                let tgt_ang = angle_between(pos, t_pos);
                                let e = &mut self.entities[idx];
                                e.facing_angle =
                                    move_angle_toward(e.facing_angle, tgt_ang, 18.0 * dt);
                                e.villager_action = VillagerAction::Proceeding;
                                let ready = e.attack_cooldown <= 0.0;
                                let hunter = VillagerRole::Hunter.dat_id();
                                if self.attack_swing(idx, ready, hunt_reload, true, hunter) {
                                    projectiles.push(PendingProj {
                                        owner,
                                        attacker: my_id,
                                        target_pos: t_pos,
                                        target_id: Some(target),
                                        damage: 4.5,
                                        slp_id: 243,
                                        src_master: VillagerRole::Hunter.dat_id(),
                                    });
                                }
                            } else {
                                self.entities[idx].villager_action = VillagerAction::Walking;
                                match self.step_move_to(idx, t_pos, Some(target), hunt_range) {
                                    MoveOutcome::InProgress => {}
                                    MoveOutcome::Arrived => {
                                        self.stop_moving(idx);
                                    }
                                    MoveOutcome::Failed => {
                                        if !is_human {
                                            self.stop_moving(idx);
                                            self.entities[idx].state = EntityState::Idle;
                                            self.entities[idx].villager_role = VillagerRole::Idle;
                                            self.entities[idx].villager_action = VillagerAction::Idle;
                                        } else {
                                            self.enter_gather_search(idx, res_kind, last_pos);
                                        }
                                    }
                                }
                            }
                            return;
                        }

                        // Move to resource node, felled tree, carcass, or farm (`RGE_Action_Gather` state 4).
                        self.entities[idx].villager_action = VillagerAction::Walking;
                        match self.step_move_to(idx, t_pos, Some(target), 0.4) {
                            MoveOutcome::InProgress => {}
                            MoveOutcome::Arrived => {
                                self.stop_moving(idx);
                                self.entities[idx].gather_phase = GatherPhase::Working;
                            }
                            MoveOutcome::Failed => {
                                if !is_human {
                                    self.stop_moving(idx);
                                    self.entities[idx].state = EntityState::Idle;
                                    self.entities[idx].villager_role = VillagerRole::Idle;
                                    self.entities[idx].villager_action = VillagerAction::Idle;
                                } else {
                                    self.enter_gather_search(idx, res_kind, last_pos);
                                }
                            }
                        }
                    }
                    GatherPhase::Working => {
                        let t_opt = self.entity_index(target).filter(|&ti| {
                            !self.entities[ti].is_dying() && !self.entities[ti].is_skeleton_corpse
                        });
                        let Some(t_idx) = t_opt else {
                            // State 7 with no target: return if holding anything (`> 0`).
                            if self.entities[idx].carry_amount > 0.0
                                && let Some(rt) = self.entities[idx].carry_type
                            {
                                let from_hunt = self.entities[idx].carry_from_hunt;
                                let pos = self.entities[idx].pos;
                                if let Some(drop_id) =
                                    self.find_nearest_dropoff(owner, pos, rt, from_hunt)
                                {
                                    let drop_pos = self.entity(drop_id).unwrap().pos;
                                    self.entities[idx].state = EntityState::ReturnResource {
                                        dropoff: drop_id,
                                        return_to: None,
                                        res_kind: Some(res_kind),
                                        res_pos: last_pos,
                                        from_hunt,
                                    };
                                    self.entities[idx].action_timer = 0.0;
                                    self.entities[idx].villager_action = VillagerAction::Carrying;
                                    self.start_move_to(idx, drop_pos, Some(drop_id), 0.4);
                                } else {
                                    self.stop_moving(idx);
                                    self.entities[idx].state = EntityState::Idle;
                                    self.entities[idx].villager_action = VillagerAction::Idle;
                                }
                            } else {
                                self.enter_gather_search(idx, res_kind, last_pos);
                            }
                            return;
                        };

                        let t_pos = self.entities[t_idx].pos;
                        let t_kind = self.entities[t_idx].kind;
                        let t_is_carcass = self.entities[t_idx].is_carcass;
                        let t_is_felled = self.entities[t_idx].is_felled;
                        let t_hp = self.entities[t_idx].hp;
                        let pos = self.entities[idx].pos;
                        let my_id = self.entities[idx].id;

                        if t_kind == UnitKind::Farm && self.is_farm_claimed_by_other(target, my_id) {
                            if let Some(free_farm) =
                                self.find_nearest_unclaimed_farm(owner, pos, my_id)
                            {
                                let fp = self.entity(free_farm).unwrap().pos;
                                self.entities[idx].state = EntityState::Gather {
                                    target: free_farm,
                                    kind: UnitKind::Farm,
                                    last_pos: fp,
                                };
                                self.entities[idx].gather_phase = GatherPhase::MovingToTarget;
                                self.entities[idx].villager_role = VillagerRole::Farmer;
                                self.entities[idx].villager_action = VillagerAction::Walking;
                                self.start_move_to(idx, fp, Some(free_farm), 0.4);
                            } else {
                                self.stop_moving(idx);
                                self.entities[idx].state = EntityState::Idle;
                                self.entities[idx].villager_role = VillagerRole::Idle;
                                self.entities[idx].villager_action = VillagerAction::Idle;
                            }
                            return;
                        }

                        if t_kind.is_wildlife() && !t_is_carcass && t_hp > 0.0 {
                            self.entities[idx].gather_phase = GatherPhase::MovingToTarget;
                            let hunt_range = self.hunter_attack(owner).0;
                            self.start_move_to(idx, t_pos, Some(target), hunt_range);
                            return;
                        }

                        // `RGE_Action_Gather` state 7 never re-checks distance while gathering.
                        let tgt_ang = angle_between(pos, t_pos);
                        let e = &mut self.entities[idx];
                        e.vel = Vec2::ZERO;
                        e.move_speed = 0.0;
                        e.facing_angle = move_angle_toward(e.facing_angle, tgt_ang, 18.0 * dt);
                        e.villager_role = role_for_target(t_kind);
                        let work = self.stats_for(owner).work;

                        // Standing Tree must be felled before wood can be gathered
                        // `TRIBE_Action_Hunt` state 12 → `RGE_Action_Attack`: the Lumberjack (123)
                        // hits once per `reload_time`; a tree takes the plain sum of the attack
                        // values (`RGE_Static_Object::calculateDamage`, no armour) and falls
                        // once hp < 1. DAT: 3 per 1.0 s against 25 hp, so 9 hits.
                        if t_kind == UnitKind::Tree && !t_is_felled {
                            self.entities[idx].villager_action = VillagerAction::Proceeding;
                            if self.entities[idx].attack_cooldown <= 0.0 {
                                let (dmg, reload) = self
                                    .tech
                                    .get(owner.0 as usize)
                                    .and_then(|t| t.master(123))
                                    .map_or((3.0, 1.0), |m| {
                                        (m.attacks.iter().map(|a| a.1 as f32).sum::<f32>(), m.reload_time)
                                    });
                                self.entities[idx].attack_cooldown = reload;
                                let hp = self.entities[t_idx].hp - dmg;
                                self.entities[t_idx].hp = hp;
                                if hp < 1.0 {
                                    self.entities[t_idx].hp = 0.0;
                                    self.entities[t_idx].is_felled = true;
                                    self.sight_on_dying(t_idx);
                                }
                            }
                            return;
                        }

                        self.entities[idx].villager_action =
                            if t_kind == UnitKind::Tree || t_is_carcass {
                                VillagerAction::Working
                            } else {
                                VillagerAction::Proceeding
                            };

                        let Some(res_type) = t_kind.resource_yield() else {
                            self.stop_moving(idx);
                            self.entities[idx].state = EntityState::Idle;
                            return;
                        };
                        let from_hunt = t_kind.is_wildlife();
                        if self.entities[idx].carry_type != Some(res_type)
                            && self.entities[idx].carry_amount > 0.0
                        {
                            self.entities[idx].carry_amount = 0.0;
                        }
                        self.entities[idx].carry_type = Some(res_type);
                        self.entities[idx].carry_from_hunt = from_hunt;

                        // Task master's `work_rate × work_val1` and `attribute_max_amount`
                        // State 7: `give = work_val1 × work_rate × dt` (at most what the
                        // target holds); the gatherer gets `give × modifier` up to
                        // `capacity × modifier`, the target loses the matching `give`.
                        let wr = work.for_resource(res_type, from_hunt, t_kind == UnitKind::Farm);
                        let m = wr.modifier;
                        let cap = wr.capacity * m;
                        let mut give = (wr.rate * dt).min(self.entities[t_idx].resource_left);
                        let mut got = m * give;
                        let room = cap - self.entities[idx].carry_amount;
                        if got > room {
                            let excess = got - room;
                            got -= excess;
                            give -= excess / m;
                        }
                        self.entities[t_idx].resource_left -= give;
                        self.entities[idx].carry_amount += got;

                        // `attribute_amount_held <= g_gather_positive_amount_threshold` (0).
                        let depleted = self.entities[t_idx].resource_left <= 0.0;
                        if depleted {
                            self.entities[t_idx].resource_left = 0.0;
                            self.entities[t_idx].hp = 0.0;
                            let was_carcass = self.entities[t_idx].is_carcass;
                            self.mark_entity_dying(
                                t_idx,
                                if was_carcass { 0.0 } else { 1.5 },
                                was_carcass,
                            );
                        }

                        // State 7 → 8 once full or the target is empty; state 8 walks to the
                        // drop site with any amount > 0, however small (`act_gath.cpp:376`,
                        // `tact_hnt.cpp:413`, `set_state(8)`).
                        if self.entities[idx].carry_amount >= cap
                            || (depleted && self.entities[idx].carry_amount > 0.0)
                        {
                            if let Some(drop_id) =
                                self.find_nearest_dropoff(owner, pos, res_type, from_hunt)
                            {
                                let drop_pos = self.entity(drop_id).unwrap().pos;
                                self.entities[idx].state = EntityState::ReturnResource {
                                    dropoff: drop_id,
                                    return_to: if depleted { None } else { Some(target) },
                                    res_kind: Some(t_kind),
                                    res_pos: t_pos,
                                    from_hunt,
                                };
                                self.entities[idx].action_timer = 0.0;
                                self.entities[idx].villager_action = VillagerAction::Carrying;
                                self.start_move_to(idx, drop_pos, Some(drop_id), 0.4);
                            } else {
                                self.stop_moving(idx);
                                self.entities[idx].state = EntityState::Idle;
                                self.entities[idx].villager_action = VillagerAction::Idle;
                            }
                        } else if depleted {
                            self.enter_gather_search(idx, t_kind, t_pos);
                        }
                    }
                }
            }
            EntityState::ReturnResource {
                dropoff,
                return_to,
                res_kind,
                res_pos,
                from_hunt,
            } => {
                self.entities[idx].villager_action = VillagerAction::Carrying;
                let pos = self.entities[idx].pos;
                let drop_idx = self.entity_index(dropoff).filter(|&di| {
                    !self.entities[di].is_dying() && self.entities[di].is_completed()
                });
                let Some(di) = drop_idx else {
                    if let Some(rt) = self.entities[idx].carry_type
                        && let Some(new_drop) =
                            self.find_nearest_dropoff(owner, pos, rt, from_hunt)
                    {
                        let dp = self.entity(new_drop).unwrap().pos;
                        self.entities[idx].state = EntityState::ReturnResource {
                            dropoff: new_drop,
                            return_to,
                            res_kind,
                            res_pos,
                            from_hunt,
                        };
                        self.entities[idx].action_timer = 0.0;
                        self.start_move_to(idx, dp, Some(new_drop), 0.4);
                    } else {
                        self.stop_moving(idx);
                        self.entities[idx].state = EntityState::Idle;
                        self.entities[idx].villager_role = VillagerRole::Idle;
                        self.entities[idx].villager_action = VillagerAction::Idle;
                    }
                    return;
                };

                let dpos = self.entities[di].pos;
                let drad = self.stats.get(self.entities[di].kind).radius;
                let my_r = self.stats.get(kind).radius;

                // `RGE_Action_Gather` state 8 wait timer after drop-off jam (`timer = -3.0s`)
                if self.entities[idx].action_timer < 0.0 {
                    self.entities[idx].action_timer += dt;
                    self.entities[idx].vel = Vec2::ZERO;
                    self.entities[idx].move_speed = 0.0;
                    if self.entities[idx].action_timer >= 0.0 {
                        self.entities[idx].action_timer = 0.0;
                        self.start_move_to(idx, dpos, Some(dropoff), 0.4);
                    }
                    return;
                }

                match self.step_move_to(idx, dpos, Some(dropoff), 0.4) {
                    MoveOutcome::InProgress => {}
                    MoveOutcome::Failed => {
                        self.stop_moving(idx);
                        self.entities[idx].action_timer = -3.0;
                    }
                    MoveOutcome::Arrived => {
                        let cur_pos = self.entities[idx].pos;
                        if box_gap(cur_pos, my_r, dpos, drad) > GATHER_DROPOFF_DISTANCE_THRESHOLD {
                            self.stop_moving(idx);
                            self.entities[idx].action_timer = -3.0;
                            return;
                        }
                        if let Some(rt) = self.entities[idx].carry_type {
                            let amt = self.entities[idx].carry_amount;
                            self.player_mut(owner).resources.add(rt, amt);
                            self.player_mut(owner).stats.gathered.add(rt, amt);
                            let short = (SHORT_TRIP - dpos.distance(res_pos)).max(0.0);
                            self.player_mut(owner).stats.short_trips.add(rt, amt * short);
                        }
                        self.entities[idx].carry_amount = 0.0;
                        self.entities[idx].carry_type = None;

                        if let Some(tid) = return_to.filter(|&rid| {
                            self.entity(rid)
                                .is_some_and(|r| !r.is_dying() && r.resource_left > 0.0)
                        }) {
                            let tp = self.entity(tid).unwrap().pos;
                            let tk = self.entity(tid).unwrap().kind;
                            self.entities[idx].state = EntityState::Gather {
                                target: tid,
                                kind: tk,
                                last_pos: tp,
                            };
                            self.entities[idx].gather_phase = GatherPhase::MovingToTarget;
                            self.entities[idx].villager_role = role_for_target(tk);
                            self.entities[idx].villager_action = VillagerAction::Walking;
                            self.start_move_to(idx, tp, Some(tid), 0.4);
                        } else if let Some(rk) = res_kind {
                            // `act_gath.cpp:431`: walk back to `target_x/y` first (state 11),
                            // then transition to state 3 (`closestResourceObject`).
                            self.entities[idx].state = EntityState::Gather {
                                target: EntityId(0),
                                kind: rk,
                                last_pos: res_pos,
                            };
                            self.entities[idx].gather_phase = GatherPhase::MovingToLastPos;
                            self.entities[idx].villager_role = role_for_target(rk);
                            self.entities[idx].villager_action = VillagerAction::Walking;
                            self.start_move_to(idx, res_pos, None, 0.4);
                        } else {
                            self.stop_moving(idx);
                            self.entities[idx].state = EntityState::Idle;
                            self.entities[idx].villager_role = VillagerRole::Idle;
                            self.entities[idx].villager_action = VillagerAction::Idle;
                        }
                    }
                }
            }
            EntityState::Convert(target_id) => self.update_convert(idx, target_id, dt),
            EntityState::Heal(target_id) => self.update_heal(idx, target_id, dt),
            EntityState::Build(target_id) => {
                let Some(b_idx) = self.entity_index(target_id) else {
                    self.stop_moving(idx);
                    self.entities[idx].state = EntityState::Idle;
                    self.entities[idx].build_working = false;
                    self.entities[idx].villager_role = VillagerRole::Idle;
                    self.entities[idx].villager_action = VillagerAction::Idle;
                    return;
                };
                if self.entities[b_idx].is_dying() {
                    self.stop_moving(idx);
                    self.entities[idx].state = EntityState::Idle;
                    self.entities[idx].build_working = false;
                    self.entities[idx].villager_role = VillagerRole::Idle;
                    self.entities[idx].villager_action = VillagerAction::Idle;
                    return;
                }
                let bpos = self.entities[b_idx].pos;
                let bkind = self.entities[b_idx].kind;
                let brad = self.stats.get(bkind).radius;
                let pos = self.entities[idx].pos;
                let my_r = self.stats.get(kind).radius;

                let done_building = self.entities[b_idx].is_completed()
                    && self.entities[b_idx].hp >= self.entities[b_idx].max_hp;
                if done_building {
                    self.stop_moving(idx);
                    self.entities[idx].build_working = false;
                    if bkind == UnitKind::Farm {
                        self.entities[idx].state = EntityState::Gather {
                            target: target_id,
                            kind: UnitKind::Farm,
                            last_pos: bpos,
                        };
                        self.entities[idx].gather_phase = GatherPhase::Working;
                        self.entities[idx].villager_role = VillagerRole::Farmer;
                        self.entities[idx].villager_action = VillagerAction::Proceeding;
                    } else if let Some(next) = self.next_foundation(idx, bkind.is_wall()) {
                        // `UNIT_AI_ACTION_BUILD` request-task: the closest own foundation of
                        // the same group (wall / building) in sight, else of the other group.
                        let npos = self.entity(next).map_or(bpos, |b| b.pos);
                        let e = &mut self.entities[idx];
                        e.state = EntityState::Build(next);
                        e.build_working = false;
                        e.villager_action = VillagerAction::Walking;
                        self.start_move_to(idx, npos, Some(next), 0.4);
                    } else {
                        self.entities[idx].state = EntityState::Idle;
                        self.entities[idx].villager_role = VillagerRole::Idle;
                        self.entities[idx].villager_action = VillagerAction::Idle;
                    }
                    return;
                }

                if !self.entities[idx].build_working {
                    if box_gap(pos, my_r, bpos, brad) <= 0.4 {
                        self.stop_moving(idx);
                        self.entities[idx].build_working = true;
                    } else {
                        self.entities[idx].villager_role = VillagerRole::Builder;
                        self.entities[idx].villager_action = VillagerAction::Walking;
                        match self.step_move_to(idx, bpos, Some(target_id), 0.4) {
                            MoveOutcome::InProgress => return,
                            MoveOutcome::Arrived => {
                                self.stop_moving(idx);
                                self.entities[idx].build_working = true;
                            }
                            MoveOutcome::Failed => {
                                // Repair state 4: whatever the move result, work if
                                // `distance_to_object - 2.0 <= 0.4` (`tact_rep.cpp:229`).
                                let gap = box_gap(self.entities[idx].pos, my_r, bpos, brad);
                                self.stop_moving(idx);
                                if self.entities[b_idx].is_completed() && gap <= 2.4 {
                                    self.entities[idx].build_working = true;
                                } else {
                                    self.entities[idx].state = EntityState::Idle;
                                    self.entities[idx].villager_role = VillagerRole::Idle;
                                    self.entities[idx].villager_action = VillagerAction::Idle;
                                    return;
                                }
                            }
                        }
                    }
                }

                let tgt_ang = angle_between(self.entities[idx].pos, bpos);
                let e = &mut self.entities[idx];
                e.vel = Vec2::ZERO;
                e.move_speed = 0.0;
                e.facing_angle = move_angle_toward(e.facing_angle, tgt_ang, 18.0 * dt);
                e.villager_role = VillagerRole::Builder;
                e.villager_action = VillagerAction::Proceeding;
                let work_mult = self.stats_for(owner).work.build;
                let btime = self.stats_for(owner).get(bkind).build_time_sec.max(0.001);
                if self.entities[b_idx].build_progress < 1.0 {
                    let delta = (dt * work_mult) / btime;
                    let next_p = (self.entities[b_idx].build_progress + delta).min(1.0);
                    self.entities[b_idx].build_progress = next_p;
                    if next_p >= 1.0 {
                        self.on_building_completed(b_idx);
                    }
                    self.entities[b_idx].hp = (self.entities[b_idx].hp
                        + self.entities[b_idx].max_hp * delta)
                        .min(self.entities[b_idx].max_hp);
                    if next_p >= 1.0 && bkind == UnitKind::Farm {
                        self.entities[idx].build_working = false;
                        self.entities[idx].state = EntityState::Gather {
                            target: target_id,
                            kind: UnitKind::Farm,
                            last_pos: bpos,
                        };
                        self.entities[idx].gather_phase = GatherPhase::Working;
                        self.entities[idx].villager_role = VillagerRole::Farmer;
                        self.entities[idx].villager_action = VillagerAction::Proceeding;
                    }
                } else {
                    // TRIBE_Action_Repair state 7 → TRIBE_Building_Object::heal
                    // (`tact_rep.cpp:262`, `t_b_obj.cpp:215`): repair points become HP at
                    // `max_hp / build_pts`, paid at `cost × hp / (2 × max_hp)`; no money stops it.
                    let class = self.stats_for(owner).placement(bkind, 0).class;
                    let points = self.stats_for(owner).work.repair_rate(class) * dt;
                    let b_owner = self.entities[b_idx].owner;
                    let max_hp = self.entities[b_idx].max_hp;
                    let heal = (points * max_hp / btime).min(max_hp - self.entities[b_idx].hp);
                    let full = self.unit_cost(b_owner, bkind);
                    let frac = heal / (max_hp * 2.0);
                    let cost = Resources {
                        food: full.food * frac,
                        wood: full.wood * frac,
                        gold: full.gold * frac,
                        stone: full.stone * frac,
                    };
                    if self.player_mut(b_owner).resources.spend(cost) {
                        self.entities[b_idx].hp = (self.entities[b_idx].hp + heal).min(max_hp);
                    } else {
                        // Result 2: "cannot repair"; the repairman stops.
                        self.stop_moving(idx);
                        let e = &mut self.entities[idx];
                        e.state = EntityState::Idle;
                        e.build_working = false;
                        e.villager_role = VillagerRole::Idle;
                        e.villager_action = VillagerAction::Idle;
                    }
                }
            }
            EntityState::Dying => {}
        }
    }

    /// `object_group` of `owner`'s master `master` (-1 when unknown).
    fn master_class(&self, owner: PlayerId, master: i16) -> i16 {
        match self.tech.get(owner.0 as usize).and_then(|t| t.master(master)) {
            Some(m) => m.class,
            // No DAT: villager task masters are civilians, everything else is not.
            None => {
                if matches!(master, 83 | 118 | 119 | 120 | 121 | 122 | 123 | 124 | 156 | 251 | 259) {
                    4
                } else {
                    -1
                }
            }
        }
    }

    /// `area_effect_range` / `area_effect_level` of `owner`'s master `master`.
    fn master_area(&self, owner: PlayerId, master: i16) -> (f32, u8) {
        self.tech
            .get(owner.0 as usize)
            .and_then(|t| t.master(master))
            .filter(|m| m.unit_type >= 50)
            .map_or((0.0, 0), |m| (m.combat_ext.area_effect_range, m.combat_ext.area_effect_level))
    }

    /// `TRIBE_Combat_Object::area_attack` (`t_c_obj.cpp:895`): every object whose box is
    /// within `area_effect_range` of (x, y) and whose `area_effect_object_level` is at least
    /// the attacker's `area_effect_level` takes the attacker's weapons, friend or foe; the
    /// elephant and chariot lines (46, 40, 339, 345) spare their own player's objects.
    /// Each victim rolls `base_hit_chance`.
    fn area_attack(
        &mut self,
        owner: PlayerId,
        attacker: Option<EntityId>,
        master: i16,
        raw: f32,
        at: Vec2,
        ignore: Option<EntityId>,
    ) {
        let (r, level) = self.master_area(owner, master);
        if !(r > 0.0) {
            return;
        }
        let spares_own = matches!(master, 46 | 40 | 339 | 345);
        let r2 = r * r;
        let hits: Vec<EntityId> = self
            .entities
            .iter()
            .filter(|e| {
                Some(e.id) != ignore
                    && Some(e.id) != attacker
                    && e.is_alive_combat_target()
                    && !(spares_own && e.owner == owner)
            })
            .filter(|e| {
                let st = self.stats_for(e.owner).get(e.kind);
                if st.area_object_level < level {
                    return false;
                }
                let rad = st.radius;
                let dx = ((e.pos.x - at.x).abs() - rad).max(0.0);
                let dy = ((e.pos.y - at.y).abs() - rad).max(0.0);
                r2 > dx * dx + dy * dy
            })
            .map(|e| e.id)
            .collect();
        for id in hits {
            if self.hit_roll(owner, master) {
                self.apply_damage(id, attacker, raw, master);
                // `area_attack`: a victim killed by the blast loses what it held (food of
                // an animal), whoever the attacker.
                if let Some(i) = self.entity_index(id)
                    && self.entities[i].hp < 1.0
                {
                    self.entities[i].resource_left = 0.0;
                }
            }
        }
    }

    fn flush_combat(&mut self, damages: Vec<PendingDmg>, projectiles: Vec<PendingProj>) {
        for d in damages {
            // `TRIBE_Combat_Object::do_attack` (`t_c_obj.cpp:323`): a melee attacker with a
            // blast radius (war elephant, scythe chariot) also hits everything around.
            let owner = self.entity(d.attacker).map(|a| a.owner);
            let area = owner.map_or(0.0, |o| self.master_area(o, d.src_master).0);
            if area > 0.0
                && let Some(o) = owner
                && let Some(tp) = self.entity(d.target).map(|t| t.pos)
            {
                self.area_attack(o, Some(d.attacker), d.src_master, d.amount, tp, Some(d.target));
            }
            if owner.is_none_or(|o| self.hit_roll(o, d.src_master)) {
                self.apply_damage(d.target, Some(d.attacker), d.amount, d.src_master);
            }
        }
        for p in projectiles {
            self.launch_missile(p);
        }
    }

    /// Launcher and missile master data for `RGE_Combat_Object::attack`: the missile
    /// master, weapon offset, `max_range` and the missile's flight parameters.
    fn missile_spec(&self, owner: PlayerId, launcher: i16, kind: UnitKind) -> MissileSpec {
        let tech = self.tech.get(owner.0 as usize);
        let l = tech.and_then(|t| t.master(launcher)).filter(|m| m.unit_type >= 50);
        let m = l.and_then(|l| tech.and_then(|t| t.master(l.combat_ext.missile_id)));
        if let (Some(l), Some(m)) = (l, m) {
            let me = m.missile_ext.clone().unwrap_or_default();
            let (rx, ry) = l.collision_size;
            return MissileSpec {
                master: m.id,
                offset: l.combat_ext.weapon_offset,
                // `sqrt(rx² + ry²) + weapon_range - (-6)`.
                max_range: (rx * rx + ry * ry).sqrt() + l.max_range + 6.0,
                speed: m.speed,
                missile_type: me.missile_type,
                targetting_type: me.targetting_type,
                hit_info: me.missile_hit_info,
                ballistics_ratio: me.ballistics_ratio,
                radius: m.collision_size.0,
                radius_z: m.static_ext.radius_z,
                graphic: m.standing_graphic,
            };
        }
        // No DAT: the shipped arrow (9) / catapult stone (34) / spear (100) values.
        let st = self.stats_for(owner).get(kind);
        let (speed, ratio, radius, offset, master, targetting) = match kind {
            UnitKind::StoneThrower => {
                (2.7, 0.5, 0.01, (0.0, 0.16, 3.19), 34, 0)
            }
            UnitKind::WatchTower => (8.0, 0.05, 0.1, (0.0, 0.0, 3.0), 9, 0),
            UnitKind::Villager => (6.0, 0.1, 0.1, (0.0, 0.5, 2.0), 100, 1),
            _ => (8.0, 0.05, 0.1, (0.0, 0.5, 1.5), 9, 0),
        };
        MissileSpec {
            master,
            offset,
            max_range: st.radius * std::f32::consts::SQRT_2 + st.range + 6.0,
            speed,
            missile_type: 0,
            targetting_type: targetting,
            hit_info: 0,
            ballistics_ratio: ratio,
            radius,
            radius_z: 0.0,
            graphic: -1,
        }
    }

    /// `radius_z` of an object's master (its height for missile collisions).
    fn object_height(&self, e: &Entity) -> f32 {
        self.tech
            .get(e.owner.0 as usize)
            .and_then(|t| t.master(Self::master_id(e)))
            .map_or(if e.kind.is_building() { 2.0 } else { 1.5 }, |m| m.static_ext.radius_z)
    }

    /// `RGE_Combat_Object::attack` → `make_new_obj(missile_id)` at the rotated weapon
    /// offset, then `RGE_Action_Missile::set_state(3)`: aim (with lead for targetting
    /// type 1), lock the direction and set up the ballistic arc. New objects go to the
    /// head of the owner's list (`RGE_Object_List::add_node`), so the missile is not
    /// updated until the next step.
    fn launch_missile(&mut self, p: PendingProj) {
        let Some(a_idx) = self.entity_index(p.attacker) else {
            return;
        };
        let (a_pos, a_angle, a_kind) = {
            let a = &self.entities[a_idx];
            (a.pos, a.facing_angle, a.kind)
        };
        let spec = self.missile_spec(p.owner, p.src_master, a_kind);
        let (c, s) = (a_angle.cos(), a_angle.sin());
        let (ox, oy, oz) = spec.offset;
        let (w, h) = (self.map.width as f32, self.map.height as f32);
        let start = Vec2::new(
            (a_pos.x + c * oy - s * ox).clamp(0.0, w - 0.001),
            (a_pos.y + s * oy + c * ox).clamp(0.0, h - 0.001),
        );
        let z0 = oz;
        // `intercept`: a target object is aimed at its middle height.
        let target = p.target_id.and_then(|t| self.entity_index(t));
        let (tx, ty, tz) = match target {
            Some(ti) => {
                let t = &self.entities[ti];
                (t.pos.x, t.pos.y, self.object_height(t) * 0.5)
            }
            None => (p.target_pos.x, p.target_pos.y, 0.0),
        };
        let (mut dx, mut dy, dz) = (tx - start.x, ty - start.y, tz - z0);
        let mut d = (dx * dx + dy * dy + dz * dz).sqrt();
        if spec.targetting_type == 1
            && let Some(ti) = target
        {
            let t = &self.entities[ti];
            let dt = self.clock.dt.max(1e-6);
            let mut tspeed = t.pos.distance(t.prev_pos) / dt;
            if tspeed > 0.0 {
                // Stone throwers lead a fast target as if it moved at 1 tile/s.
                if matches!(p.src_master, 35 | 36 | 280) && tspeed > 1.0 {
                    tspeed = 1.0;
                }
                let tvx = t.facing_angle.cos() * tspeed;
                let tvy = t.facing_angle.sin() * tspeed;
                let closing = d - ((dx + tvx).powi(2) + (dy + tvy).powi(2) + dz * dz).sqrt() + spec.speed;
                if closing > spec.speed * 0.5 {
                    let adj = d / closing;
                    dx += tvx * adj;
                    dy += tvy * adj;
                    d = (dx * dx + dy * dy + dz * dz).sqrt();
                }
            }
        }
        let d_safe = if d > 0.0 { d } else { 1e-6 };
        let vel = match spec.missile_type {
            0 => [dx / d_safe, dy / d_safe, dz / d_safe],
            3 => [dx, dy, dz],
            _ => [0.0; 3],
        };
        let angle = if matches!(spec.missile_type, 0 | 3) { vel[1].atan2(vel[0]) } else { a_angle };
        let (bv, ba) = if spec.ballistics_ratio > 0.0 {
            let time = if spec.speed > 0.0 { d / spec.speed } else { 0.0 } * 0.5;
            let acc = -(d * spec.ballistics_ratio);
            let ba = if time > 0.0 { (acc + acc) / (time * time) } else { 0.0 };
            (-(time * ba), ba)
        } else {
            (0.0, 0.0)
        };
        let pid = self.next_proj_id;
        self.next_proj_id += 1;
        let seq = self.alloc_seq();
        self.projectiles.push(Projectile {
            id: pid,
            seq,
            owner: p.owner,
            attacker: Some(p.attacker),
            start,
            pos: start,
            prev_pos: start,
            z: z0,
            prev_z: z0,
            target_pos: Vec2::new(tx, ty),
            target_entity: p.target_id,
            damage: p.damage,
            src_master: p.src_master,
            missile_master: spec.master,
            speed: spec.speed,
            missile_type: spec.missile_type,
            hit_info: spec.hit_info,
            radius: spec.radius,
            radius_z: spec.radius_z,
            vel,
            ballistic_velocity: bv,
            ballistic_acceleration: ba,
            timer: 0.0,
            max_range: spec.max_range,
            angle,
            age: 0.0,
            dead: false,
            graphic: spec.graphic,
            slp_id: p.slp_id,
        });
    }

    fn effective_combat_params(
        &self,
        _owner: PlayerId,
        _kind: UnitKind,
        st: &crate::types::UnitStats,
    ) -> (f32, f32, f32) {
        // `st` is the owner's table, so civ effects are already in it.
        (st.range, st.reload_time, st.attack)
    }

    fn is_farm_claimed_by_other(&self, farm_id: EntityId, self_vil: EntityId) -> bool {
        self.entities.iter().any(|e| {
            e.id != self_vil
                && e.kind == UnitKind::Villager
                && !e.is_dying()
                && match e.state {
                    EntityState::Gather { target, .. } => target == farm_id,
                    EntityState::ReturnResource {
                        return_to: Some(rt),
                        ..
                    } => rt == farm_id,
                    _ => false,
                }
        })
    }

    fn find_nearest_unclaimed_farm(
        &self,
        owner: PlayerId,
        pos: Vec2,
        self_vil: EntityId,
    ) -> Option<EntityId> {
        let mut best: Option<(EntityId, f32)> = None;
        for e in &self.entities {
            if e.owner != owner
                || e.kind != UnitKind::Farm
                || !e.is_completed()
                || e.is_dying()
                || e.resource_left <= 0.0
            {
                continue;
            }
            if self.is_farm_claimed_by_other(e.id, self_vil) {
                continue;
            }
            let d = pos.distance(e.pos);
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((e.id, d));
            }
        }
        best.map(|(id, _)| id)
    }

    /// `RGE_Action_Missile::update` (state 4) for one missile within its owner's pass.
    /// Hits apply immediately.
    fn update_projectile(&mut self, i: usize) {
        let dt = self.clock.dt;
        if self.projectiles[i].dead {
            return;
        }
        // Gone or dying targets / launchers are dropped.
        let alive = |w: &World, id: Option<EntityId>| {
            id.filter(|&t| w.entity(t).is_some_and(|e| !e.is_dying() && !e.is_carcass && e.hp > 0.0))
        };
        let tgt = alive(self, self.projectiles[i].target_entity);
        let launcher = alive(self, self.projectiles[i].attacker);
        let (w, h) = (self.map.width as f32, self.map.height as f32);
        let pr = &mut self.projectiles[i];
        pr.target_entity = tgt;
        pr.attacker = launcher;
        pr.prev_pos = pr.pos;
        pr.prev_z = pr.z;
        pr.age += dt;
        let s = pr.speed * dt;
        // `set_state(1)`: the missile is done (it still finishes this update).
        let mut done = false;
        let (mut vx, mut vy, mut vz) = (0.0, 0.0, 0.0);
        if pr.missile_type == 0 {
            pr.timer += s;
            vx = pr.vel[0] * s;
            vy = pr.vel[1] * s;
            vz = pr.vel[2] * s;
            if pr.timer >= pr.max_range {
                done = true;
            }
        } else if pr.missile_type == 3 {
            (vx, vy, vz) = (pr.vel[0], pr.vel[1], pr.vel[2]);
        }
        if pr.ballistic_acceleration != 0.0 || pr.ballistic_velocity != 0.0 {
            let change = pr.ballistic_acceleration * dt;
            let avg = pr.ballistic_velocity + change * 0.5;
            pr.ballistic_velocity += change;
            vz += avg * dt;
        }
        // `RGE_Missile_Object::missile_move`: off the map it dies; `teleport` clamps and
        // keeps a flying object at least at ground height.
        let (nx, ny, nz) = (pr.pos.x + vx, pr.pos.y + vy, pr.z + vz);
        let mut removed = nx < 0.0 || nx >= w || ny < 0.0 || ny >= h;
        pr.pos = Vec2::new(nx.clamp(0.0, w - 0.001), ny.clamp(0.0, h - 0.001));
        let hit_ground = nz <= 0.0;
        pr.z = nz.max(0.0);
        let (at, hit_info, mtype, owner) = (pr.pos, pr.hit_info, pr.missile_type, pr.owner);
        // `source`: the launcher, or the missile itself once the launcher is gone.
        let (src, src_attacker) = match launcher {
            Some(l) => (pr.src_master, Some(l)),
            None => (pr.missile_master, None),
        };
        let dmg = pr.damage;
        match mtype {
            0..=2 => {
                for victim in self.missile_collisions(i, s) {
                    let v_owner = self.entities[victim].owner;
                    let v_id = self.entities[victim].id;
                    match hit_info {
                        0 => {
                            if Some(v_id) != tgt {
                                continue;
                            }
                            self.missile_do_attack(owner, src_attacker, src, dmg, v_id, at);
                        }
                        1 => {
                            if v_owner == owner || v_owner.is_gaia() {
                                continue;
                            }
                            self.missile_do_attack(owner, src_attacker, src, dmg, v_id, at);
                        }
                        _ => {
                            if launcher == Some(v_id) {
                                continue;
                            }
                            if v_owner != owner && !v_owner.is_gaia() {
                                self.missile_do_attack(owner, src_attacker, src, dmg, v_id, at);
                            } else {
                                self.area_attack(owner, src_attacker, src, dmg, at, None);
                            }
                        }
                    }
                    done = true;
                }
            }
            _ => {
                if let Some(t) = tgt {
                    self.missile_do_attack(owner, src_attacker, src, dmg, t, at);
                }
                done = true;
            }
        }
        if hit_ground && !done {
            self.area_attack(owner, src_attacker, src, dmg, at, None);
            done = true;
        }
        if done {
            removed = true;
        }
        self.projectiles[i].dead = removed;
    }

    /// `RGE_Missile_Object::make_object_collision_list`: objects on the tiles within 3 of
    /// the missile whose box, grown by the missile's box and the step length, contains
    /// the missile, and whose height range overlaps it. Tile order (row, then column).
    fn missile_collisions(&mut self, i: usize, delta: f32) -> Vec<usize> {
        let pr = &self.projectiles[i];
        let (r, rz, pos, z) = (pr.radius, pr.radius_z, pr.pos, pr.z);
        if r <= 0.0 {
            return Vec::new();
        }
        let (mw, mh) = (self.map.width as i32 - 1, self.map.height as i32 - 1);
        let (x0, y0) = (((pos.x - 3.0) as i32).max(0), ((pos.y - 3.0) as i32).max(0));
        let (x1, y1) = (((pos.x + 3.0) as i32).min(mw), ((pos.y + 3.0) as i32).min(mh));
        let mut buf = Vec::new();
        self.spatial.query_radius(pos, 5.0, &mut buf);
        let mut out: Vec<(i32, i32, u64, usize)> = Vec::new();
        for &oi in &buf {
            let o = &self.entities[oi];
            let (tx, ty) = (o.pos.x as i32, o.pos.y as i32);
            if tx < x0 || tx > x1 || ty < y0 || ty > y1 || o.is_dying() {
                continue;
            }
            let orad = self.stats.get(o.kind).radius;
            if orad <= 0.0 {
                continue;
            }
            let dz = -z;
            if dz < -(self.object_height(o) + 0.1) || dz > rz + 0.1 {
                continue;
            }
            let dx = (o.pos.x - pos.x).abs() - (orad + r + delta);
            let dy = (o.pos.y - pos.y).abs() - (orad + r + delta);
            if dx <= 0.0 && dy <= 0.0 {
                out.push((ty, tx, u64::MAX - o.seq, oi));
            }
        }
        out.sort_unstable();
        out.into_iter().map(|t| t.3).collect()
    }

    /// `source->do_attack(target, source, missile x, y, z)`: a blast weapon only does
    /// `area_attack` at the missile, anything else rolls `base_hit_chance` and damages.
    fn missile_do_attack(
        &mut self,
        owner: PlayerId,
        attacker: Option<EntityId>,
        src: i16,
        dmg: f32,
        target: EntityId,
        at: Vec2,
    ) {
        if self.master_area(owner, src).0 > 0.0 {
            self.area_attack(owner, attacker, src, dmg, at, None);
        } else if self.hit_roll(owner, src) {
            self.apply_damage(target, attacker, dmg, src);
        }
    }

    /// `RGE_Action_Attack::ready_to_attack`: a player's unit (not a building or wall) on a
    /// tile the attacker's player has not explored, or has explored but does not see while
    /// its master's `fog_flag` is 0, cannot be attacked (`set_state(13)`: the action fails).
    /// Gaia attackers (lions, elephants) are taken to see everything.
    fn attack_target_hidden(&self, owner: PlayerId, t_idx: usize) -> bool {
        let t = &self.entities[t_idx];
        if owner.is_gaia() || t.owner.is_gaia() || t.kind.is_building() {
            return false;
        }
        if self.config.reveal_mode == RevealMode::AllVisible {
            return false;
        }
        match self.fog.state_at(owner, t.pos.x as i32, t.pos.y as i32) {
            FogState::Visible => false,
            FogState::Unexplored => true,
            FogState::Explored => self
                .tech
                .get(t.owner.0 as usize)
                .and_then(|tt| tt.master(Self::master_id(t)))
                .is_none_or(|m| m.static_ext.fog_flag == 0),
        }
    }

    /// `TRIBE_Combat_Object::calc_attack_modifier`: a missile unit higher than its target
    /// (`higher_than_target`: `world_z` above; the cliff line test needs cliff objects,
    /// which the simulation has none of) does 1.5×; a melee unit lower than its target
    /// 0.6666×. Without a live attacker (the missile itself: `RGE_Combat_Object`) 1.
    fn attack_modifier(&self, attacker: Option<EntityId>, src_master: i16, t_idx: usize) -> f32 {
        let Some(a) = attacker.and_then(|id| self.entity(id)).filter(|a| !a.is_dying()) else {
            return 1.0;
        };
        let missile = self
            .tech
            .get(a.owner.0 as usize)
            .and_then(|t| t.master(src_master))
            .is_some_and(|m| m.combat_ext.missile_id >= 0);
        let za = self.map.object_z(a.pos);
        let zt = self.map.object_z(self.entities[t_idx].pos);
        if missile {
            if za > zt {
                return 1.5;
            }
        } else if za < zt {
            return 0.6666;
        }
        1.0
    }

    /// `RGE_Combat_Object::calculateDamage`: for each weapon `(class, value)` of the
    /// attacker, `(value - armor of that class, or base_armor) * terrain * modifier`, keeping
    /// positive parts. `terrain` is the target's `defense_terrain_bonus` table at its tile
    /// (`world->terrains[bonus][terrain_type]`), `modifier` `calc_attack_modifier`.
    /// `None` without DAT masters.
    fn calc_damage(&self, src_owner: PlayerId, src_master: i16, t_idx: usize, attacker: Option<EntityId>) -> Option<f32> {
        let at = self.tech.get(src_owner.0 as usize)?.master(src_master)?;
        let t = &self.entities[t_idx];
        let tt = self.tech.get(t.owner.0 as usize)?.master(Self::master_id(t))?;
        let bonus = tt.combat_ext.defense_terrain_bonus;
        let mult = if bonus >= 0 {
            let ter = self.map.dat_terrain_at(t.pos.x as i32, t.pos.y as i32) as usize;
            self.terrain_tables.get(bonus as usize).and_then(|tb| tb.get(ter)).copied().unwrap_or(1.0)
        } else {
            1.0
        };
        let modifier = self.attack_modifier(attacker, src_master, t_idx);
        let base = tt.combat_ext.base_armor as i32;
        let mut total = 0.0f32;
        for &(class, value) in &at.attacks {
            let mut armor = base;
            for a in &tt.armors {
                if a.0 == class {
                    armor = a.1 as i32;
                }
            }
            let d = (value as f32 - armor as f32) * mult * modifier;
            if d > 0.0 {
                total += d;
            }
        }
        Some(total)
    }

    fn apply_damage(
        &mut self,
        target_id: EntityId,
        attacker_id: Option<EntityId>,
        raw_damage: f32,
        src_master: i16,
    ) {
        let Some(t_idx) = self.entity_index(target_id) else {
            return;
        };
        if !self.entities[t_idx].is_alive_combat_target() {
            return;
        }
        let tk = self.entities[t_idx].kind;
        let t_owner = self.entities[t_idx].owner;
        let src_owner = attacker_id
            .and_then(|a| self.entity(a))
            .map(|a| a.owner);
        let dmg = src_owner
            .and_then(|o| self.calc_damage(o, src_master, t_idx, attacker_id))
            .unwrap_or_else(|| raw_damage - self.stats_for(t_owner).get(tk).armor)
            // `TRIBE_Combat_Object::damage`: every hit takes at least 1 HP.
            .max(1.0);
        let _ = t_owner;
        let hp_before = self.entities[t_idx].hp;
        self.entities[t_idx].hp -= dmg;
        self.entities[t_idx].hit_flash = 1.0;
        self.record_damage(t_idx, src_owner, dmg.min(hp_before), self.entities[t_idx].hp <= 0.0);

        if self.entities[t_idx].hp <= 0.0 {
            self.entities[t_idx].hp = 0.0;
            if tk.is_wildlife() {
                // `TRIBE_Combat_Object::damage` → `produceWhenKilledBy`: a hunted animal
                // (group 9) or predator (10) keeps its food only when a civilian (group 4,
                // villager / hunter) kills it; any other killer leaves an empty carcass.
                let variant = self.entities[t_idx].variant;
                let t_class = self.stats_for(t_owner).placement(tk, variant).class;
                let k_class = src_owner.map_or(-1, |o| self.master_class(o, src_master));
                if matches!(t_class, 9 | 10) && k_class != 4 {
                    self.entities[t_idx].resource_left = 0.0;
                }
                self.entities[t_idx].is_carcass = true;
                self.entities[t_idx].is_skeleton_corpse = false;
                self.entities[t_idx].death_timer = 0.0;
                self.entities[t_idx].wildlife_aggro = None;
                self.entities[t_idx].attack_engaged = false;
                self.entities[t_idx].state = EntityState::Idle;
                self.stop_moving(t_idx);
            } else {
                self.mark_entity_dying(t_idx, 0.0, false);
            }
        } else if let Some(atk_id) = attacker_id
            && self.has_unit_ai(t_idx)
        {
            // `RGE_Combat_Object::damage` → `notify(UNIT_AI_NOTIFY_ATTACKED)`: the reaction
            // happens when the victim's unit AI next runs.
            self.entities[t_idx].notify.push(Notify::Attacked { attacker: atk_id });
        }
    }

    /// RL bookkeeping for one hit (see [`PlayerStats`]). Called from `apply_damage` only.
    fn record_damage(&mut self, t_idx: usize, src: Option<PlayerId>, dealt: f32, killed: bool) {
        let t = &self.entities[t_idx];
        let (t_owner, kind) = (t.owner, t.kind);
        let value = if killed {
            let c = self.unit_cost(t_owner, kind);
            c.food + c.wood + c.gold + c.stone
        } else {
            0.0
        };
        let hostile_src = src.filter(|&o| !o.is_gaia() && !t_owner.is_gaia() && self.is_hostile(o, t_owner));
        if !t_owner.is_gaia()
            && let Some(p) = self.players.get_mut(t_owner.0 as usize)
        {
            p.stats.damage_taken += dealt;
            if killed {
                if kind.is_building() {
                    p.stats.buildings_lost += 1;
                } else {
                    p.stats.units_lost += 1;
                    if kind == UnitKind::Villager {
                        p.stats.villagers_lost += 1;
                    }
                }
                p.stats.loss_value += value;
            }
        }
        if let Some(o) = hostile_src
            && let Some(p) = self.players.get_mut(o.0 as usize)
        {
            p.stats.damage_dealt += dealt;
            if killed {
                if kind.is_building() {
                    p.stats.buildings_destroyed += 1;
                } else {
                    p.stats.units_killed += 1;
                    if kind == UnitKind::Villager {
                        p.stats.villagers_killed += 1;
                    }
                }
                p.stats.kill_value += value;
            }
        }
    }

    /// Wildlife `processNotify(ATTACKED)` (elephant, lion, gazelle).
    fn ai_on_attacked(&mut self, t_idx: usize, atk_id: EntityId, herd_buf: &mut Vec<usize>) {
        let tk = self.entities[t_idx].kind;
        if tk == UnitKind::Elephant || tk == UnitKind::Lion {
            // Elephant lures onto whichever unit hit it!
            let atk_pos = self.entity(atk_id).map_or(self.entities[t_idx].pos, |a| a.pos);
            self.entities[t_idx].wildlife_aggro = Some(atk_id);
            self.entities[t_idx].aggro_timer = 14.0;
            self.entities[t_idx].attack_engaged = false;
            self.entities[t_idx].state = EntityState::AttackUnit(atk_id);
            self.start_move_to(t_idx, atk_pos, Some(atk_id), 0.4);
        } else if tk == UnitKind::Gazelle {
            if let Some(a_idx) = self.entity_index(atk_id) {
                let v_pos = self.entities[t_idx].pos;
                let atk_pos = self.entities[a_idx].pos;
                let max_spd = self.stats.get(UnitKind::Gazelle).speed;
                let flee_goal = self.evasive_flee_goal(
                    v_pos,
                    v_pos - atk_pos,
                    max_spd * 4.0,
                    self.ai_seed_for(t_idx) as i32,
                );
                self.entities[t_idx].state = EntityState::Move(flee_goal);
                self.entities[t_idx].flee_cooldown = 2.2;
                self.start_move_to(t_idx, flee_goal, None, 0.4);

                // Herd panic: nearby idle Gazelles within 3.5 tiles bolt together
                self.spatial.query_radius(v_pos, 3.5, herd_buf);
                let herd = std::mem::take(herd_buf);
                for &oi in &herd {
                    if oi == t_idx {
                        continue;
                    }
                    let (is_idle_gaz, g_pos) = {
                        let o = &self.entities[oi];
                        (
                            o.kind == UnitKind::Gazelle
                                && o.is_alive_combat_target()
                                && o.flee_cooldown <= 0.0,
                            o.pos,
                        )
                    };
                    if is_idle_gaz && g_pos.distance(v_pos) <= 3.5 {
                        let g_goal = self.evasive_flee_goal(
                            g_pos,
                            g_pos - atk_pos,
                            max_spd * 3.5,
                            self.ai_seed_for(oi) as i32,
                        );
                        self.entities[oi].state = EntityState::Move(g_goal);
                        self.entities[oi].flee_cooldown = 1.8;
                        self.start_move_to(oi, g_goal, None, 0.4);
                    }
                }
                *herd_buf = herd;
            }
        }
    }

    // ---------------------------------------------------------------- ObstructionMap maintenance

    fn add_entity_to_obstruction(&mut self, idx: usize) {
        let e = &self.entities[idx];
        if e.in_obstruction_map || e.is_dying() {
            return;
        }
        let st = self.stats.get(e.kind);
        if st.radius_z <= 0.0 {
            return;
        }
        let b = ObstructionMap::subtile_box(e.pos, st.radius);
        self.path_sys.obstruction.add_box(b);
        let e = &mut self.entities[idx];
        e.in_obstruction_map = true;
        e.ob_box = b;
    }

    fn remove_entity_from_obstruction(&mut self, idx: usize) {
        if !self.entities[idx].in_obstruction_map {
            return;
        }
        let b = self.entities[idx].ob_box;
        self.path_sys.obstruction.remove_box(b);
        self.entities[idx].in_obstruction_map = false;
    }

    fn register_static_tiles(
        &mut self,
        kind: UnitKind,
        pos: Vec2,
        building_tile: (i32, i32),
        present: bool,
    ) {
        if kind.is_mobile() || self.stats.get(kind).radius_z <= 0.0 {
            return;
        }
        if kind.is_building() {
            let fp = kind.footprint();
            for dy in 0..fp.1 {
                for dx in 0..fp.0 {
                    let tx = building_tile.0 + dx;
                    let ty = building_tile.1 + dy;
                    if present {
                        self.path_sys.obstruction.add_static_tile(tx, ty);
                    } else {
                        self.path_sys.obstruction.remove_static_tile(tx, ty);
                    }
                }
            }
        } else {
            // Ruins cover 3x3 tiles (radius 1.5); other static objects one tile.
            let r = if kind == UnitKind::Ruins { 1 } else { 0 };
            let tx = pos.x.floor() as i32;
            let ty = pos.y.floor() as i32;
            for y in ty - r..=ty + r {
                for x in tx - r..=tx + r {
                    if present {
                        self.path_sys.obstruction.add_static_tile(x, y);
                    } else {
                        self.path_sys.obstruction.remove_static_tile(x, y);
                    }
                }
            }
        }
    }

    fn teleport_entity(&mut self, idx: usize, new_pos: Vec2) {
        let was_in = self.entities[idx].in_obstruction_map;
        if was_in {
            self.remove_entity_from_obstruction(idx);
        }
        self.entities[idx].pos = new_pos;
        if was_in {
            self.add_entity_to_obstruction(idx);
        }
    }

    fn mark_entity_dying(&mut self, idx: usize, death_timer: f32, is_skeleton: bool) {
        self.pop_dirty = true;
        let already_dying = self.entities[idx].is_dying();
        let kind = self.entities[idx].kind;
        let pos = self.entities[idx].pos;
        let building_tile = self.entities[idx].building_tile;
        self.remove_entity_from_obstruction(idx);
        if !already_dying && !kind.is_mobile() {
            self.register_static_tiles(kind, pos, building_tile, false);
            if kind.is_building() {
                self.map
                    .set_building_footprint(building_tile, kind.footprint(), kind, false);
            } else if kind.is_gaia_resource() {
                self.map
                    .set_blocked(pos.x.floor() as i32, pos.y.floor() as i32, false);
            }
        }
        self.stop_moving(idx);
        let e = &mut self.entities[idx];
        e.state = EntityState::Dying;
        e.death_timer = death_timer;
        e.is_carcass = false;
        e.is_skeleton_corpse = is_skeleton;
        e.attack_engaged = false;
        e.build_working = false;
    }

    #[inline]
    fn effective_move_speed(&self, idx: usize) -> f32 {
        let e = &self.entities[idx];
        let kind = e.kind;
        let owner = e.owner;
        let mut speed = self.stats_for(owner).get(kind).speed;
        if !owner.is_gaia() {
            // Civ speed effects are already in the owner's table.
        } else if kind == UnitKind::Gazelle && e.flee_cooldown > 0.0 {
            speed *= 1.45;
        } else if kind == UnitKind::Lion && e.wildlife_aggro.is_some() {
            speed *= 1.20;
        }
        speed
    }

    // ---------------------------------------------------------------- Genie Movement (move_obj.cpp / act_move.cpp)

    fn stop_moving(&mut self, idx: usize) {
        let e = &mut self.entities[idx];
        e.move_speed = 0.0;
        e.vel = Vec2::ZERO;
        e.move_phase = MovePhase::Inactive;
        e.waiting_to_move = false;
        e.pathing_group.clear();
        e.path.clear();
        e.collision_avoidance_dist = 0.0;
    }

    fn start_move_to(
        &mut self,
        idx: usize,
        goal: Vec2,
        target_id: Option<EntityId>,
        action_range: f32,
    ) {
        let eff_range = if action_range <= 0.0 { 0.4 } else { action_range };
        let target_rad = target_id
            .and_then(|tid| self.entity_index(tid))
            .filter(|&ti| !self.entities[ti].is_dying())
            .map_or(0.0, |ti| self.stats.get(self.entities[ti].kind).radius);
        let e = &mut self.entities[idx];
        e.move_phase = MovePhase::Planning;
        e.move_goal = goal;
        e.move_target_id = target_id;
        e.move_target_radius = target_rad;
        e.move_action_range = eff_range;
        e.path.clear();
        e.closest_dist_to_wp = 100_000.0;
        e.collision_avoidance_dist = 0.0;
    }

    /// `RGE_Moving_Object::waitingToMove` (`move_obj.cpp:1934-1941`).
    fn is_waiting_to_move_for_group(&self, idx: usize) -> bool {
        let e = &self.entities[idx];
        let actively_working = match e.state {
            EntityState::Gather { .. } => {
                matches!(e.gather_phase, GatherPhase::Turning | GatherPhase::Working)
            }
            EntityState::Build(_) => e.build_working,
            EntityState::AttackUnit(_) | EntityState::AttackGround { .. } => e.attack_engaged,
            _ => false,
        };
        if actively_working {
            return false;
        }
        e.waiting_to_move
    }

    fn run_find_tile_path(
        &mut self,
        idx: usize,
        goal_tile: (i32, i32),
        action_range: f32,
        target_id: Option<EntityId>,
        copy_path: bool,
    ) -> bool {
        let e_pos = self.entities[idx].pos;
        let e_kind = self.entities[idx].kind;
        let e_owner = self.entities[idx].owner;
        let e_radius = self.stats.get(e_kind).radius;
        let continue_counter = self.entities[idx].continue_counter;
        let is_gaia = e_owner.is_gaia();
        let is_computer = !is_gaia && !self.player(e_owner).is_human;

        let was_in_ob = self.entities[idx].in_obstruction_map;
        if was_in_ob {
            self.remove_entity_from_obstruction(idx);
        }

        let mut removed_group: Vec<usize> = Vec::new();
        if continue_counter >= 10 && !self.entities[idx].pathing_group.is_empty() {
            let group_ids: Vec<EntityId> = self.entities[idx].pathing_group.clone();
            for gid in group_ids {
                if let Some(o_idx) = self.entity_index(gid)
                    && o_idx != idx
                {
                    let can_share = self.is_waiting_to_move_for_group(o_idx)
                        || self.entities[o_idx].move_speed != 0.0
                        || self.entities[o_idx].collision_avoidance_dist > 0.0;
                    if can_share && self.entities[o_idx].in_obstruction_map {
                        self.remove_entity_from_obstruction(o_idx);
                        removed_group.push(o_idx);
                    }
                }
            }
        }

        let target_box = target_id
            .and_then(|tid| self.entity_index(tid))
            .filter(|&ti| {
                !self.entities[ti].is_dying()
                    && self.stats.get(self.entities[ti].kind).radius_z > 0.0
            })
            .map(|ti| {
                let t = &self.entities[ti];
                let r = self.stats.get(t.kind).radius;
                [
                    ((t.pos.x - r) * 4.0) as i32,
                    ((t.pos.y - r) * 4.0) as i32,
                    ((t.pos.x + r) * 4.0) as i32,
                    ((t.pos.y + r) * 4.0) as i32,
                ]
            });

        let params = TilePathParams {
            start_pos: e_pos,
            goal_tile,
            radius: e_radius,
            action_range,
            target_box,
            is_gaia,
            is_computer,
            copy_path,
            check_collisions: true,
            iteration_cap_override: None,
        };
        let mut tmp_path = Vec::new();
        let found = self
            .path_sys
            .find_tile_path(&self.map, &params, &mut tmp_path);

        for o_idx in removed_group {
            self.add_entity_to_obstruction(o_idx);
        }
        if was_in_ob {
            self.add_entity_to_obstruction(idx);
        }

        if copy_path {
            self.entities[idx].path = VecDeque::from(tmp_path);
        }
        found
    }

    fn passable_for(&mut self, idx: usize, new_x: f32, new_y: f32, check_terrain: bool) -> bool {
        let radius = self.stats.get(self.entities[idx].kind).radius;
        let was_in_ob = self.entities[idx].in_obstruction_map;
        if was_in_ob {
            self.remove_entity_from_obstruction(idx);
        }
        let ok = self
            .path_sys
            .passable(&self.map, new_x, new_y, radius, check_terrain);
        if was_in_ob {
            self.add_entity_to_obstruction(idx);
        }
        ok
    }

    /// `RGE_Moving_Object::findPath` (`move_obj.cpp:557-649`).
    /// Returns `true` when pathing succeeded (transition to `MovePhase::Moving`),
    /// or `false` when throttled or snapping to tile center (`WaitingOnPathingCap`).
    fn find_path_for_entity(&mut self, idx: usize) -> bool {
        let owner = self.entities[idx].owner;
        let kind = self.entities[idx].kind;
        let st = self.stats.get(kind);
        let goal = self.entities[idx].move_goal;
        if st.radius_z <= 0.0 {
            let e = &mut self.entities[idx];
            e.waiting_to_move = false;
            e.pathing_group.clear();
            e.path.clear();
            e.path.push_back(goal);
            e.closest_dist_to_wp = 100_000.0;
            return true;
        }

        let wait_delays = self.entities[idx].number_wait_delays;
        let pidx = (owner.0 as usize).min(self.players.len() - 1);
        if !self.players[pidx].available_pathing_attempts(wait_delays) {
            self.entities[idx].number_wait_delays += 1;
            return false;
        }
        self.players[pidx].pathing_attempts += 1;
        let is_human = self.players[pidx].is_human;

        let e = &mut self.entities[idx];
        e.number_wait_delays = 0;
        e.waiting_to_move = false;
        e.continue_counter = if is_human { 26 } else { 16 };
        e.closest_dist_to_wp = 100_000.0;
        let action_range = e.move_action_range;
        let target_id = e.move_target_id;
        let goal_tile = (goal.x.floor() as i32, goal.y.floor() as i32);

        let found = self.run_find_tile_path(idx, goal_tile, action_range, target_id, true);

        if !found && self.entities[idx].path.is_empty() {
            let pos = self.entities[idx].pos;
            let cx = pos.x.floor() + 0.5;
            let cy = pos.y.floor() + 0.5;
            if self.passable_for(idx, cx, cy, true)
                && (((pos.x - pos.x.floor()) - 0.5).abs() > 1e-5
                    || ((pos.y - pos.y.floor()) - 0.5).abs() > 1e-5)
            {
                self.teleport_entity(idx, Vec2::new(cx, cy));
                return false;
            }
        }
        true
    }

    /// `RGE_Moving_Object::doMove` (`move_obj.cpp:651-1067`).
    fn do_move(&mut self, idx: usize) -> MoveOutcome {
        self.entities[idx].waiting_to_move = false;
        let pos = self.entities[idx].pos;
        let goal = self.entities[idx].move_goal;
        let target_r = self.entities[idx].move_target_radius;
        let action_range = self.entities[idx].move_action_range;
        let my_r = self.stats.get(self.entities[idx].kind).radius;

        let dist_to_goal = box_gap(pos, my_r, goal, target_r);
        if action_range > 0.0 && dist_to_goal <= action_range {
            self.stop_moving(idx);
            return MoveOutcome::Arrived;
        }

        if dist_to_goal < 0.5 {
            let trivial_dist = self.entities[idx]
                .path
                .front()
                .map_or(dist_to_goal, |&wp| pos.distance(wp));
            if trivial_dist == 0.0 {
                self.stop_moving(idx);
                return MoveOutcome::Arrived;
            }
            let trivial = self.do_trivial_move(idx, goal.x, goal.y);
            match trivial {
                5 | 2 | 3 | 4 => {
                    self.stop_moving(idx);
                    return MoveOutcome::Arrived;
                }
                1 | 6 => {
                    self.entities[idx].move_speed = 0.0;
                    self.entities[idx].vel = Vec2::ZERO;
                    return MoveOutcome::InProgress;
                }
                _ => return MoveOutcome::InProgress,
            }
        }

        let radius_dist = my_r * std::f32::consts::SQRT_2;
        if let Some(wp) = self.entities[idx].path.front().copied()
            && pos.distance(wp) < 1e-5
        {
            if self.passable_for(idx, wp.x, wp.y, true) {
                self.teleport_entity(idx, wp);
            }
            self.entities[idx].path.pop_front();
            self.entities[idx].closest_dist_to_wp = 100_000.0;
        }

        if self.entities[idx].path.is_empty() {
            self.stop_moving(idx);
            return if dist_to_goal <= radius_dist + action_range {
                MoveOutcome::Arrived
            } else {
                MoveOutcome::Failed
            };
        }

        let wp = self.entities[idx].path[0];
        let trivial = self.do_trivial_move(idx, wp.x, wp.y);
        match trivial {
            5 => {
                self.stop_moving(idx);
                MoveOutcome::Arrived
            }
            0 => MoveOutcome::InProgress,
            1 => {
                self.entities[idx].move_speed = 0.0;
                self.entities[idx].vel = Vec2::ZERO;
                MoveOutcome::InProgress
            }
            2 => {
                self.entities[idx].path.pop_front();
                self.entities[idx].closest_dist_to_wp = 100_000.0;
                if !self.entities[idx].path.is_empty() {
                    return MoveOutcome::InProgress;
                }
                let cur_pos = self.entities[idx].pos;
                let cur_dist = box_gap(cur_pos, my_r, goal, target_r);
                self.stop_moving(idx);
                if cur_dist <= radius_dist + action_range {
                    MoveOutcome::Arrived
                } else {
                    MoveOutcome::Failed
                }
            }
            _ => {
                self.stop_moving(idx);
                MoveOutcome::Failed
            }
        }
    }

    /// `RGE_Moving_Object::doTrivialMove` (`move_obj.cpp:1069-1406`).
    fn do_trivial_move(&mut self, idx: usize, wp_x: f32, wp_y: f32) -> i32 {
        let already_moving = self.entities[idx].move_speed != 0.0;
        if !already_moving {
            self.entities[idx].move_speed = self.effective_move_speed(idx);
        }
        let dt = self.clock.dt;
        let dist_to_cover = dt * self.entities[idx].move_speed;

        if self.entities[idx].collision_avoidance_dist > 0.0 {
            self.entities[idx].collision_avoidance_dist -= dist_to_cover;
            if self.entities[idx].collision_avoidance_dist > 0.0 {
                self.entities[idx].move_speed = 0.0;
                self.entities[idx].vel = Vec2::ZERO;
                return 0;
            }
            self.entities[idx].collision_avoidance_dist = -1.0;
        }

        let owner = self.entities[idx].owner;
        let kind = self.entities[idx].kind;
        let turn_speed = self.stats_for(owner).get(kind).turn_speed;
        let radius_z = self.stats_for(owner).get(kind).radius_z;
        let my_r = self.stats_for(owner).get(kind).radius;

        if turn_speed > 0.0 {
            if self.entities[idx].turn_timer >= 0.0 {
                self.entities[idx].turn_timer -= dt;
            } else {
                self.entities[idx].turn_timer = 0.0;
            }
        }

        let number_facets = 8;
        let pos = self.entities[idx].pos;
        let (dx, dy) = if already_moving {
            (wp_x - pos.x, wp_y - pos.y)
        } else {
            (
                wp_x - (pos.x.floor() + 0.5),
                wp_y - (pos.y.floor() + 0.5),
            )
        };

        let mut angle = self.entities[idx].facing_angle;
        let mut turn_timer = self.entities[idx].turn_timer;
        let new_angle = bound_angle(dy.atan2(dx), -1);
        let mut angle_delta = new_angle - angle;
        while angle_delta < -std::f32::consts::PI {
            angle_delta += std::f32::consts::TAU;
        }
        while angle_delta > std::f32::consts::PI {
            angle_delta -= std::f32::consts::TAU;
        }
        let mut facet_delta = angle_delta * (number_facets as f32) / std::f32::consts::TAU;
        angle = bound_angle(angle, number_facets);
        let mut guard = 0;
        while turn_timer <= 0.0 && (facet_delta > 0.8 || facet_delta < -0.8) && guard < 16 {
            turn_timer += turn_speed;
            if angle_delta >= 0.0 {
                facet_delta -= 1.0;
                angle += std::f32::consts::TAU / (number_facets as f32);
            } else {
                facet_delta += 1.0;
                angle -= std::f32::consts::TAU / (number_facets as f32);
            }
            guard += 1;
        }
        angle = bound_angle(angle, number_facets);
        self.entities[idx].turn_timer = turn_timer;
        self.entities[idx].facing_angle = angle;
        self.entities[idx].facet = facet_from_angle(angle, number_facets);

        let mut vx = angle.cos() * dist_to_cover;
        let mut vy = angle.sin() * dist_to_cover;
        let mut new_x = pos.x + vx;
        let mut new_y = pos.y + vy;

        let blocked = if radius_z > 0.0 {
            !self.passable_for(idx, new_x, new_y, true)
        } else {
            false
        };

        if blocked {
            if self.entities[idx].collision_avoidance_dist == 0.0 {
                let spd = self.entities[idx].move_speed;
                let r = (self.rand.rand() % 6) as f32 * 0.1;
                self.entities[idx].collision_avoidance_dist =
                    if spd > 0.0 { r + 0.5 / spd } else { r + 0.5 };
                self.entities[idx].move_speed = 0.0;
                self.entities[idx].vel = Vec2::ZERO;
                return 0;
            }

            self.entities[idx].collision_avoidance_dist = 0.0;
            let cx = pos.x.floor() + 0.5;
            let cy = pos.y.floor() + 0.5;
            if self.passable_for(idx, cx, cy, true) {
                self.teleport_entity(idx, Vec2::new(cx, cy));
            }

            let cur_pos = self.entities[idx].pos;
            if let Some(tid) = self.entities[idx].move_target_id
                && let Some(ti) = self.entity_index(tid)
                && !self.entities[ti].is_dying()
            {
                let tpos = self.entities[ti].pos;
                let action_range = self.entities[idx].move_action_range;
                let radius_diag = my_r * std::f32::consts::SQRT_2;
                if cur_pos.distance(tpos) < radius_diag + action_range + 0.3 {
                    return 5;
                }
            }

            if !self.passable_for(idx, wp_x, wp_y, true) {
                return 2;
            }

            self.entities[idx].continue_counter -= 1;
            if self.entities[idx].continue_counter < 1 {
                return 4;
            }

            let pidx = (owner.0 as usize).min(self.players.len() - 1);
            let wait_delays = self.entities[idx].number_wait_delays;
            if !self.players[pidx].available_pathing_attempts(wait_delays) {
                self.entities[idx].number_wait_delays += 1;
                return 1;
            }
            self.players[pidx].pathing_attempts += 1;
            self.entities[idx].number_wait_delays = 0;

            let goal = self.entities[idx].move_goal;
            let action_range = self.entities[idx].move_action_range;
            let target_id = self.entities[idx].move_target_id;
            let goal_tile = (goal.x.floor() as i32, goal.y.floor() as i32);
            let found = self.run_find_tile_path(idx, goal_tile, action_range, target_id, true);

            if !found && self.entities[idx].path.is_empty() {
                let cx = cur_pos.x.floor() + 0.5;
                let cy = cur_pos.y.floor() + 0.5;
                if self.passable_for(idx, cx, cy, true) {
                    if ((cur_pos.x - cur_pos.x.floor()) - 0.5).abs() < 1e-5
                        && ((cur_pos.y - cur_pos.y.floor()) - 0.5).abs() < 1e-5
                    {
                        return 4;
                    }
                    self.teleport_entity(idx, Vec2::new(cx, cy));
                }
            }

            if self.entities[idx].path.is_empty() {
                return 4;
            }
            self.entities[idx].closest_dist_to_wp = 100_000.0;
            let new_wp = self.entities[idx].path[0];
            let now_pos = self.entities[idx].pos;
            let (ndx, ndy) = if already_moving {
                (new_wp.x - now_pos.x, new_wp.y - now_pos.y)
            } else {
                (
                    new_wp.x - (now_pos.x.floor() + 0.5),
                    new_wp.y - (now_pos.y.floor() + 0.5),
                )
            };

            let mut r_angle = self.entities[idx].facing_angle;
            let mut r_turn = self.entities[idx].turn_timer;
            if r_turn > 0.0 {
                self.entities[idx].move_speed = 0.0;
                self.entities[idx].vel = Vec2::ZERO;
                return 0;
            }
            let r_new_ang = bound_angle(ndy.atan2(ndx), -1);
            let mut r_delta = r_new_ang - r_angle;
            while r_delta < -std::f32::consts::PI {
                r_delta += std::f32::consts::TAU;
            }
            while r_delta > std::f32::consts::PI {
                r_delta -= std::f32::consts::TAU;
            }
            let mut r_facet_delta = r_delta * (number_facets as f32) / std::f32::consts::TAU;
            let mut r_guard = 0;
            while (r_facet_delta > 0.9 || r_facet_delta < -0.9) && r_guard < 16 {
                r_turn += turn_speed;
                if r_delta >= 0.0 {
                    r_facet_delta -= 1.0;
                    r_angle += std::f32::consts::TAU / (number_facets as f32);
                } else {
                    r_facet_delta += 1.0;
                    r_angle -= std::f32::consts::TAU / (number_facets as f32);
                }
                r_guard += 1;
                if r_turn > 0.0 {
                    break;
                }
            }
            r_angle = bound_angle(r_angle, number_facets);
            self.entities[idx].turn_timer = r_turn;
            self.entities[idx].facing_angle = r_angle;
            self.entities[idx].facet = facet_from_angle(r_angle, number_facets);

            vx = r_angle.cos() * dist_to_cover;
            vy = r_angle.sin() * dist_to_cover;
            new_x = now_pos.x + vx;
            new_y = now_pos.y + vy;

            if !self.passable_for(idx, new_x, new_y, true) {
                let is_computer = !owner.is_gaia() && !self.players[pidx].is_human;
                if is_computer {
                    return 4;
                }
                let spd = self.entities[idx].move_speed;
                let r = (self.rand.rand() % 6) as f32 * 0.1;
                self.entities[idx].collision_avoidance_dist =
                    if spd > 0.0 { r + 0.5 / spd } else { r + 0.5 };
                self.entities[idx].move_speed = 0.0;
                self.entities[idx].vel = Vec2::ZERO;
                return 0;
            }
        }

        let cur_pos = self.entities[idx].pos;
        let old_tx = cur_pos.x.floor() as i32;
        let old_ty = cur_pos.y.floor() as i32;
        let old_z = self.map.vertex_height(old_tx, old_ty) as f32;

        let cur_dist;
        if let Some(wp) = self.entities[idx].path.front().copied() {
            cur_dist = cur_pos.distance(wp);
            let new_dist = Vec2::new(cur_pos.x + vx, cur_pos.y + vy).distance(wp);
            let e = &self.entities[idx];
            if (e.closest_dist_to_wp < new_dist && cur_dist < 0.25)
                || (e.last_facet2 == e.facet && e.last_facet2 != e.last_facet && cur_dist < 0.5)
            {
                if !self.passable_for(idx, wp.x, wp.y, true) {
                    return 2;
                }
                self.teleport_entity(idx, wp);
            } else {
                self.teleport_entity(idx, Vec2::new(new_x, new_y));
            }
        } else {
            cur_dist = Vec2::new(wp_x - new_x, wp_y - new_y).length();
            self.teleport_entity(idx, Vec2::new(new_x, new_y));
        }

        let after_pos = self.entities[idx].pos;
        let new_tx = after_pos.x.floor() as i32;
        let new_ty = after_pos.y.floor() as i32;
        let new_z = self.map.vertex_height(new_tx, new_ty) as f32;
        let dz = old_z - new_z;
        let base_spd = self.effective_move_speed(idx);

        let e = &mut self.entities[idx];
        e.vel = if dt > 0.0 { (after_pos - cur_pos) / dt } else { Vec2::ZERO };
        let old_facet = e.last_facet;
        e.last_facet = e.facet;
        e.last_facet2 = old_facet;
        e.closest_dist_to_wp = cur_dist;

        e.move_speed = if dz < -0.02 {
            base_spd * 0.9
        } else if dz > 0.02 {
            base_spd * 1.03
        } else {
            base_spd
        };
        0
    }

    /// `RGE_Action_Move_To::update` (`act_move.cpp:120-238`).
    fn step_move_to(
        &mut self,
        idx: usize,
        goal: Vec2,
        target_id: Option<EntityId>,
        action_range: f32,
    ) -> MoveOutcome {
        let eff_range = if action_range <= 0.0 { 0.4 } else { action_range };
        if self.entities[idx].move_phase == MovePhase::Inactive
            || self.entities[idx].move_target_id != target_id
        {
            self.start_move_to(idx, goal, target_id, eff_range);
        }
        self.entities[idx].move_action_range = eff_range;

        if self.entities[idx].move_phase == MovePhase::Planning {
            if let Some(tid) = target_id
                && let Some(ti) = self.entity_index(tid)
                && !self.entities[ti].is_dying()
            {
                let my_r = self.stats.get(self.entities[idx].kind).radius;
                let t_pos = self.entities[ti].pos;
                let t_r = self.stats.get(self.entities[ti].kind).radius;
                if box_gap(self.entities[idx].pos, my_r, t_pos, t_r) < eff_range {
                    self.stop_moving(idx);
                    return MoveOutcome::Arrived;
                }
            }
            self.entities[idx].move_goal = goal;
            self.entities[idx].move_target_radius = target_id
                .and_then(|tid| self.entity_index(tid))
                .filter(|&ti| !self.entities[ti].is_dying())
                .map_or(0.0, |ti| self.stats.get(self.entities[ti].kind).radius);
            if self.find_path_for_entity(idx) {
                self.entities[idx].move_phase = MovePhase::Moving;
            }
            return MoveOutcome::InProgress;
        }

        // MovePhase::Moving: replan once if tracked target moved > 1 tile (`act_move.cpp:183-189`).
        if target_id.is_some() {
            let mg = self.entities[idx].move_goal;
            if (mg.x - goal.x).abs() > 1.0 || (mg.y - goal.y).abs() > 1.0 {
                self.entities[idx].move_phase = MovePhase::Planning;
                self.entities[idx].move_goal = goal;
                if self.find_path_for_entity(idx) {
                    self.entities[idx].move_phase = MovePhase::Moving;
                }
                return MoveOutcome::InProgress;
            }
        }

        let outcome = self.do_move(idx);
        if matches!(outcome, MoveOutcome::Arrived) && target_id.is_some() {
            let mg = self.entities[idx].move_goal;
            if (mg.x - goal.x).abs() > 1.0 || (mg.y - goal.y).abs() > 1.0 {
                self.start_move_to(idx, goal, target_id, eff_range);
                return MoveOutcome::InProgress;
            }
        }
        outcome
    }

    /// Exact port of `RGE_Moving_Object::canPath` (`move_obj.cpp:1468-1510`).
    fn can_path(&mut self, idx: usize, target_id: EntityId, action_range: f32) -> bool {
        if !self.entities[idx].kind.is_mobile() {
            return false;
        }
        let Some(ti) = self.entity_index(target_id) else {
            return false;
        };
        if self.entities[ti].is_dying() {
            return false;
        }
        let spos = self.entities[idx].pos;
        let tpos = self.entities[ti].pos;
        let sx = spos.x.floor() as i32;
        let sy = spos.y.floor() as i32;
        let gx = tpos.x.floor() as i32;
        let gy = tpos.y.floor() as i32;

        let start_zone = self.zone_map.zone_at(sx, sy);
        let goal_zone = self.zone_map.zone_at(gx, gy);
        if start_zone != goal_zone && !self.zone_map.within_range(start_zone, (gx, gy), action_range) {
            return false;
        }

        self.run_find_tile_path(idx, (gx, gy), action_range, Some(target_id), false)
    }

    // ---------------------------------------------------------------- Next-Resource Search (`closestResourceObject`, aiuaimod.cpp:1556 / vis_unit.cpp:471)

    fn closest_resource_object(&mut self, idx: usize, kind: UnitKind) -> Option<EntityId> {
        let pos = self.entities[idx].pos;
        let owner = self.entities[idx].owner;
        let my_id = self.entities[idx].id;
        let vx = pos.x as i32;
        let vy = pos.y as i32;
        let max_dist = self.stats_for(owner).get(self.entities[idx].kind).los + 5.0;
        let mut exclude_list: Vec<EntityId> = Vec::with_capacity(16);

        while exclude_list.len() < 100 {
            let mut best: Option<(EntityId, i32)> = None;
            for e in &self.entities {
                if e.kind != kind || e.is_dying() || e.is_skeleton_corpse {
                    continue;
                }
                if kind == UnitKind::Farm {
                    if e.owner != owner || !e.is_completed() || e.resource_left <= 0.0 {
                        continue;
                    }
                    if self.is_farm_claimed_by_other(e.id, my_id) {
                        continue;
                    }
                } else if kind.is_wildlife() {
                    if !e.is_alive_combat_target() && !(e.is_carcass && e.resource_left > 0.0) {
                        continue;
                    }
                } else if e.resource_left <= 0.0 {
                    continue;
                }

                if exclude_list.contains(&e.id) {
                    continue;
                }

                let rx = e.pos.x as i32;
                let ry = e.pos.y as i32;
                if self.config.reveal_mode != RevealMode::AllVisible
                    && !owner.is_gaia()
                    && self.fog.state_at(owner, rx, ry) == FogState::Unexplored
                {
                    continue;
                }

                // Exact integer octile distance (`Get_Closest_Resource`, `vis_unit.cpp:497-504`).
                let xd = (rx - vx).abs();
                let yd = (ry - vy).abs();
                let dist = if xd > yd {
                    (xd - (-0.61_f64 - (yd as f64) * 1.4) as i32) - yd
                } else {
                    (yd - (-0.61_f64 - (xd as f64) * 1.4) as i32) - xd
                };

                if best.is_none_or(|(_, bd)| dist < bd) {
                    best = Some((e.id, dist));
                }
            }

            let Some((best_id, best_dist)) = best else {
                return None;
            };
            if (best_dist as f32) > max_dist {
                return None;
            }
            if self.can_path(idx, best_id, 1.0) {
                return Some(best_id);
            }
            exclude_list.push(best_id);
        }
        None
    }

    fn enter_gather_search(&mut self, idx: usize, kind: UnitKind, last_pos: Vec2) {
        let owner = self.entities[idx].owner;
        let is_human = self.player(owner).is_human;
        if let Some(next_id) = self.closest_resource_object(idx, kind) {
            let np = self.entity(next_id).unwrap().pos;
            let move_range = self
                .entity(next_id)
                .filter(|t| t.kind.is_wildlife() && !t.is_carcass)
                .map_or(0.4, |_| self.hunter_attack(owner).0);
            self.entities[idx].state = EntityState::Gather {
                target: next_id,
                kind,
                last_pos: np,
            };
            self.entities[idx].gather_phase = GatherPhase::MovingToTarget;
            self.entities[idx].action_timer = 0.0;
            self.entities[idx].villager_role = role_for_target(kind);
            self.entities[idx].villager_action = VillagerAction::Walking;
            self.start_move_to(idx, np, Some(next_id), move_range);
        } else if !is_human {
            self.stop_moving(idx);
            self.entities[idx].state = EntityState::Idle;
            self.entities[idx].villager_role = VillagerRole::Idle;
            self.entities[idx].villager_action = VillagerAction::Idle;
        } else {
            self.stop_moving(idx);
            self.entities[idx].state = EntityState::Gather {
                target: EntityId(0),
                kind,
                last_pos,
            };
            self.entities[idx].gather_phase = GatherPhase::Searching;
            self.entities[idx].action_timer = -10.0;
            self.entities[idx].villager_action = VillagerAction::Idle;
        }
    }

    fn find_nearest_enemy(
        &self,
        owner: PlayerId,
        pos: Vec2,
        radius: f32,
        nearby_buf: &mut Vec<usize>,
    ) -> Option<EntityId> {
        self.spatial.query_radius(pos, radius + 2.0, nearby_buf);
        let mut best: Option<(EntityId, f32)> = None;
        for &oi in nearby_buf.iter() {
            let o = &self.entities[oi];
            if !self.is_hostile(owner, o.owner) || !o.is_alive_combat_target() {
                continue;
            }
            let d = if o.kind.is_building() {
                box_gap(pos, 0.0, o.pos, self.stats.get(o.kind).radius)
            } else {
                pos.distance(o.pos)
            };
            if d <= radius && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((o.id, d));
            }
        }
        best.map(|(id, _)| id)
    }

    fn find_nearest_dropoff(
        &self,
        owner: PlayerId,
        pos: Vec2,
        res_type: ResourceType,
        from_hunt: bool,
    ) -> Option<EntityId> {
        let mut best: Option<(EntityId, f32)> = None;
        for e in &self.entities {
            if e.owner != owner
                || !e.is_completed()
                || e.is_dying()
                || !e.kind.accepts_dropoff(res_type, from_hunt)
            {
                continue;
            }
            let d = pos.distance(e.pos);
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((e.id, d));
            }
        }
        best.map(|(id, _)| id)
    }

    /// `TRIBE_Action_Make_Obj::place_obj` (`tact_mob.cpp:161`): a random point on one side of
    /// the building, `building radius + unit radius + 0.01` out. The first 40 tries pick the
    /// south (+y) or west (-x) side, then east or north; each point must pass the unit's
    /// `check_placement`. After 60 tries the ring grows by the unit's diameter (3 rings).
    fn place_obj(&mut self, owner: PlayerId, center: Vec2, bkind: UnitKind, ukind: UnitKind) -> Option<Vec2> {
        let (bx, by) = self.stats_for(owner).placement(bkind, 0).radius;
        let (ux, uy) = self.stats_for(owner).placement(ukind, 0).radius;
        let mut rx = bx + ux + 0.01;
        let mut ry = by + uy + 0.01;
        let mut r2x = rx + rx;
        let mut r2y = ry + ry;
        const SCALE: f32 = 3.051851e-05;
        for _ in 0..3 {
            for tries in 0..60 {
                let dir = if tries < 40 {
                    self.rand.rand() * 2 / 0x7fff
                } else {
                    self.rand.rand() * 2 / 0x7fff + 2
                };
                let (x, y) = match dir {
                    0 => (center.x + (self.rand.rand() as f32 * r2x * SCALE - rx), center.y + ry),
                    1 => (center.x - rx, center.y + (self.rand.rand() as f32 * r2y * SCALE - ry)),
                    2 => (center.x + rx, center.y + (self.rand.rand() as f32 * r2y * SCALE - ry)),
                    _ => (center.x + (self.rand.rand() as f32 * r2x * SCALE - rx), center.y - ry),
                };
                // Original order: case 0 sets target_y first, then draws for x (same values).
                if self.check_placement_at(owner, ukind, x, y, false) == 0 {
                    return Some(Vec2::new(x, y));
                }
            }
            rx += ux + ux;
            ry += uy + uy;
            r2x += ux * 4.0;
            r2y += uy * 4.0;
        }
        None
    }

    #[allow(dead_code)]
    fn find_spawn_pos_around(&self, center: Vec2, footprint: (i32, i32), ukind: UnitKind) -> Vec2 {
        let r_start = (footprint.0.max(footprint.1) as f32) * 0.5 + 0.6;
        let urad = self.stats.get(ukind).radius;
        for ring in 0..10 {
            let r = r_start + ring as f32 * 0.8;
            for step in 0..16 {
                let ang = (step as f32) * (std::f32::consts::TAU / 16.0);
                let cand = self.clamp_world(center + Vec2::new(ang.cos(), ang.sin()) * r);
                if self.path_sys.passable(&self.map, cand.x, cand.y, urad, true) {
                    return cand;
                }
            }
        }
        for ring in 0..10 {
            let r = r_start + ring as f32 * 0.8;
            for step in 0..16 {
                let ang = (step as f32) * (std::f32::consts::TAU / 16.0);
                let cand = self.clamp_world(center + Vec2::new(ang.cos(), ang.sin()) * r);
                if self.map.is_walkable(cand.x as i32, cand.y as i32) {
                    return cand;
                }
            }
        }
        center + Vec2::new(0.0, r_start)
    }

    /// Pushes mobile units out of a newly placed building footprint onto the nearest passable perimeter tile.
    /// `RGE_Master_Static_Object::check_placement(player, x, y, _, 1, 1, 1, 1, 1, 1)` for a
    /// building whose footprint starts at `top_left` (`m_s_obj.cpp:843`). 0 = ok; otherwise
    /// the original result: 7 off the map, 2 terrain, 3 slope, 5 never seen, 6 object in
    /// the way (any unit, resource or building whose box overlaps).
    pub fn check_build_placement(&self, player: PlayerId, kind: UnitKind, top_left: (i32, i32)) -> u8 {
        let fp = kind.footprint();
        let col = top_left.0 as f32 + fp.0 as f32 * 0.5;
        let row = top_left.1 as f32 + fp.1 as f32 * 0.5;
        self.check_placement_at(player, kind, col, row, true)
    }

    /// `RGE_Static_Object` / `placement` check helper for one blocker candidate.
    #[inline]
    fn placement_entity_blocks(
        &self,
        e: &Entity,
        me_can_be_built_on: u8,
        me_radius_z: f32,
        col: f32,
        row: f32,
        rx: f32,
        ry: f32,
        ox1: i32,
        ox2: i32,
        oy1: i32,
        oy2: i32,
    ) -> bool {
        // Dead units (carcasses), felled trees: separate radius-0 objects in the original.
        if e.is_carcass || e.is_skeleton_corpse || e.is_felled {
            return false;
        }
        let (tx, ty) = (e.pos.x as i32, e.pos.y as i32);
        if tx < ox1 || tx > ox2 || ty < oy1 || ty > oy2 {
            return false;
        }
        let other = self.stats_for(e.owner).placement(e.kind, e.variant);
        if other.can_be_built_on == 1 && me_can_be_built_on == 0 {
            return false;
        }
        let (orx, ory) = other.radius;
        if !(orx > 0.0 && ory > 0.0) || ((other.radius_z > 0.0) != (me_radius_z > 0.0)) {
            return false;
        }
        let (dx, dy) = ((e.pos.x - col).abs(), (e.pos.y - row).abs());
        !(dx >= orx + rx) && !(dy >= ory + ry)
    }

    /// `check_placement(player, col, row, 0, 1, flat, 0, construction_radius, 1, 1)` at a
    /// centre point; units use their own radius (`construction_radius_flag = 0`).
    fn check_placement_at(&self, player: PlayerId, kind: UnitKind, col: f32, row: f32, construction: bool) -> u8 {
        let st = self.stats_for(player);
        let me = st.placement(kind, 0);
        let (rx, ry) = if construction { me.construction_radius } else { me.radius };
        // `check_flat`: the master's `elevation_flag` for a building, 1 for a trained unit.
        let flat = if construction { me.elevation_flag } else { 1 };
        let (w, h) = (self.map.width as i32, self.map.height as i32);
        let (min_x, max_x) = (col - rx, col + rx - 0.001);
        let (min_y, max_y) = (row - ry, row + ry - 0.001);
        if !(min_x >= 0.0) || !(max_x < w as f32) || !(min_y >= 0.0) || !(max_y < h as f32) {
            return 7;
        }
        let (x1, x2, y1, y2) = (min_x as i32, max_x as i32, min_y as i32, max_y as i32);
        let table = usize::try_from(me.terrain_table).ok().and_then(|t| self.terrain_tables.get(t));
        let mut part_vis = false;
        for x in x1..=x2 {
            for y in y1..=y2 {
                let passable = match table {
                    Some(t) => t.get(self.map.dat_terrain_at(x, y) as usize).copied().unwrap_or(0.0) > 0.0,
                    None => self.map.idx(x, y).is_some_and(|i| !self.map.terrain[i].is_water()),
                };
                if !passable {
                    return 2;
                }
                if self.config.reveal_mode == RevealMode::AllVisible
                    || self.fog.state_at(player, x, y) != FogState::Unexplored
                {
                    part_vis = true;
                }
                // `tile->tile_type` (`RGE_Map::get_tile_type`).
                let slope = self.map.idx(x, y).and_then(|i| self.map.tile_type.get(i).copied()).unwrap_or(0);
                match flat {
                    1 if !matches!(slope, 0 | 5 | 6 | 7 | 8) => return 3,
                    2 if slope != 0 => return 3,
                    _ => {}
                }
            }
        }
        if !part_vis {
            return 5;
        }
        if !(rx > 0.0) && !(ry > 0.0) {
            return 0;
        }
        let (ox1, oy1) = (((col - 3.0) as i32).max(0), ((row - 3.0) as i32).max(0));
        let (ox2, oy2) = (((col + 3.0) as i32).min(w - 1), ((row + 3.0) as i32).min(h - 1));
        if self.static_gaia_spatial.query_tile_box(ox1, oy1, ox2, oy2, |idx| {
            self.placement_entity_blocks(
                &self.entities[idx],
                me.can_be_built_on,
                me.radius_z,
                col,
                row,
                rx,
                ry,
                ox1,
                ox2,
                oy1,
                oy2,
            )
        }) {
            return 6;
        }
        for &idx in &self.dynamic_entities {
            if self.placement_entity_blocks(
                &self.entities[idx],
                me.can_be_built_on,
                me.radius_z,
                col,
                row,
                rx,
                ry,
                ox1,
                ox2,
                oy1,
                oy2,
            ) {
                return 6;
            }
        }
        0
    }

    /// Nearest top-left tile within `[min_radius, max_radius]` of `center` where `kind`
    /// passes `check_build_placement`.
    pub fn find_build_spot_near(
        &self,
        player: PlayerId,
        kind: UnitKind,
        center: Vec2,
        min_radius: i32,
        max_radius: i32,
    ) -> Option<(i32, i32)> {
        let (cx, cy) = (center.x.floor() as i32, center.y.floor() as i32);
        let mut best: Option<((i32, i32), i32)> = None;
        for dy in -max_radius..=max_radius {
            for dx in -max_radius..=max_radius {
                let d2 = dx * dx + dy * dy;
                if d2 < min_radius * min_radius || d2 > max_radius * max_radius {
                    continue;
                }
                if best.is_some_and(|(_, bd)| d2 >= bd) {
                    continue;
                }
                let tl = (cx + dx, cy + dy);
                if self.check_build_placement(player, kind, tl) == 0 {
                    best = Some((tl, d2));
                }
            }
        }
        best.map(|(tl, _)| tl)
    }

    #[allow(dead_code)]
    fn eject_units_from_footprint(&mut self, top_left: (i32, i32), footprint: (i32, i32)) {
        let min_x = top_left.0 as f32;
        let min_y = top_left.1 as f32;
        let max_x = (top_left.0 + footprint.0) as f32;
        let max_y = (top_left.1 + footprint.1) as f32;

        for idx in 0..self.entities.len() {
            let kind = self.entities[idx].kind;
            if !kind.is_mobile() || self.entities[idx].is_dying() || self.entities[idx].is_carcass {
                continue;
            }
            let pos = self.entities[idx].pos;
            let r = self.stats.get(kind).radius;
            let overlaps = pos.x + r > min_x
                && pos.x - r < max_x
                && pos.y + r > min_y
                && pos.y - r < max_y;
            let tx = pos.x.floor() as i32;
            let ty = pos.y.floor() as i32;
            if !overlaps && self.map.is_walkable(tx, ty) {
                continue;
            }

            let mut best: Option<(Vec2, f32)> = None;
            for ring in 1..=6i32 {
                for ry in (top_left.1 - ring)..=(top_left.1 + footprint.1 - 1 + ring) {
                    for rx in (top_left.0 - ring)..=(top_left.0 + footprint.0 - 1 + ring) {
                        let cand = Vec2::new(rx as f32 + 0.5, ry as f32 + 0.5);
                        if !self.path_sys.passable(&self.map, cand.x, cand.y, r, true) {
                            continue;
                        }
                        let d_sq = cand.distance_squared(pos);
                        if best.is_none_or(|(_, bd)| d_sq < bd) {
                            best = Some((cand, d_sq));
                        }
                    }
                }
                if best.is_some() {
                    break;
                }
            }
            if best.is_none() {
                for ring in 1..=6i32 {
                    for ry in (top_left.1 - ring)..=(top_left.1 + footprint.1 - 1 + ring) {
                        for rx in (top_left.0 - ring)..=(top_left.0 + footprint.0 - 1 + ring) {
                            if !self.map.is_walkable(rx, ry) {
                                continue;
                            }
                            let cand = Vec2::new(rx as f32 + 0.5, ry as f32 + 0.5);
                            let d_sq = cand.distance_squared(pos);
                            if best.is_none_or(|(_, bd)| d_sq < bd) {
                                best = Some((cand, d_sq));
                            }
                        }
                    }
                    if best.is_some() {
                        break;
                    }
                }
            }
            if let Some((esc, _)) = best {
                self.teleport_entity(idx, esc);
                self.entities[idx].vel = Vec2::ZERO;
                self.entities[idx].move_speed = 0.0;
                self.entities[idx].path.clear();
                if self.entities[idx].move_phase == MovePhase::Moving {
                    self.entities[idx].move_phase = MovePhase::Planning;
                }
            }
        }
    }

    fn prune_dead_and_rebuild_index(&mut self) {
        let mut removed_any = false;
        let should_remove = |e: &Entity| -> bool {
            if !e.is_dying() {
                return false;
            }
            if e.is_skeleton_corpse {
                e.death_timer >= 16.0
            } else {
                e.death_timer >= 1.5 || e.kind.is_building() || e.kind.is_gaia_resource()
            }
        };
        for idx in 0..self.entities.len() {
            if should_remove(&self.entities[idx]) {
                removed_any = true;
                self.remove_vis_records(idx);
                self.drop_sight(idx);
                let kind = self.entities[idx].kind;
                let pos = self.entities[idx].pos;
                let building_tile = self.entities[idx].building_tile;
                if self.entities[idx].in_obstruction_map {
                    self.remove_entity_from_obstruction(idx);
                    self.register_static_tiles(kind, pos, building_tile, false);
                }
                if kind.is_building() {
                    self.map
                        .set_building_footprint(building_tile, kind.footprint(), kind, false);
                } else if kind.is_gaia_resource()
                    && !self
                        .map
                        .idx(pos.x as i32, pos.y as i32)
                        .is_some_and(|i| self.map.building_occupied[i])
                {
                    // Not under a building placed over it (`check_destructables`).
                    self.map.set_blocked(pos.x as i32, pos.y as i32, false);
                }
                // `~TRIBE_Action_Make_Tech`: `cancel_research(id, refund = 0)`.
                let pidx = (self.entities[idx].owner.0 as usize).min(self.players.len().saturating_sub(1));
                let researching: Vec<usize> = self.entities[idx]
                    .train_queue
                    .iter()
                    .filter_map(|j| match j.kind {
                        TrainJobKind::Research(t) => Some(t as usize),
                        _ => None,
                    })
                    .collect();
                for t in researching {
                    if let Some(pt) = self.tech.get_mut(pidx) {
                        pt.cancel_research(t);
                    }
                    self.players[pidx].researching_age = None;
                }
                if self.entities[idx]
                    .train_queue
                    .iter()
                    .any(|j| matches!(j.kind, TrainJobKind::AdvanceAge(_)))
                {
                    let pidx =
                        (self.entities[idx].owner.0 as usize).min(self.players.len().saturating_sub(1));
                    self.players[pidx].researching_age = None;
                }
            }
        }
        if !removed_any {
            return;
        }
        self.entities.retain(|e| !should_remove(e));
        self.id_to_index.clear();
        for (i, e) in self.entities.iter().enumerate() {
            self.id_to_index.insert(e.id, i);
        }
        self.rebuild_placement_indices();
    }

    /// Removes entities for which `keep` is false and rebuilds the id index and ObstructionMap (scenario setup).
    pub fn retain_entities(&mut self, mut keep: impl FnMut(&Entity) -> bool) {
        let flags: Vec<bool> = self.entities.iter().map(&mut keep).collect();
        for (idx, &k) in flags.iter().enumerate() {
            if !k {
                let have = std::mem::take(&mut self.entities[idx].sight);
                self.fog.unexplore(have);
                // Free the tiles as the normal removal does (see `remove_dead`): removed
                // trees / mines / buildings used to stay in `map.blocked` (invisible walls).
                let (kind, pos, btile) =
                    (self.entities[idx].kind, self.entities[idx].pos, self.entities[idx].building_tile);
                if kind.is_building() {
                    self.map.set_building_footprint(btile, kind.footprint(), kind, false);
                } else if kind.is_gaia_resource()
                    && !self.map.idx(pos.x as i32, pos.y as i32).is_some_and(|i| self.map.building_occupied[i])
                {
                    self.map.set_blocked(pos.x as i32, pos.y as i32, false);
                }
            }
        }
        let mut it = flags.into_iter();
        self.entities.retain(|_| it.next().unwrap_or(true));
        self.id_to_index.clear();
        self.path_sys.obstruction.clear();
        for idx in 0..self.entities.len() {
            self.entities[idx].in_obstruction_map = false;
            self.id_to_index.insert(self.entities[idx].id, idx);
        }
        self.rebuild_placement_indices();
        for idx in 0..self.entities.len() {
            self.add_entity_to_obstruction(idx);
            let kind = self.entities[idx].kind;
            let pos = self.entities[idx].pos;
            let btile = self.entities[idx].building_tile;
            self.register_static_tiles(kind, pos, btile, true);
        }
    }

    fn recompute_pop_and_caps(&mut self) {
        self.pop_dirty = false;
        for p in &mut self.players {
            p.pop = 0;
            p.pop_cap = 0;
        }
        let max_pop = self.config.pop_limit;
        for e in &self.entities {
            if e.owner.is_gaia() || e.is_dying() || e.kind.is_artifact() {
                continue;
            }
            let idx = (e.owner.0 as usize).min(self.players.len().saturating_sub(1));
            let p = &mut self.players[idx];
            if !e.kind.is_building() {
                p.pop += 1;
            } else if e.is_completed() {
                p.pop_cap = (p.pop_cap + e.kind.pop_bonus()).min(max_pop);
            }
        }
    }

    /// Artifact ownership (`RGE_Combat_Object::update` capture on first sight and
    /// `TRIBE_Action_Artifact`, `tact_art.cpp`).
    fn update_artifacts(&mut self) {
        let dt = self.clock.dt;
        let n = self.num_players();
        let arts: Vec<usize> = (0..self.entities.len())
            .filter(|&i| self.entities[i].kind.is_artifact() && !self.entities[i].is_dying())
            .collect();
        for idx in arts {
            let (pos, owner) = (self.entities[idx].pos, self.entities[idx].owner);
            let (tx, ty) = (pos.x as i32, pos.y as i32);
            // Sight bits of the object's tile; the capture runs only when they change.
            let mut mask = 0u16;
            let seen = self.fog.seen_bits(tx, ty);
            for pi in 1..=n {
                if self.config.reveal_mode == RevealMode::AllVisible || seen & (1 << pi) != 0 {
                    mask |= 1 << pi;
                }
            }
            let old = std::mem::replace(&mut self.entities[idx].seen_mask, mask);
            if mask != old && self.entities[idx].capture_flag {
                // The lowest-numbered other player that sees it; only a human takes it
                // (`computerPlayer() == 0`).
                if let Some(pi) = (1..=n).find(|&pi| pi != owner.0 as usize && mask & (1 << pi) != 0)
                    && self.players[pi].is_human
                {
                    self.change_artifact_owner(idx, PlayerId(pi as u8));
                    self.entities[idx].capture_flag = false;
                    continue;
                }
            }
            // TRIBE_Action_Artifact: state 10 waits 3 s, then state 6 checks ownership.
            let e = &mut self.entities[idx];
            e.artifact_timer -= dt;
            if e.artifact_timer > 0.0 {
                continue;
            }
            e.artifact_timer = 3.0;
            if let Some(new_owner) = self.artifact_check_ownership(idx) {
                self.change_artifact_owner(idx, new_owner);
            }
        }
    }

    /// `TRIBE_Action_Artifact::check_ownership`: the one player (other than the owner) with
    /// active objects in the box `radius + 1` around the artifact, if exactly one has any.
    fn artifact_check_ownership(&self, idx: usize) -> Option<PlayerId> {
        let e = &self.entities[idx];
        let r = self.stats.get(e.kind).radius;
        let (w, h) = (self.map.width as i32, self.map.height as i32);
        let x_min = ((e.pos.x - 1.0 - r) as i16 as i32).max(0);
        let y_min = ((e.pos.y - 1.0 - r) as i16 as i32).max(0);
        let x_max = ((r + e.pos.x + 1.0) as i16 as i32).min(w - 1);
        let y_max = ((r + e.pos.y + 1.0) as i16 as i32).min(h - 1);
        let mut seen = 0u16;
        for o in &self.entities {
            // Groups 1 (artifact), 11 (dead units) and 30 (flags) do not count.
            if o.owner.is_gaia() || o.kind.is_artifact() || o.is_dying() || o.is_carcass || !o.is_completed() {
                continue;
            }
            let (ox, oy) = (o.pos.x as i32, o.pos.y as i32);
            if ox >= x_min && ox <= x_max && oy >= y_min && oy <= y_max {
                seen |= 1 << o.owner.0;
            }
        }
        if seen.count_ones() == 1 {
            let best = PlayerId(seen.trailing_zeros() as u8);
            if best != e.owner {
                return Some(best);
            }
        }
        None
    }

    /// `RGE_Action_Object::change_ownership` for an artifact: stop, new owner.
    fn change_artifact_owner(&mut self, idx: usize, new_owner: PlayerId) {
        let was_in = self.entities[idx].in_obstruction_map;
        if was_in {
            self.remove_entity_from_obstruction(idx);
        }
        let e = &mut self.entities[idx];
        e.owner = new_owner;
        e.state = EntityState::Idle;
        e.path.clear();
        e.vel = Vec2::ZERO;
        e.move_phase = MovePhase::Inactive;
        if was_in {
            self.add_entity_to_obstruction(idx);
        }
    }

    /// Standard victory by holding every artifact or every ruin for 2000 "years"
    /// (`TRIBE_World::update`, `tworld.cpp:965`). Allied players (same team above 1) pool
    /// their count; the timer runs at 2 years per game second.
    fn check_artifact_victory(&mut self) {
        if self.winner.is_some() || (self.artifact_count == 0 && self.ruin_count == 0) {
            return;
        }
        let n = self.num_players();
        let mut teams: Vec<Vec<usize>> = Vec::new();
        let mut assigned = vec![false; n + 1];
        for i in 1..=n {
            if assigned[i] {
                continue;
            }
            assigned[i] = true;
            let mut t = vec![i];
            let ti = self.players[i].team;
            if ti > 1 {
                for j in 1..=n {
                    if !assigned[j] && self.players[j].team == ti {
                        assigned[j] = true;
                        t.push(j);
                    }
                }
            }
            teams.push(t);
        }
        let mut held = vec![(0u32, 0u32); n + 1];
        for e in &self.entities {
            if e.owner.is_gaia() || e.is_dying() || (e.owner.0 as usize) > n {
                continue;
            }
            match e.kind {
                UnitKind::Artifact => held[e.owner.0 as usize].0 += 1,
                UnitKind::Ruins => held[e.owner.0 as usize].1 += 1,
                _ => {}
            }
        }
        let dt = self.clock.dt;
        for t in &teams {
            for which in 0..2 {
                let count = if which == 0 { self.artifact_count } else { self.ruin_count };
                if count == 0 {
                    continue;
                }
                let total: u32 = t.iter().map(|&p| if which == 0 { held[p].0 } else { held[p].1 }).sum();
                fn timer(p: &mut PlayerState, which: usize) -> &mut f32 {
                    if which == 0 { &mut p.artifact_held_time } else { &mut p.ruin_held_time }
                }
                let first = t[0];
                let cur = *timer(&mut self.players[first], which);
                let next = if total == count {
                    if cur == -1.0 {
                        2000.0
                    } else if cur >= 1.0 {
                        cur - dt * 2.0
                    } else {
                        cur
                    }
                } else {
                    -1.0
                };
                for &p in t {
                    *timer(&mut self.players[p], which) = next;
                }
                if total == count && cur >= 1.0 && next < 1.0 {
                    self.winner = Some(PlayerId(first as u8));
                    return;
                }
            }
        }
    }

    /// `TRIBE_Player::update`, once per second of the player's own `update_time`: a player
    /// left with no ACTIVE object outside groups 11 (dead), flag, wall, artifact, fishing /
    /// transport / trade boat and doppelganger loses (`set_game_status(2)`). A foundation
    /// (UNBUILT) does not count, a finished farm does. Then the standard victory: the last
    /// team with players still in the game wins.
    fn check_winner(&mut self) {
        let dt = self.clock.dt;
        let mut second = false;
        for pi in 1..self.players.len() {
            self.players[pi].update_time += dt;
            while self.players[pi].update_time > 1.0 {
                self.players[pi].update_time -= 1.0;
                second = true;
                if self.players[pi].defeated {
                    continue;
                }
                let pid = PlayerId(pi as u8);
                let alive = self.entities.iter().any(|e| {
                    e.owner == pid
                        && !e.is_dying()
                        && !e.is_carcass
                        && e.is_completed()
                        && !e.kind.is_wall()
                        && !e.kind.is_artifact()
                });
                if !alive {
                    self.players[pi].defeated = true;
                }
            }
        }
        if second {
            self.update_scores();
        }
        if !self.had_opposing_teams {
            return;
        }
        let alive_players: Vec<(PlayerId, u8)> = (1..self.players.len())
            .filter(|&pi| !self.players[pi].defeated)
            .map(|pi| (PlayerId(pi as u8), self.players[pi].team))
            .collect();
        if alive_players.is_empty() {
            return;
        }
        let first_team = alive_players[0].1;
        if alive_players.iter().all(|&(_, t)| t == first_team) {
            self.winner = Some(alive_players[0].0);
        }
    }

    #[inline]
    fn clamp_world(&self, p: Vec2) -> Vec2 {
        Vec2::new(
            p.x.clamp(0.5, self.map.width as f32 - 0.5),
            p.y.clamp(0.5, self.map.height as f32 - 0.5),
        )
    }

    /// Extracts a player-scoped, fog-masked state observation suitable for RL / Multi-Agent policies.
    pub fn observe(&self, player: PlayerId) -> Observation {
        let p = self.player(player);
        let mut own_entities = Vec::new();
        let mut visible_enemies = Vec::new();
        let mut known_resources = Vec::new();

        for (i, e) in self.entities.iter().enumerate() {
            if e.is_dying() {
                continue;
            }
            if e.owner == player {
                own_entities.push(self.observed(e));
            } else if self.shown_to(player, i) {
                if e.owner.is_gaia() {
                    known_resources.push(self.observed(e));
                } else {
                    visible_enemies.push(self.observed(e));
                }
            }
        }
        let remembered = self.ghosts_seen_by(player).map(|g| g.obj.clone()).collect();
        let fog = if self.config.reveal_mode == RevealMode::AllVisible {
            vec![FogState::Visible; self.map.width * self.map.height]
        } else {
            self.fog.grid(player)
        };

        Observation {
            tick: self.tick,
            player,
            resources: p.resources,
            age: p.age,
            pop: p.pop,
            pop_cap: p.pop_cap,
            winner: self.winner,
            own_entities,
            visible_enemies,
            known_resources,
            remembered,
            fog,
        }
    }
}

fn role_for_target(kind: UnitKind) -> VillagerRole {
    match kind {
        UnitKind::Tree => VillagerRole::Lumberjack,
        UnitKind::BerryBush => VillagerRole::Forager,
        UnitKind::GoldMine | UnitKind::StoneMine => VillagerRole::Miner,
        UnitKind::Farm => VillagerRole::Farmer,
        UnitKind::Gazelle | UnitKind::Elephant | UnitKind::Lion => VillagerRole::Hunter,
        _ => VillagerRole::Idle,
    }
}

#[inline]
fn angle_between(from: Vec2, to: Vec2) -> f32 {
    let d = to - from;
    d.y.atan2(d.x)
}

#[inline]
fn move_angle_toward(current: f32, target: f32, max_delta: f32) -> f32 {
    let diff = (target - current + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
        - std::f32::consts::PI;
    if diff.abs() <= max_delta {
        target
    } else {
        current + diff.signum() * max_delta
    }
}

/// Exact port of `RGE_Moving_Object::boundAngle` (`move_obj.cpp:2092-2139`).
#[inline]
fn bound_angle(angle: f32, num_facets: i32) -> f32 {
    let wrapped = if angle.is_finite() {
        angle.rem_euclid(std::f32::consts::TAU)
    } else {
        0.0
    };
    if num_facets < 0 {
        return wrapped;
    }
    let step = if num_facets == 8 {
        std::f32::consts::FRAC_PI_4
    } else {
        std::f32::consts::FRAC_PI_4 * 0.5
    };
    let mut best_diff = step;
    let mut best_facet = 0i32;
    for i in 0..=num_facets {
        let diff = (wrapped - (i as f32) * step).abs();
        if diff < best_diff {
            best_diff = diff;
            best_facet = i;
        }
        if best_diff < 0.1 {
            break;
        }
    }
    ((best_facet as f32) * step).rem_euclid(std::f32::consts::TAU)
}

/// Exact port of `RGE_Moving_Object::set_angle` (`move_obj.cpp:406-422`).
#[inline]
fn facet_from_angle(angle: f32, num_facets: i32) -> u8 {
    let mut temp = (angle - std::f32::consts::FRAC_PI_4) * (num_facets as f32)
        / std::f32::consts::TAU
        + 0.5;
    if temp < 0.0 {
        temp += num_facets as f32;
    }
    (temp as i32).rem_euclid(num_facets) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::MapSize;

    fn brute_check_build_placement(w: &World, player: PlayerId, kind: UnitKind, top_left: (i32, i32)) -> u8 {
        let fp = kind.footprint();
        let col = top_left.0 as f32 + fp.0 as f32 * 0.5;
        let row = top_left.1 as f32 + fp.1 as f32 * 0.5;
        let me = w.stats_for(player).placement(kind, 0);
        let (rx, ry) = me.construction_radius;
        let flat = me.elevation_flag;
        let (mw, mh) = (w.map.width as i32, w.map.height as i32);
        let (min_x, max_x) = (col - rx, col + rx - 0.001);
        let (min_y, max_y) = (row - ry, row + ry - 0.001);
        if !(min_x >= 0.0) || !(max_x < mw as f32) || !(min_y >= 0.0) || !(max_y < mh as f32) {
            return 7;
        }
        let (x1, x2, y1, y2) = (min_x as i32, max_x as i32, min_y as i32, max_y as i32);
        let table = usize::try_from(me.terrain_table).ok().and_then(|t| w.terrain_tables.get(t));
        let mut part_vis = false;
        for x in x1..=x2 {
            for y in y1..=y2 {
                let passable = match table {
                    Some(t) => t.get(w.map.dat_terrain_at(x, y) as usize).copied().unwrap_or(0.0) > 0.0,
                    None => w.map.idx(x, y).is_some_and(|i| !w.map.terrain[i].is_water()),
                };
                if !passable {
                    return 2;
                }
                if w.config.reveal_mode == RevealMode::AllVisible || w.fog.state_at(player, x, y) != FogState::Unexplored {
                    part_vis = true;
                }
                let slope = w.map.idx(x, y).and_then(|i| w.map.tile_type.get(i).copied()).unwrap_or(0);
                match flat {
                    1 if !matches!(slope, 0 | 5 | 6 | 7 | 8) => return 3,
                    2 if slope != 0 => return 3,
                    _ => {}
                }
            }
        }
        if !part_vis {
            return 5;
        }
        if !(rx > 0.0) && !(ry > 0.0) {
            return 0;
        }
        let (ox1, oy1) = (((col - 3.0) as i32).max(0), ((row - 3.0) as i32).max(0));
        let (ox2, oy2) = (((col + 3.0) as i32).min(mw - 1), ((row + 3.0) as i32).min(mh - 1));
        for e in &w.entities {
            if w.placement_entity_blocks(e, me.can_be_built_on, me.radius_z, col, row, rx, ry, ox1, ox2, oy1, oy2) {
                return 6;
            }
        }
        0
    }

    fn verify_all_tiles(w: &World, stage: &str) {
        let kinds = [UnitKind::Granary, UnitKind::StoragePit, UnitKind::House];
        for kind in kinds {
            for y in 0..w.map.height as i32 {
                for x in 0..w.map.width as i32 {
                    let got = w.check_build_placement(PlayerId::PLAYER1, kind, (x, y));
                    let exp = brute_check_build_placement(w, PlayerId::PLAYER1, kind, (x, y));
                    assert_eq!(got, exp, "mismatch at {stage} kind={kind:?} tile=({x},{y})");
                }
            }
        }
    }

    #[test]
    fn check_placement_spatial_matches_brute_force() {
        let dat_path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
        let dat = dat_path.exists().then(|| DatFile::load_file(&dat_path).unwrap());
        let mut cfg = GameConfig::default();
        cfg.seed = 7;
        cfg.map_size = MapSize::Tiny;
        cfg.reveal_mode = RevealMode::AllVisible;
        let mut w = World::new(cfg, dat.as_ref());
        verify_all_tiles(&w, "tick0");

        // Place a building, fell a tree, spawn a unit, and advance world (including cleanup/prune).
        let vil = w.entities.iter().find(|e| e.owner == PlayerId::PLAYER1 && e.kind == UnitKind::Villager).unwrap().id;
        if let Some(tile) = w.find_build_spot_near(PlayerId::PLAYER1, UnitKind::House, w.p1_spawn, 4, 10) {
            w.step(&[(PlayerId::PLAYER1, Command::Build { builders: vec![vil], kind: UnitKind::House, tile })]);
        }
        if let Some(tree) = w.entities.iter_mut().find(|e| e.kind == UnitKind::Tree) {
            tree.is_felled = true;
            tree.death_timer = 0.0;
        }
        for _ in 0..30 {
            w.step(&[]);
        }
        verify_all_tiles(&w, "after_step_and_prune");

        // Trigger retain_entities and verify indices stay exact.
        let mut drop_trees = 0usize;
        w.retain_entities(|e| {
            if e.kind == UnitKind::Tree && drop_trees < 10 {
                drop_trees += 1;
                false
            } else {
                true
            }
        });
        verify_all_tiles(&w, "after_retain_entities");
    }
}
