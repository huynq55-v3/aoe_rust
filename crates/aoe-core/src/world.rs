use crate::command::{Command, Observation, ObservedEntity};
use crate::config::{CivId, GameConfig, RevealMode};
use crate::fog::{FogOfWar, FogState};
use crate::map::TileMap;
use crate::pathfinding::{
    PATH_CLEARANCE, SpatialGrid, find_path, has_line_of_sight, resolve_tile_collision,
};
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum EntityState {
    Idle,
    Move(Vec2),
    AttackMove(Vec2),
    AttackUnit(EntityId),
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
    Dying,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TrainJobKind {
    Unit(UnitKind),
    AdvanceAge(Age),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrainJob {
    pub kind: TrainJobKind,
    pub total_sec: f32,
    pub remaining_sec: f32,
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
    pub move_group_id: u32,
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
    /// Spot on the resource's perimeter this gatherer is heading to: (resource, point).
    pub work_slot: Option<(EntityId, Vec2)>,
    /// Set when the gatherer got blocked close to this resource; it may then work from where
    /// it stands (original arrival rule, see `BLOCKED_ARRIVE_GAP`).
    pub work_contact: Option<EntityId>,
}

impl Entity {
    pub fn is_completed(&self) -> bool {
        !self.kind.is_building() || self.build_progress >= 1.0
    }

    pub fn is_dying(&self) -> bool {
        matches!(self.state, EntityState::Dying)
    }

    pub fn is_alive_combat_target(&self) -> bool {
        !self.is_dying() && !self.is_carcass && self.hp > 0.0
    }

    pub fn is_idle(&self) -> bool {
        matches!(self.state, EntityState::Idle)
    }

    /// Standing still while gathering or building.
    pub fn is_stationary_worker(&self) -> bool {
        matches!(self.state, EntityState::Gather { .. } | EntityState::Build(_))
            && self.vel.length_squared() < 0.01
    }

    /// Gaia static resources (trees, mines, bushes) do nothing on their own until they
    /// start dying, like objects in `RGE_Player::sleeping_objects`, which are not updated.
    pub fn is_sleeping(&self) -> bool {
        self.owner.is_gaia() && !self.kind.is_mobile() && !self.is_dying()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Projectile {
    pub id: u32,
    pub seq: u64,
    pub owner: PlayerId,
    pub attacker: Option<EntityId>,
    pub start: Vec2,
    pub pos: Vec2,
    pub prev_pos: Vec2,
    pub target_pos: Vec2,
    pub target_entity: Option<EntityId>,
    pub damage: f32,
    /// Launcher's master id: `RGE_Action_Missile` calls the launcher's `do_attack`, so the
    /// hit uses the launcher's weapons (owner's current master).
    #[serde(default = "no_master")]
    pub src_master: i16,
    pub speed: f32,
    pub progress: f32,
    pub arc_height: f32,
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
}

impl PlayerState {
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
    pub players: Vec<PlayerState>, // 0 = Gaia, 1..=N = active players
    pub entities: Vec<Entity>,
    pub projectiles: Vec<Projectile>,
    pub player_spawns: Vec<Vec2>,
    pub p1_spawn: Vec2,
    pub p2_spawn: Vec2,
    pub winner: Option<PlayerId>,
    had_opposing_teams: bool,
    next_entity_id: u32,
    next_proj_id: u32,
    next_move_group_id: u32,
    id_to_index: HashMap<EntityId, usize>,
    spatial: SpatialGrid,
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
    /// Game RNG (`debug_rand`). Not yet consumed by game logic.
    #[allow(dead_code)]
    rand: MsvcRand,
    next_seq: u64,
}

/// Lion prey scan cadence. Engine value (was every 6 ticks); the original scans every
/// 6000 ms (`TribeLionUnitAIModule`, see docs/LOGIC_DISCREPANCIES.md 6.3).
const LION_SCAN_MS: u32 = 200;

/// Gatherer counts as touching its resource when the box gap is at most this (tiles).
const WORK_TOUCH_GAP: f32 = 0.1;
/// Original arrival rule for `work_range == 0` gather tasks (`RGE_Moving_Object::doMove` /
/// `doTrivialMove`): a mover blocked while its box is within half a tile of the target's box
/// is treated as arrived, and `RGE_Action_Gather` never re-checks distance while working.
const BLOCKED_ARRIVE_GAP: f32 = 0.5;
/// Ticks without progress that count as "blocked" for the rule above.
const BLOCKED_ARRIVE_TICKS: u16 = 3;
/// Minimum spacing between work spots on a resource's perimeter (villager is 0.4 wide).
const WORK_SLOT_SPACING: f32 = 0.55;

/// `RGE_Static_Object::distance_to_object`: gap between two axis-aligned boxes with
/// half-extents `ra` and `rb`.
fn box_gap(a: Vec2, ra: f32, b: Vec2, rb: f32) -> f32 {
    let dx = ((a.x - b.x).abs() - ra - rb).max(0.0);
    let dy = ((a.y - b.y).abs() - ra - rb).max(0.0);
    (dx * dx + dy * dy).sqrt()
}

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
    start: Vec2,
    target_pos: Vec2,
    target_id: EntityId,
    damage: f32,
    slp_id: u32,
    src_master: i16,
}

fn no_master() -> i16 {
    -1
}

#[derive(Clone, Copy)]
enum ObjRef {
    Entity(usize),
    Projectile(usize),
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
        let (map, spawns, player_spawns) = TileMap::generate(
            &config,
            stats.tree_variant_graphics.len(),
            map_seed,
            placement_edge,
        );
        let fog = FogOfWar::new(map.width, map.height, num_players, config.reveal_mode);
        let spatial = SpatialGrid::new(map.width, map.height);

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
            players,
            entities: Vec::with_capacity(spawns.len() + 64),
            projectiles: Vec::new(),
            player_spawns,
            p1_spawn,
            p2_spawn,
            winner: None,
            had_opposing_teams,
            next_entity_id: 1,
            next_proj_id: 1,
            next_move_group_id: 1,
            id_to_index: HashMap::new(),
            spatial,
            rng,
            clock: SimClock::default(),
            player_turn: 0,
            player_time_delta: vec![0; num_players + 1],
            random_seed: (config_seed as u32) ^ 0x5EED,
            rand: MsvcRand::new(0),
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

        world.recompute_pop_and_caps();
        world.update_fog();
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

    /// Master id of an entity's current master (`RGE_Static_Object::master_obj`).
    fn master_id(e: &Entity) -> i16 {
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
    }

    /// DAT tech that advances `owner` to `age` (player attributes 25 / 23 / 24 hold the
    /// Tool / Bronze / Iron age tech ids).
    fn age_tech(&self, owner: PlayerId, age: Age) -> Option<&DatTech> {
        let t = self.tech.get(owner.0 as usize)?;
        let slot = match age {
            Age::Tool => crate::tech::attr::TOOL_AGE_TECH,
            Age::Bronze => crate::tech::attr::BRONZE_AGE_TECH,
            // The engine has no Iron age yet (`IRON_AGE_TECH` = attribute 24).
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
            (max_hp * 0.1).max(10.0)
        } else {
            max_hp
        };
        let mut initial_res = self.stats.get(kind).initial_resource;
        if kind == UnitKind::Farm && !owner.is_gaia() {
            // Player attribute 36 (250, +civ effects), `RGE_Action_Make`.
            initial_res = self.stats_for(owner).work.farm_food;
        } else if kind == UnitKind::Tree && variant < 5 {
            // Forest trees hold 40 wood, open/straggler trees hold 75 wood
            initial_res = 40.0;
        }

        let rally_point = pos + Vec2::new(0.0, 2.5);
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
            move_group_id: 0,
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
            work_slot: None,
            work_contact: None,
        });
        self.id_to_index.insert(id, idx);
        id
    }

    pub fn can_build(&self, player: PlayerId, kind: UnitKind) -> Result<(), &'static str> {
        if !kind.is_building() {
            return Err("Not a building");
        }
        if self.config.no_walls_or_towers && kind == UnitKind::WatchTower {
            return Err("Towers disabled by match rules");
        }
        let p = self.player(player);
        if p.age < kind.required_age() {
            return Err("Requires higher Age");
        }
        if kind == UnitKind::Farm {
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
        if p.researching_age.is_some() {
            return Err("Age advance already in progress");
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
                Age::Bronze => false,
            })
            .count();
        if qual_count < 2 {
            return match p.age {
                Age::Stone => Err("Requires 2 Stone Age buildings (Barracks/Granary/Storage Pit)"),
                Age::Tool => Err("Requires 2 Tool Age buildings (Range/Stable/Market/Tower)"),
                Age::Bronze => Err("Max age reached"),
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
        }

        self.rebuild_spatial();
        let schedule = self.config.sim.ai_schedule;
        let delta = self.clock.delta_ms;
        let mut nearby_buf = Vec::with_capacity(32);
        let mut push_impulses = vec![Vec2::ZERO; self.entities.len()];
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
                        self.update_entity(idx, &mut nearby_buf, &mut push_impulses);
                        if inline_ai {
                            self.run_unit_ai(idx, ai_time, &mut nearby_buf);
                        }
                    }
                    ObjRef::Projectile(i) => self.update_projectile(i),
                }
            }
        }
        self.apply_push_aside(&push_impulses);
        match schedule {
            AiSchedule::PlayerTurn => {
                self.player_time_delta[self.player_turn] = 0;
                self.player_turn = (self.player_turn + 1) % self.players.len();
            }
            AiSchedule::Interval { period_ms } => {
                self.unit_ai_phase(period_ms, &ai_units, &mut nearby_buf)
            }
        }

        self.projectiles.retain(|pr| pr.progress < 1.0);
        self.prune_dead_and_rebuild_index();
        self.recompute_pop_and_caps();

        if self.tick % 3 == 0 {
            self.update_fog();
        }
        self.check_winner();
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
            if pr.progress < 1.0 {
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
        e.kind.is_mobile() && !e.is_dying() && !e.is_carcass
    }

    /// `UnitAIModule::update(uTime)`: drain notifies, then idle behaviour.
    fn run_unit_ai(&mut self, idx: usize, ut_ms: u32, nearby_buf: &mut Vec<usize>) {
        if !self.has_unit_ai(idx) {
            self.entities[idx].notify.clear();
            return;
        }
        let notes = std::mem::take(&mut self.entities[idx].notify);
        for n in notes {
            match n {
                Notify::Attacked { attacker } => self.ai_on_attacked(idx, attacker, nearby_buf),
            }
        }

        let kind = self.entities[idx].kind;
        let owner = self.entities[idx].owner;
        if kind.is_wildlife() {
            self.ai_wildlife(idx, ut_ms, nearby_buf);
        } else if self.entities[idx].is_idle()
            && kind.is_military()
            && (!self.config.bronze_age_combat_only || self.player(owner).age >= Age::Bronze)
        {
            let los = self.stats_for(owner).get(kind).los;
            let pos = self.entities[idx].pos;
            if let Some(enemy_id) = self.find_nearest_enemy(owner, pos, los, nearby_buf) {
                self.entities[idx].state = EntityState::AttackUnit(enemy_id);
            }
        }
    }

    /// Per-unit AI random seed, independent of the order units run AI in.
    fn ai_seed_for(&self, idx: usize) -> u32 {
        ai_seed(self.config.seed, self.clock.world_time_ms, self.entities[idx].seq)
    }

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
        let gid = self.next_move_group_id;
        self.next_move_group_id = self.next_move_group_id.wrapping_add(1).max(1);
        let goals = self.compute_group_goals(&valid, tgt);
        for (idx, goal) in valid.into_iter().zip(goals.into_iter()) {
            let start = self.entities[idx].pos;
            let path = find_path(&self.map, start, goal, 900);
            let e = &mut self.entities[idx];
            e.state = if attack_move {
                EntityState::AttackMove(goal)
            } else {
                EntityState::Move(goal)
            };
            e.path = VecDeque::from(path);
            e.stuck_ticks = 0;
            e.move_group_id = gid;
            if !attack_move && e.kind == UnitKind::Villager {
                e.villager_role = VillagerRole::Idle;
                e.villager_action = VillagerAction::Walking;
            }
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
                for &uid in units {
                    let Some(idx) = self.entity_index(uid) else {
                        continue;
                    };
                    if self.entities[idx].owner != player
                        || !self.entities[idx].kind.is_mobile()
                        || self.entities[idx].is_dying()
                    {
                        continue;
                    }
                    let start = self.entities[idx].pos;
                    let path = find_path(&self.map, start, t_pos, 900);
                    let e = &mut self.entities[idx];
                    e.state = EntityState::AttackUnit(*target);
                    e.path = VecDeque::from(path);
                    e.stuck_ticks = 0;
                    e.move_group_id = 0;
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
                for &uid in units {
                    let Some(idx) = self.entity_index(uid) else {
                        continue;
                    };
                    if self.entities[idx].owner != player
                        || self.entities[idx].kind != UnitKind::Villager
                        || self.entities[idx].is_dying()
                    {
                        continue;
                    }
                    let start = self.entities[idx].pos;
                    let path = find_path(&self.map, start, t_pos, 900);
                    let e = &mut self.entities[idx];
                    e.state = EntityState::Gather {
                        target: *target,
                        kind: t_kind,
                        last_pos: t_pos,
                    };
                    e.path = VecDeque::from(path);
                    e.stuck_ticks = 0;
                    e.move_group_id = 0;
                    e.villager_role = role_for_target(t_kind);
                    e.villager_action = VillagerAction::Walking;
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
                    let start = e.pos;
                    let from_hunt = e.carry_from_hunt;
                    let path = find_path(&self.map, start, drop_pos, 700);
                    let e_mut = &mut self.entities[idx];
                    e_mut.state = EntityState::ReturnResource {
                        dropoff: *dropoff,
                        return_to,
                        res_kind,
                        res_pos,
                        from_hunt,
                    };
                    e_mut.path = VecDeque::from(path);
                    e_mut.stuck_ticks = 0;
                    e_mut.move_group_id = 0;
                    e_mut.villager_action = VillagerAction::Carrying;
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
                let fp = kind.footprint();
                if !self.map.can_place_building(*tile, fp) {
                    return;
                }
                let cost = self.unit_cost(player, *kind);
                self.player_mut(player).resources.spend(cost);
                self.map.set_building_footprint(*tile, fp, *kind, true);
                if *kind != UnitKind::Farm {
                    self.eject_units_from_footprint(*tile, fp);
                }
                let center = Vec2::new(
                    tile.0 as f32 + fp.0 as f32 * 0.5,
                    tile.1 as f32 + fp.1 as f32 * 0.5,
                );
                let b_id = self.spawn_entity(player, *kind, center, 0, 0.02, *tile);
                for &uid in builders {
                    let Some(idx) = self.entity_index(uid) else {
                        continue;
                    };
                    if self.entities[idx].owner != player
                        || self.entities[idx].kind != UnitKind::Villager
                        || self.entities[idx].is_dying()
                    {
                        continue;
                    }
                    let start = self.entities[idx].pos;
                    let path = find_path(&self.map, start, center, 900);
                    let e = &mut self.entities[idx];
                    e.state = EntityState::Build(b_id);
                    e.path = VecDeque::from(path);
                    e.stuck_ticks = 0;
                    e.move_group_id = 0;
                    e.villager_role = VillagerRole::Builder;
                    e.villager_action = VillagerAction::Walking;
                }
            }
            Command::RepairOrBuild { builders, target } => {
                let Some(t_idx) = self.entity_index(*target) else {
                    return;
                };
                let b = &self.entities[t_idx];
                if b.owner != player || !b.kind.is_building() || b.is_dying() {
                    return;
                }
                let center = b.pos;
                for &uid in builders {
                    let Some(idx) = self.entity_index(uid) else {
                        continue;
                    };
                    if self.entities[idx].owner != player
                        || self.entities[idx].kind != UnitKind::Villager
                        || self.entities[idx].is_dying()
                    {
                        continue;
                    }
                    let start = self.entities[idx].pos;
                    let path = find_path(&self.map, start, center, 900);
                    let e = &mut self.entities[idx];
                    e.state = EntityState::Build(*target);
                    e.path = VecDeque::from(path);
                    e.stuck_ticks = 0;
                    e.move_group_id = 0;
                    e.villager_role = VillagerRole::Builder;
                    e.villager_action = VillagerAction::Walking;
                }
            }
            Command::Train { building, kind } => {
                if kind.is_building() || kind.train_location().is_none() {
                    return;
                }
                let Some(b_idx) = self.entity_index(*building) else {
                    return;
                };
                let b = &self.entities[b_idx];
                if b.owner != player
                    || !b.is_completed()
                    || b.is_dying()
                    || kind.train_location() != Some(b.kind)
                    || b.train_queue.len() >= 8
                {
                    return;
                }
                let p = self.player(player);
                if p.age < kind.required_age() {
                    return;
                }
                let cost = self.unit_cost(p.id, *kind);
                let total_sec = self.stats_for(player).get(*kind).train_time_sec;
                if !self.player_mut(player).resources.spend(cost) {
                    return;
                }
                self.entities[b_idx].train_queue.push_back(TrainJob {
                    kind: TrainJobKind::Unit(*kind),
                    total_sec,
                    remaining_sec: total_sec,
                });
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
                let (cost, total_sec) = self.age_advance_cost(player).unwrap_or_default();
                let p = self.player_mut(player);
                p.resources.spend(cost);
                p.researching_age = Some(next_age);
                self.entities[b_idx].train_queue.push_back(TrainJob {
                    kind: TrainJobKind::AdvanceAge(next_age),
                    total_sec,
                    remaining_sec: total_sec,
                });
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
                        self.entities[idx].state = EntityState::Idle;
                        self.entities[idx].path.clear();
                        self.entities[idx].move_group_id = 0;
                        if self.entities[idx].kind == UnitKind::Villager {
                            self.entities[idx].villager_role = VillagerRole::Idle;
                            self.entities[idx].villager_action = VillagerAction::Idle;
                        }
                    }
                }
            }
        }
    }

    fn rebuild_spatial(&mut self) {
        self.spatial.clear();
        for (idx, e) in self.entities.iter().enumerate() {
            if !e.is_dying() && !(e.owner.is_gaia() && !e.kind.is_mobile()) {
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
        let (pop, pop_cap) = (self.players[pidx].pop, self.players[pidx].pop_cap);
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
            TrainJobKind::Unit(ukind) => {
                if front.remaining_sec > 0.0 {
                    front.remaining_sec = (front.remaining_sec - dt).max(0.0);
                }
                if front.remaining_sec <= 0.0 && pop < pop_cap {
                    b.train_queue.pop_front();
                    let (near, footprint, rally) = (b.pos, b.kind.footprint(), b.rally_point);
                    let spawn_pos = self.find_spawn_pos_around(near, footprint);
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
                        let path = find_path(&self.map, spawn_pos, rally, 600);
                        if let Some(i) = self.entity_index(uid) {
                            self.entities[i].state = EntityState::Move(rally);
                            self.entities[i].path = VecDeque::from(path);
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
        let ut_sec = ut_ms as f32 * 0.001;
        let kind = self.entities[idx].kind;
        let pos = self.entities[idx].pos;
        let home = self.entities[idx].home_pos;
        let base_spd = self.stats.get(kind).speed;
        let los = self.stats.get(kind).los;

        match kind {
            UnitKind::Gazelle => {
                // Authentic TribeHuntedAnimalUnitAIModule: no random wandering;
                // stands grazing until player unit or Lion enters LOS (~3.0 tiles), then flees speed * 3.0.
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
                        let is_threat = (!o.owner.is_gaia() && o.kind.is_mobile())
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
                        let path = find_path(&self.map, pos, goal, 250);
                        self.entities[idx].state = EntityState::Move(goal);
                        self.entities[idx].path = VecDeque::from(path);
                        self.entities[idx].move_group_id = 0;
                        self.entities[idx].flee_cooldown = 1.6;
                    }
                }
            }
            UnitKind::Elephant => {
                // Authentic TribeElephantUnitAIModule: passive (no random wandering);
                // attacks only when attacked and returns home if target dies or escapes leash.
                if let Some(tid) = self.entities[idx].wildlife_aggro {
                    let valid_target = self.entity_index(tid).and_then(|ti| {
                        let t = &self.entities[ti];
                        if t.is_alive_combat_target() {
                            Some(t.pos)
                        } else {
                            None
                        }
                    });
                    if let Some(tpos) = valid_target {
                        if pos.distance(tpos) <= 9.0 {
                            self.entities[idx].aggro_timer = 8.0;
                        } else {
                            self.entities[idx].aggro_timer -= ut_sec;
                        }
                        if self.entities[idx].aggro_timer <= 0.0 || pos.distance(home) > 28.0 {
                            self.entities[idx].wildlife_aggro = None;
                            let path = find_path(&self.map, pos, home, 400);
                            self.entities[idx].state = EntityState::Move(home);
                            self.entities[idx].path = VecDeque::from(path);
                            self.entities[idx].move_group_id = 0;
                        }
                    } else {
                        self.entities[idx].wildlife_aggro = None;
                        let path = find_path(&self.map, pos, home, 400);
                        self.entities[idx].state = EntityState::Move(home);
                        self.entities[idx].path = VecDeque::from(path);
                        self.entities[idx].move_group_id = 0;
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
                        self.entities[idx].flee_cooldown = rest_sec;
                        let path = find_path(&self.map, pos, home, 350);
                        self.entities[idx].state = EntityState::Move(home);
                        self.entities[idx].path = VecDeque::from(path);
                        self.entities[idx].move_group_id = 0;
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
                        self.entities[idx].wildlife_aggro = Some(pid);
                        self.entities[idx].state = EntityState::AttackUnit(pid);
                    }
                }
            }
            _ => {}
        }
    }

    fn update_entity(&mut self, idx: usize, nearby_buf: &mut Vec<usize>, push_impulses: &mut [Vec2]) {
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
            e.hit_flash = (e.hit_flash - dt * 3.0).max(0.0);
            e.flee_cooldown = (e.flee_cooldown - dt).max(0.0);
        }
        self.update_production_for(idx);
        let mut damages = Vec::new();
        let mut projectiles = Vec::new();
        self.update_entity_body(idx, nearby_buf, push_impulses, &mut damages, &mut projectiles);
        self.flush_combat(damages, projectiles);
    }

    fn update_entity_body(
        &mut self,
        idx: usize,
        nearby_buf: &mut Vec<usize>,
        push_impulses: &mut [Vec2],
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
            let e = &mut self.entities[idx];
            e.death_timer += dt;
            let decay = self.stats.get(e.kind).decay_rate;
            e.resource_left = (e.resource_left - decay * dt).max(0.0);
            if e.resource_left <= 0.01 {
                e.resource_left = 0.0;
                e.is_carcass = false;
                e.is_skeleton_corpse = true;
                e.state = EntityState::Dying;
                e.death_timer = 0.0;
            }
            return;
        }

        let kind = self.entities[idx].kind;
        let owner = self.entities[idx].owner;

        // Watch Tower defensive fire
        if kind == UnitKind::WatchTower {
            if !self.entities[idx].is_completed() || self.entities[idx].attack_cooldown > 0.0 {
                return;
            }
            if self.config.bronze_age_combat_only && self.player(owner).age < Age::Bronze {
                return;
            }
            let st = self.stats_for(owner).get(kind).clone();
            let range = st.range;
            let atk = st.attack;
            let pos = self.entities[idx].pos;
            self.spatial.query_radius(pos, range + 1.5, nearby_buf);
            let mut best: Option<(EntityId, Vec2, f32)> = None;
            for &other_idx in nearby_buf.iter() {
                let o = &self.entities[other_idx];
                if !self.is_hostile(owner, o.owner) || !o.is_alive_combat_target() {
                    continue;
                }
                let d = pos.distance(o.pos);
                if d <= range + self.stats.get(o.kind).radius
                    && best.is_none_or(|(_, _, bd)| d < bd)
                {
                    best = Some((o.id, o.pos, d));
                }
            }
            if let Some((tid, tpos, _)) = best {
                let tower_id = self.entities[idx].id;
                self.entities[idx].attack_cooldown = st.reload_time;
                projectiles.push(PendingProj {
                    owner,
                    attacker: tower_id,
                    start: pos + Vec2::new(0.0, -0.5),
                    target_pos: tpos,
                    target_id: tid,
                    damage: atk,
                    slp_id: st.projectile_slp,
                    src_master,
                });
            }
            return;
        }

        if !kind.is_mobile() {
            return;
        }

        let state = self.entities[idx].state.clone();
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
                let reached = self.step_along_path(
                    idx,
                    goal,
                    true,
                    nearby_buf,
                    push_impulses,
                );
                if reached {
                    self.entities[idx].state = EntityState::Idle;
                    self.entities[idx].path.clear();
                    if kind == UnitKind::Villager {
                        self.entities[idx].villager_action = VillagerAction::Idle;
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
                    let tpos = self.entity(enemy_id).map(|e| e.pos).unwrap_or(pos);
                    let st = self.stats_for(owner).get(kind).clone();
                    let t_rad = self
                        .entity(enemy_id)
                        .map(|e| self.stats.get(e.kind).radius)
                        .unwrap_or(0.3);
                    let (eff_range, eff_reload, eff_atk) =
                        self.effective_combat_params(owner, kind, &st);
                    let reach = if st.is_ranged {
                        eff_range + t_rad
                    } else {
                        st.radius + t_rad + 0.55
                    };
                    let dist = pos.distance(tpos);
                    if dist <= reach {
                        let tgt_ang = angle_between(pos, tpos);
                        let e = &mut self.entities[idx];
                        e.facing_angle = move_angle_toward(e.facing_angle, tgt_ang, 18.0 * self.clock.dt);
                        brake_vel(&mut e.vel, dt);
                        if e.attack_cooldown <= 0.0 {
                            e.attack_cooldown = eff_reload;
                            if st.is_ranged {
                                projectiles.push(PendingProj {
                                    owner,
                                    attacker: e.id,
                                    start: pos,
                                    target_pos: tpos,
                                    target_id: enemy_id,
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
                        self.step_toward(
                            idx,
                            tpos,
                            true,
                            nearby_buf,
                            push_impulses,
                        );
                    }
                } else {
                    let reached = self.step_along_path(
                        idx,
                        goal,
                        true,
                        nearby_buf,
                        push_impulses,
                    );
                    if reached {
                        self.entities[idx].state = EntityState::Idle;
                        self.entities[idx].path.clear();
                    }
                }
            }
            EntityState::AttackUnit(target_id) => {
                let Some(t_idx) = self.entity_index(target_id) else {
                    self.entities[idx].state = EntityState::Idle;
                    self.entities[idx].path.clear();
                    return;
                };
                if !self.entities[t_idx].is_alive_combat_target() {
                    // Target gone: the action ends; unit AI picks the next target when it
                    // next runs.
                    self.entities[idx].state = EntityState::Idle;
                    self.entities[idx].path.clear();
                    return;
                }

                let tpos = self.entities[t_idx].pos;
                let t_rad = self.stats.get(self.entities[t_idx].kind).radius;
                let st = self.stats_for(owner).get(kind).clone();
                let (eff_range, eff_reload, eff_atk) =
                    self.effective_combat_params(owner, kind, &st);
                let pos = self.entities[idx].pos;
                let reach = if st.is_ranged {
                    eff_range + t_rad
                } else {
                    st.radius + t_rad + 0.55
                };
                if pos.distance(tpos) <= reach {
                    let tgt_ang = angle_between(pos, tpos);
                    let e = &mut self.entities[idx];
                    e.path.clear();
                    e.facing_angle = move_angle_toward(e.facing_angle, tgt_ang, 18.0 * self.clock.dt);
                    brake_vel(&mut e.vel, dt);
                    if e.attack_cooldown <= 0.0 {
                        e.attack_cooldown = eff_reload;
                        if st.is_ranged {
                            projectiles.push(PendingProj {
                                owner,
                                attacker: e.id,
                                start: pos,
                                target_pos: tpos,
                                target_id,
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
                    if self.entities[idx].path.is_empty()
                        || self
                            .entities[idx]
                            .path
                            .back()
                            .is_some_and(|b| b.distance(tpos) > 1.5)
                    {
                        let p = find_path(&self.map, pos, tpos, 600);
                        self.entities[idx].path = VecDeque::from(p);
                    }
                    self.step_along_path(
                        idx,
                        tpos,
                        false,
                        nearby_buf,
                        push_impulses,
                    );
                }
            }
            EntityState::Gather {
                target,
                kind: res_kind,
                last_pos,
            } => {
                let t_opt = self.entity_index(target);
                if let Some(t_idx) = t_opt
                    && !self.entities[t_idx].is_dying()
                {
                    let t_pos = self.entities[t_idx].pos;
                    let t_kind = self.entities[t_idx].kind;
                    let t_is_carcass = self.entities[t_idx].is_carcass;
                    let t_is_felled = self.entities[t_idx].is_felled;
                    let t_hp = self.entities[t_idx].hp;
                    let t_rad = self.stats.get(t_kind).radius;
                    let pos = self.entities[idx].pos;
                    let my_id = self.entities[idx].id;

                    // Enforce max 1 villager per Farm
                    if t_kind == UnitKind::Farm && self.is_farm_claimed_by_other(target, my_id)
                    {
                        if let Some(free_farm) =
                            self.find_nearest_unclaimed_farm(owner, pos, my_id)
                        {
                            let fp = self.entity(free_farm).unwrap().pos;
                            let p = find_path(&self.map, pos, fp, 600);
                            self.entities[idx].state = EntityState::Gather {
                                target: free_farm,
                                kind: UnitKind::Farm,
                                last_pos: fp,
                            };
                            self.entities[idx].path = VecDeque::from(p);
                            self.entities[idx].villager_role = VillagerRole::Farmer;
                            self.entities[idx].villager_action = VillagerAction::Walking;
                        } else {
                            self.entities[idx].state = EntityState::Idle;
                            self.entities[idx].villager_role = VillagerRole::Idle;
                            self.entities[idx].villager_action = VillagerAction::Idle;
                        }
                        return;
                    }

                    // Hunt live wildlife first (Gazelle / Elephant / Lion)
                    if t_kind.is_wildlife() && !t_is_carcass && t_hp > 0.0 {
                        self.entities[idx].villager_role = VillagerRole::Hunter;
                        let hunt_range = 2.6 + t_rad;
                        if pos.distance(t_pos) <= hunt_range {
                            let tgt_ang = angle_between(pos, t_pos);
                            let e = &mut self.entities[idx];
                            e.path.clear();
                            e.facing_angle =
                                move_angle_toward(e.facing_angle, tgt_ang, 18.0 * self.clock.dt);
                            brake_vel(&mut e.vel, dt);
                            e.villager_action = VillagerAction::Proceeding;
                            if e.attack_cooldown <= 0.0 {
                                e.attack_cooldown = 1.25;
                                projectiles.push(PendingProj {
                                    owner,
                                    attacker: my_id,
                                    start: pos,
                                    target_pos: t_pos,
                                    target_id: target,
                                    damage: 4.5,
                                    slp_id: 243,
                                    src_master: VillagerRole::Hunter.dat_id(),
                                });
                            }
                        } else {
                            self.entities[idx].villager_action = VillagerAction::Walking;
                            if self.entities[idx].path.is_empty()
                                || self
                                    .entities[idx]
                                    .path
                                    .back()
                                    .is_some_and(|b| b.distance(t_pos) > 1.5)
                            {
                                let p = find_path(&self.map, pos, t_pos, 600);
                                self.entities[idx].path = VecDeque::from(p);
                            }
                            self.step_along_path(
                                idx,
                                t_pos,
                                false,
                                nearby_buf,
                                push_impulses,
                            );
                        }
                        return;
                    }

                    // Harvest resource node, felled tree, or animal carcass
                    let my_r = self.stats.get(kind).radius;
                    let extent = Self::resource_extent(t_kind, t_rad);
                    let at_work = if t_kind == UnitKind::Farm {
                        pos.distance(t_pos) <= t_rad + 0.95
                    } else {
                        let gap = box_gap(pos, my_r, t_pos, extent);
                        gap <= WORK_TOUCH_GAP
                            || (gap < BLOCKED_ARRIVE_GAP
                                && self.entities[idx].work_contact == Some(target))
                    };
                    if at_work {
                        let tgt_ang = angle_between(pos, t_pos);
                        let e = &mut self.entities[idx];
                        e.path.clear();
                        e.facing_angle =
                            move_angle_toward(e.facing_angle, tgt_ang, 18.0 * self.clock.dt);
                        brake_vel(&mut e.vel, dt);
                        e.villager_role = role_for_target(t_kind);
                        let work = self.stats_for(owner).work;

                        // Standing Tree must be felled before wood can be gathered
                        if t_kind == UnitKind::Tree && !t_is_felled {
                            self.entities[idx].villager_action = VillagerAction::Proceeding;
                            self.entities[t_idx].hp -= 6.5 * self.clock.dt;
                            if self.entities[t_idx].hp <= 0.0 {
                                self.entities[t_idx].hp = 0.0;
                                self.entities[t_idx].is_felled = true;
                            }
                            return;
                        }

                        self.entities[idx].villager_action = if t_kind == UnitKind::Tree
                            || t_is_carcass
                        {
                            VillagerAction::Working
                        } else {
                            VillagerAction::Proceeding
                        };

                        let Some(res_type) = t_kind.resource_yield() else {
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
                        // (after civ effects), `RGE_Action_Gather` state 7.
                        let wr = work.for_resource(res_type, from_hunt, t_kind == UnitKind::Farm);
                        let cap = wr.capacity;
                        let need = (cap - self.entities[idx].carry_amount).max(0.0);
                        let rate = wr.rate * self.clock.dt;
                        let avail = self.entities[t_idx].resource_left;
                        let taken = rate.min(need).min(avail);
                        self.entities[t_idx].resource_left -= taken;
                        self.entities[idx].carry_amount += taken;

                        let depleted = self.entities[t_idx].resource_left <= 0.01;
                        if depleted {
                            self.entities[t_idx].resource_left = 0.0;
                            self.entities[t_idx].hp = 0.0;
                            self.entities[t_idx].state = EntityState::Dying;
                            if self.entities[t_idx].is_carcass {
                                self.entities[t_idx].is_carcass = false;
                                self.entities[t_idx].is_skeleton_corpse = true;
                                self.entities[t_idx].death_timer = 0.0;
                            } else {
                                self.entities[t_idx].death_timer = 1.5;
                            }
                        }

                        if self.entities[idx].carry_amount >= cap - 0.05
                            || (depleted && self.entities[idx].carry_amount > 0.1)
                        {
                            if let Some(drop_id) =
                                self.find_nearest_dropoff(owner, pos, res_type, from_hunt)
                            {
                                let drop_pos = self.entity(drop_id).unwrap().pos;
                                let p = find_path(&self.map, pos, drop_pos, 700);
                                self.entities[idx].state = EntityState::ReturnResource {
                                    dropoff: drop_id,
                                    return_to: if depleted { None } else { Some(target) },
                                    res_kind: Some(t_kind),
                                    res_pos: t_pos,
                                    from_hunt,
                                };
                                self.entities[idx].path = VecDeque::from(p);
                                self.entities[idx].villager_action = VillagerAction::Carrying;
                            } else {
                                self.entities[idx].state = EntityState::Idle;
                                self.entities[idx].villager_action = VillagerAction::Idle;
                            }
                        } else if depleted {
                            if let Some(next_id) =
                                self.find_nearest_resource(owner, t_pos, t_kind, 14.0)
                            {
                                let np = self.entity(next_id).unwrap().pos;
                                let p = find_path(&self.map, pos, np, 600);
                                self.entities[idx].state = EntityState::Gather {
                                    target: next_id,
                                    kind: t_kind,
                                    last_pos: np,
                                };
                                self.entities[idx].path = VecDeque::from(p);
                                self.entities[idx].villager_action = VillagerAction::Walking;
                            } else {
                                self.entities[idx].state = EntityState::Idle;
                                self.entities[idx].villager_role = VillagerRole::Idle;
                                self.entities[idx].villager_action = VillagerAction::Idle;
                            }
                        }
                    } else {
                        self.entities[idx].villager_action = VillagerAction::Walking;
                        let goal = if t_kind == UnitKind::Farm {
                            t_pos
                        } else {
                            self.work_slot_for(idx, target, t_pos, extent, nearby_buf)
                        };
                        if self.entities[idx].path.is_empty() {
                            let p = find_path(&self.map, pos, goal, 700);
                            self.entities[idx].path = VecDeque::from(p);
                        }
                        let reached =
                            self.step_along_path(idx, goal, false, nearby_buf, push_impulses);
                        if t_kind != UnitKind::Farm {
                            let gap = box_gap(self.entities[idx].pos, my_r, t_pos, extent);
                            if gap < BLOCKED_ARRIVE_GAP
                                && (reached
                                    || self.entities[idx].stuck_ticks >= BLOCKED_ARRIVE_TICKS)
                            {
                                self.entities[idx].work_contact = Some(target);
                            }
                        }
                    }
                } else {
                    let pos = self.entities[idx].pos;
                    if let Some(next_id) =
                        self.find_nearest_resource(owner, last_pos, res_kind, 16.0)
                    {
                        let np = self.entity(next_id).unwrap().pos;
                        let p = find_path(&self.map, pos, np, 600);
                        self.entities[idx].state = EntityState::Gather {
                            target: next_id,
                            kind: res_kind,
                            last_pos: np,
                        };
                        self.entities[idx].path = VecDeque::from(p);
                        self.entities[idx].villager_action = VillagerAction::Walking;
                    } else {
                        self.entities[idx].state = EntityState::Idle;
                        self.entities[idx].villager_role = VillagerRole::Idle;
                        self.entities[idx].villager_action = VillagerAction::Idle;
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
                self.entities[idx].work_slot = None;
                self.entities[idx].work_contact = None;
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
                        let p = find_path(&self.map, pos, dp, 700);
                        self.entities[idx].state = EntityState::ReturnResource {
                            dropoff: new_drop,
                            return_to,
                            res_kind,
                            res_pos,
                            from_hunt,
                        };
                        self.entities[idx].path = VecDeque::from(p);
                    } else {
                        self.entities[idx].state = EntityState::Idle;
                        self.entities[idx].villager_role = VillagerRole::Idle;
                        self.entities[idx].villager_action = VillagerAction::Idle;
                    }
                    return;
                };

                let dpos = self.entities[di].pos;
                let drad = self.stats.get(self.entities[di].kind).radius;
                if pos.distance(dpos) <= drad + 1.05 {
                    if let Some(rt) = self.entities[idx].carry_type {
                        let amt = self.entities[idx].carry_amount;
                        self.player_mut(owner).resources.add(rt, amt);
                    }
                    self.entities[idx].carry_amount = 0.0;
                    self.entities[idx].carry_type = None;

                    let next_target = return_to
                        .filter(|&rid| {
                            self.entity(rid)
                                .is_some_and(|r| !r.is_dying() && r.resource_left > 0.0)
                        })
                        .or_else(|| {
                            res_kind.and_then(|rk| {
                                self.find_nearest_resource(owner, res_pos, rk, 16.0)
                            })
                        });

                    if let Some(tid) = next_target {
                        let tp = self.entity(tid).unwrap().pos;
                        let tk = self.entity(tid).unwrap().kind;
                        let p = find_path(&self.map, pos, tp, 700);
                        self.entities[idx].state = EntityState::Gather {
                            target: tid,
                            kind: tk,
                            last_pos: tp,
                        };
                        self.entities[idx].path = VecDeque::from(p);
                        self.entities[idx].villager_role = role_for_target(tk);
                        self.entities[idx].villager_action = VillagerAction::Walking;
                    } else {
                        self.entities[idx].state = EntityState::Idle;
                        self.entities[idx].villager_role = VillagerRole::Idle;
                        self.entities[idx].villager_action = VillagerAction::Idle;
                    }
                } else {
                    if self.entities[idx].path.is_empty() {
                        let p = find_path(&self.map, pos, dpos, 700);
                        self.entities[idx].path = VecDeque::from(p);
                    }
                    self.step_along_path(
                        idx,
                        dpos,
                        false,
                        nearby_buf,
                        push_impulses,
                    );
                }
            }
            EntityState::Build(target_id) => {
                let Some(b_idx) = self.entity_index(target_id) else {
                    self.entities[idx].state = EntityState::Idle;
                    self.entities[idx].villager_role = VillagerRole::Idle;
                    self.entities[idx].villager_action = VillagerAction::Idle;
                    return;
                };
                if self.entities[b_idx].is_dying() {
                    self.entities[idx].state = EntityState::Idle;
                    self.entities[idx].villager_role = VillagerRole::Idle;
                    self.entities[idx].villager_action = VillagerAction::Idle;
                    return;
                }
                let bpos = self.entities[b_idx].pos;
                let bkind = self.entities[b_idx].kind;
                let brad = self.stats.get(bkind).radius;
                let pos = self.entities[idx].pos;

                let done_building = self.entities[b_idx].is_completed()
                    && self.entities[b_idx].hp >= self.entities[b_idx].max_hp;
                if done_building {
                    if bkind == UnitKind::Farm {
                        self.entities[idx].state = EntityState::Gather {
                            target: target_id,
                            kind: UnitKind::Farm,
                            last_pos: bpos,
                        };
                        self.entities[idx].villager_role = VillagerRole::Farmer;
                        self.entities[idx].villager_action = VillagerAction::Proceeding;
                    } else {
                        self.entities[idx].state = EntityState::Idle;
                        self.entities[idx].villager_role = VillagerRole::Idle;
                        self.entities[idx].villager_action = VillagerAction::Idle;
                    }
                    return;
                }

                if pos.distance(bpos) <= brad + 1.1 {
                    let tgt_ang = angle_between(pos, bpos);
                    let e = &mut self.entities[idx];
                    e.path.clear();
                    e.facing_angle =
                        move_angle_toward(e.facing_angle, tgt_ang, 18.0 * self.clock.dt);
                    brake_vel(&mut e.vel, dt);
                    e.villager_role = VillagerRole::Builder;
                    e.villager_action = VillagerAction::Proceeding;
                    let work_mult = self.stats_for(owner).work.build;
                    let btime = self.stats_for(owner).get(bkind).build_time_sec.max(4.0);
                    if self.entities[b_idx].build_progress < 1.0 {
                        let delta = (self.clock.dt * work_mult) / btime;
                        let next_p = (self.entities[b_idx].build_progress + delta).min(1.0);
                        self.entities[b_idx].build_progress = next_p;
                        self.entities[b_idx].hp = (self.entities[b_idx].hp
                            + self.entities[b_idx].max_hp * delta)
                            .min(self.entities[b_idx].max_hp);
                        if next_p >= 1.0 && bkind == UnitKind::Farm {
                            self.entities[idx].state = EntityState::Gather {
                                target: target_id,
                                kind: UnitKind::Farm,
                                last_pos: bpos,
                            };
                            self.entities[idx].villager_role = VillagerRole::Farmer;
                            self.entities[idx].villager_action = VillagerAction::Proceeding;
                        }
                    } else {
                        self.entities[b_idx].hp = (self.entities[b_idx].hp
                            + (self.entities[b_idx].max_hp / btime) * work_mult * self.clock.dt)
                            .min(self.entities[b_idx].max_hp);
                    }
                } else {
                    self.entities[idx].villager_role = VillagerRole::Builder;
                    self.entities[idx].villager_action = VillagerAction::Walking;
                    if self.entities[idx].path.is_empty() {
                        let p = find_path(&self.map, pos, bpos, 700);
                        self.entities[idx].path = VecDeque::from(p);
                    }
                    self.step_along_path(
                        idx,
                        bpos,
                        false,
                        nearby_buf,
                        push_impulses,
                    );
                }
            }
            EntityState::Dying => {}
        }
    }

    /// SC2-style idle ally push-aside and smooth deceleration to rest (not in the original).
    fn apply_push_aside(&mut self, push_impulses: &[Vec2]) {
        let count = push_impulses.len().min(self.entities.len());
        for idx in 0..count {
            if !self.entities[idx].is_idle()
                || !self.entities[idx].kind.is_mobile()
                || self.entities[idx].is_dying()
                || self.entities[idx].is_carcass
            {
                continue;
            }
            let max_speed = self.effective_move_speed(idx);
            let tile_r = self.stats.get(self.entities[idx].kind).radius.clamp(0.22, 0.36);
            let push = push_impulses[idx];
            if push.length_squared() > 1e-4 {
                let max_yield = max_speed * 0.78;
                let target_vel = if push.length() > max_yield {
                    push.normalize() * max_yield
                } else {
                    push
                };
                let old_vel = self.entities[idx].vel;
                let accel = max_speed * 10.0 * self.clock.dt;
                let dv = target_vel - old_vel;
                let new_vel = if dv.length() <= accel {
                    target_vel
                } else {
                    old_vel + dv.normalize() * accel
                };
                let old_pos = self.entities[idx].pos;
                let resolved =
                    resolve_tile_collision(&self.map, old_pos, old_pos + new_vel * self.clock.dt, tile_r);
                let actual_vel = (resolved - old_pos) / self.clock.dt;
                self.entities[idx].pos = resolved;
                self.entities[idx].vel = actual_vel;
                if actual_vel.length() > 0.35 {
                    let ang = actual_vel.y.atan2(actual_vel.x);
                    self.entities[idx].facing_angle =
                        move_angle_toward(self.entities[idx].facing_angle, ang, 10.0 * self.clock.dt);
                }
            } else if self.entities[idx].vel.length_squared() > 1e-5 {
                let old_vel = self.entities[idx].vel;
                let spd = old_vel.length();
                let decel = max_speed * 14.0 * self.clock.dt;
                let new_spd = (spd - decel).max(0.0);
                if new_spd < 0.05 {
                    self.entities[idx].vel = Vec2::ZERO;
                } else {
                    let new_vel = (old_vel / spd) * new_spd;
                    let old_pos = self.entities[idx].pos;
                    let resolved = resolve_tile_collision(
                        &self.map,
                        old_pos,
                        old_pos + new_vel * self.clock.dt,
                        tile_r,
                    );
                    self.entities[idx].pos = resolved;
                    self.entities[idx].vel = (resolved - old_pos) / self.clock.dt;
                }
            }
        }

    }

    fn flush_combat(&mut self, damages: Vec<PendingDmg>, projectiles: Vec<PendingProj>) {
        for d in damages {
            self.apply_damage(d.target, Some(d.attacker), d.amount, d.src_master);
        }
        for p in projectiles {
            let pid = self.next_proj_id;
            self.next_proj_id += 1;
            let seq = self.alloc_seq();
            let dist = p.start.distance(p.target_pos).max(0.5);
            // New objects go to the head of the owner's list (`RGE_Object_List::add_node`),
            // so they are not updated until the next step.
            self.projectiles.push(Projectile {
                id: pid,
                seq,
                owner: p.owner,
                attacker: Some(p.attacker),
                start: p.start,
                pos: p.start,
                prev_pos: p.start,
                target_pos: p.target_pos,
                target_entity: Some(p.target_id),
                damage: p.damage,
                src_master: p.src_master,
                speed: 14.0,
                progress: 0.0,
                arc_height: (dist * 0.12).clamp(0.15, 1.1),
                slp_id: p.slp_id,
            });
        }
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

    /// One missile's update within its owner's pass. Hits apply immediately.
    fn update_projectile(&mut self, i: usize) {
        let dt = self.clock.dt;
        let pr = &mut self.projectiles[i];
        if pr.progress >= 1.0 {
            return;
        }
        pr.prev_pos = pr.pos;
        if let Some(tid) = pr.target_entity
            && let Some(&idx) = self.id_to_index.get(&tid)
            && self.entities[idx].is_alive_combat_target()
        {
            pr.target_pos = self.entities[idx].pos;
        }
        let total_dist = pr.start.distance(pr.target_pos).max(0.25);
        pr.progress += (pr.speed * dt) / total_dist;
        let p = pr.progress.clamp(0.0, 1.0);
        pr.pos = pr.start.lerp(pr.target_pos, p);
        if pr.progress >= 1.0
            && let Some(id) = pr.target_entity
        {
            let (attacker, dmg, src) = (pr.attacker, pr.damage, pr.src_master);
            self.apply_damage(id, attacker, dmg, src);
        }
    }

    /// `RGE_Combat_Object::calculateDamage`: for each weapon `(class, value)` of the
    /// attacker, subtract the target's armor of that class (or `base_armor`), keep positive
    /// parts. Terrain (`defense_terrain_bonus`) and height (`calc_attack_modifier`)
    /// multipliers are 1 here (the engine has no elevation). `None` without DAT masters.
    fn calc_damage(&self, src_owner: PlayerId, src_master: i16, t_idx: usize) -> Option<f32> {
        let at = self.tech.get(src_owner.0 as usize)?.master(src_master)?;
        let t = &self.entities[t_idx];
        let tt = self.tech.get(t.owner.0 as usize)?.master(Self::master_id(t))?;
        let base = tt.combat_ext.base_armor as i32;
        let mut total = 0.0f32;
        for &(class, value) in &at.attacks {
            let mut armor = base;
            for a in &tt.armors {
                if a.0 == class {
                    armor = a.1 as i32;
                }
            }
            let d = (value as i32 - armor) as f32;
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
            .and_then(|o| self.calc_damage(o, src_master, t_idx))
            .unwrap_or_else(|| raw_damage - self.stats_for(t_owner).get(tk).armor)
            // `TRIBE_Combat_Object::damage`: every hit takes at least 1 HP.
            .max(1.0);
        let _ = t_owner;
        self.entities[t_idx].hp -= dmg;
        self.entities[t_idx].hit_flash = 1.0;

        if self.entities[t_idx].hp <= 0.0 {
            self.entities[t_idx].hp = 0.0;
            if tk.is_wildlife() {
                self.entities[t_idx].is_carcass = true;
                self.entities[t_idx].is_skeleton_corpse = false;
                self.entities[t_idx].death_timer = 0.0;
                self.entities[t_idx].vel = Vec2::ZERO;
                self.entities[t_idx].wildlife_aggro = None;
                self.entities[t_idx].state = EntityState::Idle;
                self.entities[t_idx].path.clear();
            } else {
                self.entities[t_idx].state = EntityState::Dying;
                self.entities[t_idx].death_timer = 0.0;
                self.entities[t_idx].path.clear();
            }
        } else if let Some(atk_id) = attacker_id {
            // `RGE_Combat_Object::damage` → `notify(UNIT_AI_NOTIFY_ATTACKED)`: the reaction
            // happens when the victim's unit AI next runs.
            self.entities[t_idx].notify.push(Notify::Attacked { attacker: atk_id });
        }
    }

    /// `UnitAIModule::processNotify(ATTACKED)` (simplified to the engine's existing rules).
    fn ai_on_attacked(&mut self, t_idx: usize, atk_id: EntityId, herd_buf: &mut Vec<usize>) {
        let tk = self.entities[t_idx].kind;
        if tk == UnitKind::Elephant || tk == UnitKind::Lion {
            // Elephant lures onto whichever unit hit it!
            self.entities[t_idx].wildlife_aggro = Some(atk_id);
            self.entities[t_idx].aggro_timer = 14.0;
            self.entities[t_idx].state = EntityState::AttackUnit(atk_id);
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
                let path = find_path(&self.map, v_pos, flee_goal, 250);
                self.entities[t_idx].state = EntityState::Move(flee_goal);
                self.entities[t_idx].path = VecDeque::from(path);
                self.entities[t_idx].move_group_id = 0;
                self.entities[t_idx].flee_cooldown = 2.2;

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
                        let gp = find_path(&self.map, g_pos, g_goal, 250);
                        self.entities[oi].state = EntityState::Move(g_goal);
                        self.entities[oi].path = VecDeque::from(gp);
                        self.entities[oi].move_group_id = 0;
                        self.entities[oi].flee_cooldown = 1.8;
                    }
                }
                *herd_buf = herd;
            }
        } else if self.entities[t_idx].is_idle() && tk.is_military() {
            self.entities[t_idx].state = EntityState::AttackUnit(atk_id);
        }
    }

    /// Half-extent used for gather contact. Trees, bushes and mines also block their whole
    /// tile, so a gatherer can get no closer than the tile edge.
    fn resource_extent(kind: UnitKind, radius: f32) -> f32 {
        if kind.is_gaia_resource() { radius.max(0.5) } else { radius }
    }

    /// Another own villager gathering `target` holds or is heading to `spot`.
    fn work_spot_taken(&self, idx: usize, target: EntityId, spot: Vec2, nearby: &[usize]) -> bool {
        let me = &self.entities[idx];
        nearby.iter().any(|&oi| {
            let o = &self.entities[oi];
            oi != idx
                && o.owner == me.owner
                && matches!(o.state, EntityState::Gather { target: t, .. } if t == target)
                && (o.pos.distance(spot) < 0.45
                    || o.work_slot.is_some_and(|(t, s)| t == target && s.distance(spot) < 0.3))
        })
    }

    /// Picks (and remembers) a free spot on the resource's perimeter so gatherers spread
    /// around it instead of queueing behind each other at its centre.
    fn work_slot_for(
        &mut self,
        idx: usize,
        target: EntityId,
        t_pos: Vec2,
        extent: f32,
        nearby_buf: &mut Vec<usize>,
    ) -> Vec2 {
        let tile_r = self.stats.get(self.entities[idx].kind).radius.clamp(0.22, 0.36);
        let half = extent + tile_r + 0.03;
        // Gatherers heading here from afar are not in this query, so a spot can be picked
        // twice; the loser re-picks once it gets close and sees the spot taken.
        self.spatial.query_radius(t_pos, half + 1.0, nearby_buf);
        if let Some((t, s)) = self.entities[idx].work_slot
            && t == target
            && !self.work_spot_taken(idx, target, s, nearby_buf)
        {
            return s;
        }
        let pos = self.entities[idx].pos;
        let per_side = ((2.0 * half / WORK_SLOT_SPACING).ceil() as usize).max(2);
        let step = 2.0 * half / per_side as f32;
        let mut best: Option<(f32, Vec2)> = None;
        for side in 0..4 {
            for i in 0..per_side {
                let along = -half + i as f32 * step;
                let off = match side {
                    0 => Vec2::new(along, -half),
                    1 => Vec2::new(half, along),
                    2 => Vec2::new(-along, half),
                    _ => Vec2::new(-half, -along),
                };
                let spot = t_pos + off;
                if !self.map.is_walkable(spot.x.floor() as i32, spot.y.floor() as i32) {
                    continue;
                }
                let taken = self.work_spot_taken(idx, target, spot, nearby_buf);
                let score = pos.distance(spot) + if taken { 4.0 } else { 0.0 };
                if best.is_none_or(|(b, _)| score < b) {
                    best = Some((score, spot));
                }
            }
        }
        let spot = best.map_or(t_pos, |(_, s)| s);
        if self.entities[idx].work_slot.is_none_or(|(t, s)| t != target || s != spot) {
            self.entities[idx].work_slot = Some((target, spot));
            self.entities[idx].path.clear();
        }
        spot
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

    fn is_blocked_by_arrived_groupmates(
        &mut self,
        idx: usize,
        fallback_goal: Vec2,
        nearby_buf: &mut Vec<usize>,
    ) -> bool {
        let my_gid = self.entities[idx].move_group_id;
        if my_gid == 0 {
            return false;
        }
        let pos = self.entities[idx].pos;
        let my_r = self.stats.get(self.entities[idx].kind).radius;
        let my_goal_dist = pos.distance(fallback_goal);
        self.spatial.query_radius(pos, 1.45, nearby_buf);
        for &oi in nearby_buf.iter() {
            if oi == idx {
                continue;
            }
            let o = &self.entities[oi];
            if o.is_dying()
                || o.is_carcass
                || !o.kind.is_mobile()
                || o.move_group_id != my_gid
                || !o.is_idle()
            {
                continue;
            }
            let o_r = self.stats.get(o.kind).radius;
            let reach = (my_r + o_r) * 1.45;
            if pos.distance(o.pos) <= reach
                && (o.pos.distance(fallback_goal) < my_goal_dist + 0.05 || my_goal_dist <= 0.75)
            {
                return true;
            }
        }
        false
    }

    fn step_along_path(
        &mut self,
        idx: usize,
        fallback_goal: Vec2,
        is_group_move: bool,
        nearby_buf: &mut Vec<usize>,
        push_impulses: &mut [Vec2],
    ) -> bool {
        let pos = self.entities[idx].pos;
        let had_path = !self.entities[idx].path.is_empty();

        // Lookahead corner-rounding: cut intermediate corners early when clear LOS opens up
        while self.entities[idx].path.len() >= 2 {
            let wp0 = self.entities[idx].path[0];
            let wp1 = self.entities[idx].path[1];
            if pos.distance(wp0) <= 0.35
                || (pos.distance(wp0) <= 1.25
                    && has_line_of_sight(&self.map, pos, wp1, PATH_CLEARANCE))
            {
                self.entities[idx].path.pop_front();
            } else {
                break;
            }
        }
        if self.entities[idx].path.len() == 1
            && pos.distance(self.entities[idx].path[0]) <= 0.22
        {
            self.entities[idx].path.pop_front();
        }

        let (target_wp, is_final_goal) = match self.entities[idx].path.front().copied() {
            Some(wp) => (wp, self.entities[idx].path.len() == 1),
            None => {
                if pos.distance(fallback_goal) <= 0.25 {
                    return true;
                }
                if is_group_move
                    && had_path
                    && !self
                        .map
                        .is_walkable(fallback_goal.x.floor() as i32, fallback_goal.y.floor() as i32)
                {
                    return true;
                }
                (fallback_goal, true)
            }
        };

        let blocked_by_group = is_group_move
            && is_final_goal
            && pos.distance(fallback_goal) <= 2.2
            && self.is_blocked_by_arrived_groupmates(idx, fallback_goal, nearby_buf);
        if blocked_by_group && self.entities[idx].stuck_ticks >= 3 {
            return true;
        }

        let moved_well = self.step_toward(
            idx,
            target_wp,
            is_final_goal,
            nearby_buf,
            push_impulses,
        );

        if blocked_by_group || !moved_well {
            self.entities[idx].stuck_ticks = self.entities[idx].stuck_ticks.saturating_add(1);
            if !moved_well
                && !self.entities[idx].path.is_empty()
                && self.entities[idx].stuck_ticks >= 8
            {
                self.entities[idx].stuck_ticks = 0;
                let cur_pos = self.entities[idx].pos;
                let new_path = find_path(&self.map, cur_pos, fallback_goal, 500);
                self.entities[idx].path = VecDeque::from(new_path);
            }
        } else {
            self.entities[idx].stuck_ticks = 0;
        }

        let cur_pos = self.entities[idx].pos;
        if self.entities[idx].path.is_empty() {
            if cur_pos.distance(fallback_goal) <= 0.25 {
                return true;
            }
            if is_group_move
                && ((cur_pos.distance(fallback_goal) <= 1.0 && self.entities[idx].stuck_ticks >= 10)
                    || self.entities[idx].stuck_ticks >= 14)
            {
                return true;
            }
        }
        false
    }

    /// SC2-style continuous velocity + arrival damping + lightweight RVO/push-aside + circle-vs-tile sliding.
    /// Returns `true` when the unit made solid forward progress this tick.
    fn step_toward(
        &mut self,
        idx: usize,
        target: Vec2,
        is_final_goal: bool,
        nearby_buf: &mut Vec<usize>,
        push_impulses: &mut [Vec2],
    ) -> bool {
        let pos = self.entities[idx].pos;
        let kind = self.entities[idx].kind;
        let owner = self.entities[idx].owner;
        let max_speed = self.effective_move_speed(idx);
        let my_r = self.stats.get(kind).radius;
        let tile_r = my_r.clamp(0.22, 0.36);

        let to_target = target - pos;
        let dist = to_target.length();
        if dist < 1e-4 {
            return true;
        }
        let desired_dir = to_target / dist;
        let desired_speed = if is_final_goal && dist < 0.45 {
            max_speed * (dist / 0.45).clamp(0.20, 1.0)
        } else {
            max_speed
        };
        let desired_vel = desired_dir * desired_speed;
        let right_perp = Vec2::new(desired_dir.y, -desired_dir.x);

        let mut avoid = Vec2::ZERO;
        self.spatial.query_radius(pos, my_r + 1.35, nearby_buf);
        for &oi in nearby_buf.iter() {
            if oi == idx {
                continue;
            }
            let o = &self.entities[oi];
            if !o.kind.is_mobile() || o.is_dying() || o.is_carcass {
                continue;
            }
            // Own units standing at work (gathering, building) do not block (engine choice;
            // the original hard-blocks them via the obstruction map).
            if o.owner == owner && o.is_stationary_worker() {
                continue;
            }
            let o_pos = o.pos;
            let o_vel = o.vel;
            let o_owner = o.owner;
            let o_idle = o.is_idle();
            let o_r = self.stats.get(o.kind).radius;
            let min_sep = (my_r + o_r) * 1.08;
            let rel_pos = o_pos - pos;
            let d_sq = rel_pos.length_squared();
            let d = d_sq.sqrt();

            if d < min_sep {
                let away = if d > 1e-4 {
                    -rel_pos / d
                } else {
                    let a = ((idx.wrapping_mul(73) ^ oi.wrapping_mul(31)) % 16) as f32
                        * (std::f32::consts::TAU / 16.0);
                    Vec2::new(a.cos(), a.sin())
                };
                let pen = (min_sep - d) / min_sep;
                avoid += away * (max_speed * (0.65 + 1.35 * pen));

                if o_owner == owner && o_idle {
                    let cross = desired_dir.x * rel_pos.y - desired_dir.y * rel_pos.x;
                    let perp = if cross >= 0.0 {
                        Vec2::new(-desired_dir.y, desired_dir.x)
                    } else {
                        Vec2::new(desired_dir.y, -desired_dir.x)
                    };
                    let push_dir = (perp * 0.7 + (-away) * 0.3).normalize_or_zero();
                    push_impulses[oi] += push_dir * (max_speed * 0.85 * (0.45 + pen));
                }
            } else if d < min_sep + 0.95 {
                let rel_vel = desired_vel - o_vel;
                let rv_sq = rel_vel.length_squared();
                if rv_sq > 1e-4 {
                    let ttc = rel_pos.dot(rel_vel) / rv_sq;
                    if ttc > 0.0 && ttc < 0.70 {
                        let closest = rel_pos - rel_vel * ttc;
                        let cdist = closest.length();
                        if cdist < min_sep * 1.12 {
                            let side = if closest.length_squared() > 1e-4 {
                                -closest.normalize()
                            } else {
                                right_perp
                            };
                            let lateral = if side.dot(desired_dir) < -0.7 {
                                right_perp
                            } else {
                                (side + right_perp * 0.35).normalize_or_zero()
                            };
                            let weight =
                                (1.0 - ttc / 0.70) * (1.0 - cdist / (min_sep * 1.12));
                            avoid += lateral * (max_speed * 0.85 * weight);

                            if o_owner == owner && o_idle && d < min_sep * 1.5 {
                                let cross =
                                    desired_dir.x * rel_pos.y - desired_dir.y * rel_pos.x;
                                let yield_dir = if cross >= 0.0 {
                                    Vec2::new(-desired_dir.y, desired_dir.x)
                                } else {
                                    Vec2::new(desired_dir.y, -desired_dir.x)
                                };
                                push_impulses[oi] += yield_dir * (max_speed * 0.55 * weight);
                            }
                        }
                    }
                }
            }
        }

        let max_avoid = max_speed * 1.15;
        if avoid.length() > max_avoid {
            avoid = avoid.normalize() * max_avoid;
        }
        let mut target_vel = desired_vel + avoid;
        if target_vel.length() > max_speed {
            target_vel = target_vel.normalize() * max_speed;
        }

        let old_vel = self.entities[idx].vel;
        let max_dv = max_speed * 11.5 * self.clock.dt;
        let dv = target_vel - old_vel;
        let new_vel = if dv.length() <= max_dv {
            target_vel
        } else {
            old_vel + dv.normalize() * max_dv
        };

        let desired_pos = pos + new_vel * self.clock.dt;
        let resolved = resolve_tile_collision(&self.map, pos, desired_pos, tile_r);
        let actual_delta = resolved - pos;
        let actual_vel = actual_delta / self.clock.dt;

        self.entities[idx].pos = resolved;
        self.entities[idx].vel = actual_vel;

        if actual_vel.length_squared() > 0.04 {
            let target_ang = actual_vel.y.atan2(actual_vel.x);
            self.entities[idx].facing_angle =
                move_angle_toward(self.entities[idx].facing_angle, target_ang, 14.0 * self.clock.dt);
        }

        actual_delta.length() >= max_speed * self.clock.dt * 0.18
    }

    fn find_nearest_enemy(
        &self,
        owner: PlayerId,
        pos: Vec2,
        radius: f32,
        nearby_buf: &mut Vec<usize>,
    ) -> Option<EntityId> {
        self.spatial.query_radius(pos, radius, nearby_buf);
        let mut best: Option<(EntityId, f32)> = None;
        for &oi in nearby_buf.iter() {
            let o = &self.entities[oi];
            if !self.is_hostile(owner, o.owner) || !o.is_alive_combat_target() {
                continue;
            }
            let d = pos.distance(o.pos);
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

    fn find_nearest_resource(
        &self,
        owner: PlayerId,
        pos: Vec2,
        kind: UnitKind,
        max_radius: f32,
    ) -> Option<EntityId> {
        let mut best: Option<(EntityId, f32)> = None;
        for e in &self.entities {
            if e.kind != kind || e.is_dying() || e.resource_left <= 0.0 {
                continue;
            }
            if kind == UnitKind::Farm && (e.owner != owner || !e.is_completed()) {
                continue;
            }
            let d = pos.distance(e.pos);
            if d <= max_radius && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((e.id, d));
            }
        }
        best.map(|(id, _)| id)
    }

    fn find_spawn_pos_around(&self, center: Vec2, footprint: (i32, i32)) -> Vec2 {
        let r_start = (footprint.0.max(footprint.1) as f32) * 0.5 + 0.6;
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

    /// Pushes mobile units out of a newly placed building footprint onto the nearest walkable perimeter tile.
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
            let r = self.stats.get(kind).radius.clamp(0.22, 0.36);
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
            if let Some((esc, _)) = best {
                self.entities[idx].pos = esc;
                self.entities[idx].vel = Vec2::ZERO;
                self.entities[idx].path.clear();
            }
        }
    }

    fn compute_group_goals(&self, valid: &[usize], tgt: Vec2) -> Vec<Vec2> {
        if valid.len() <= 1 {
            return vec![tgt; valid.len()];
        }
        let mut sum = Vec2::ZERO;
        for &idx in valid {
            sum += self.entities[idx].pos;
        }
        let center = sum / valid.len() as f32;
        let spread = valid
            .iter()
            .map(|&idx| self.entities[idx].pos.distance(center))
            .fold(0.0_f32, f32::max);
        let move_dist = center.distance(tgt);

        // SC2-style Magic Box: preserve spread formation over long moves, cluster cleanly on short clicks
        if spread >= 1.6 && move_dist > spread * 1.15 {
            return valid
                .iter()
                .map(|&idx| {
                    let cand = self.clamp_world(tgt + (self.entities[idx].pos - center));
                    if self.map.is_walkable(cand.x as i32, cand.y as i32) {
                        cand
                    } else {
                        tgt
                    }
                })
                .collect();
        }

        let slots: Vec<Vec2> = hex_formation_offsets(valid.len(), 0.78)
            .into_iter()
            .map(|off| {
                let s = self.clamp_world(tgt + off);
                if self.map.is_walkable(s.x as i32, s.y as i32) {
                    s
                } else {
                    tgt
                }
            })
            .collect();

        let mut order: Vec<usize> = (0..valid.len()).collect();
        order.sort_by(|&a, &b| {
            self.entities[valid[b]]
                .pos
                .distance_squared(center)
                .total_cmp(&self.entities[valid[a]].pos.distance_squared(center))
                .then_with(|| self.entities[valid[a]].id.cmp(&self.entities[valid[b]].id))
        });

        let mut used = vec![false; slots.len()];
        let mut goals = vec![tgt; valid.len()];
        for ui in order {
            let u_pos = self.entities[valid[ui]].pos;
            let mut best_si = 0usize;
            let mut best_d = f32::MAX;
            for (si, &sp) in slots.iter().enumerate() {
                if used[si] {
                    continue;
                }
                let d = u_pos.distance_squared(sp);
                if d < best_d {
                    best_d = d;
                    best_si = si;
                }
            }
            used[best_si] = true;
            goals[ui] = slots[best_si];
        }
        goals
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
        for e in &self.entities {
            if should_remove(e) {
                removed_any = true;
                if e.kind.is_building() {
                    self.map.set_building_footprint(
                        e.building_tile,
                        e.kind.footprint(),
                        e.kind,
                        false,
                    );
                } else if e.kind.is_gaia_resource() {
                    self.map.set_blocked(e.pos.x as i32, e.pos.y as i32, false);
                }
                if e.train_queue
                    .iter()
                    .any(|j| matches!(j.kind, TrainJobKind::AdvanceAge(_)))
                {
                    let pidx = (e.owner.0 as usize).min(self.players.len().saturating_sub(1));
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
    }

    /// Removes entities for which `keep` is false and rebuilds the id index (scenario setup).
    pub fn retain_entities(&mut self, keep: impl FnMut(&Entity) -> bool) {
        self.entities.retain(keep);
        self.id_to_index.clear();
        for (i, e) in self.entities.iter().enumerate() {
            self.id_to_index.insert(e.id, i);
        }
    }

    fn recompute_pop_and_caps(&mut self) {
        for p in &mut self.players {
            p.pop = 0;
            p.pop_cap = 0;
        }
        let max_pop = self.config.pop_limit;
        for e in &self.entities {
            if e.owner.is_gaia() || e.is_dying() {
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

    fn update_fog(&mut self) {
        if self.config.reveal_mode == RevealMode::AllVisible {
            return;
        }
        let n = self.num_players();
        for pi in 1..=n {
            let pid = PlayerId(pi as u8);
            self.fog.begin_frame(pid, self.config.reveal_mode);
            let st = self.pstats.get(pi).unwrap_or(&self.stats);
            for e in &self.entities {
                if e.owner == pid && !e.is_dying() {
                    let los = st.get(e.kind).los;
                    self.fog.reveal_circle(pid, e.pos, los);
                }
            }
        }
    }

    fn check_winner(&mut self) {
        if self.clock.world_time_ms < 1000 || !self.had_opposing_teams {
            return;
        }
        let mut alive_players = Vec::new();
        for pi in 1..self.players.len() {
            let pid = PlayerId(pi as u8);
            let alive = self
                .entities
                .iter()
                .any(|e| e.owner == pid && !e.is_dying() && e.kind != UnitKind::Farm);
            if alive {
                alive_players.push((pid, self.players[pi].team));
            }
        }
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

        for e in &self.entities {
            if e.is_dying() {
                continue;
            }
            let obs = ObservedEntity {
                id: e.id,
                owner: e.owner,
                kind: e.kind,
                pos: e.pos,
                hp: e.hp,
                max_hp: e.max_hp,
                is_completed: e.is_completed(),
                is_idle: e.is_idle(),
                carry_type: e.carry_type,
                carry_amount: e.carry_amount,
                resource_left: e.resource_left,
            };
            if e.owner == player {
                own_entities.push(obs);
            } else if e.owner.is_gaia() {
                let fog_s = self.fog.state_at(player, e.pos.x as i32, e.pos.y as i32);
                if fog_s != FogState::Unexplored {
                    known_resources.push(obs);
                }
            } else {
                let fog_s = self.fog.state_at(player, e.pos.x as i32, e.pos.y as i32);
                if fog_s == FogState::Visible
                    || (e.kind.is_building() && fog_s == FogState::Explored)
                {
                    visible_enemies.push(obs);
                }
            }
        }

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
            fog: self.fog.grid(player).to_vec(),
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

#[inline]
fn brake_vel(vel: &mut Vec2, dt: f32) {
    let damp = (1.0 - 16.0 * dt).max(0.0);
    *vel *= damp;
    if vel.length_squared() < 0.01 {
        *vel = Vec2::ZERO;
    }
}

fn hex_formation_offsets(n: usize, spacing: f32) -> Vec<Vec2> {
    if n <= 1 {
        return vec![Vec2::ZERO; n];
    }
    let cols = (n as f32).sqrt().ceil() as usize;
    let rows = n.div_ceil(cols);
    let half_c = (cols as f32 - 1.0) * 0.5;
    let half_r = (rows as f32 - 1.0) * 0.5;
    let row_step = spacing * 0.866;
    (0..n)
        .map(|i| {
            let r = i / cols;
            let c = i % cols;
            let stagger = if r % 2 == 1 { 0.5 } else { 0.0 };
            Vec2::new(
                (c as f32 - half_c + stagger) * spacing,
                (r as f32 - half_r) * row_step,
            )
        })
        .collect()
}
