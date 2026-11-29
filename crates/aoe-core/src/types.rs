use crate::config::CivId;
use aoe_assets::DatFile;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const TICK_RATE: f32 = 30.0;
pub const TICK_DT: f32 = 1.0 / TICK_RATE;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PlayerId(pub u8);

impl PlayerId {
    pub const GAIA: Self = Self(0);
    pub const PLAYER1: Self = Self(1);
    pub const PLAYER2: Self = Self(2);

    pub fn is_gaia(self) -> bool {
        self.0 == 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EntityId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Age {
    Stone = 0,
    Tool = 1,
    Bronze = 2,
    Iron = 3,
}

impl Age {
    pub fn display_name(self) -> &'static str {
        match self {
            Age::Stone => "Stone Age",
            Age::Tool => "Tool Age",
            Age::Bronze => "Bronze Age",
            Age::Iron => "Iron Age",
        }
    }

    pub fn next(self) -> Option<Age> {
        match self {
            Age::Stone => Some(Age::Tool),
            Age::Tool => Some(Age::Bronze),
            Age::Bronze => Some(Age::Iron),
            Age::Iron => None,
        }
    }

    /// `PLAYER_ATTRIBUTE_CURRENT_AGE` (6): 1 Stone … 4 Iron, set by the age techs' effects.
    pub fn from_attribute(v: f32) -> Age {
        match v as i32 {
            i32::MIN..=1 => Age::Stone,
            2 => Age::Tool,
            3 => Age::Bronze,
            _ => Age::Iron,
        }
    }

    /// Fallback without DAT (DAT: techs 101 / 102 / 103).
    pub fn advance_food_cost(self) -> f32 {
        match self {
            Age::Stone => 500.0,
            Age::Tool => 800.0,
            Age::Bronze => 1000.0,
            Age::Iron => 0.0,
        }
    }

    pub fn research_ticks(self) -> u32 {
        match self {
            Age::Stone => 120 * (TICK_RATE as u32),
            Age::Tool => 140 * (TICK_RATE as u32),
            Age::Bronze => 160 * (TICK_RATE as u32),
            Age::Iron => 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ResourceType {
    Food,
    Wood,
    Gold,
    Stone,
}

impl ResourceType {
    pub fn name(self) -> &'static str {
        match self {
            ResourceType::Food => "Food",
            ResourceType::Wood => "Wood",
            ResourceType::Gold => "Gold",
            ResourceType::Stone => "Stone",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct Resources {
    pub food: f32,
    pub wood: f32,
    pub gold: f32,
    pub stone: f32,
}

impl Resources {
    pub fn starting() -> Self {
        Self {
            food: 200.0,
            wood: 200.0,
            gold: 50.0,
            stone: 150.0,
        }
    }

    pub fn can_afford(&self, cost: Resources) -> bool {
        self.food >= cost.food
            && self.wood >= cost.wood
            && self.gold >= cost.gold
            && self.stone >= cost.stone
    }

    pub fn spend(&mut self, cost: Resources) -> bool {
        if !self.can_afford(cost) {
            return false;
        }
        self.food -= cost.food;
        self.wood -= cost.wood;
        self.gold -= cost.gold;
        self.stone -= cost.stone;
        true
    }

    pub fn add(&mut self, res: ResourceType, amount: f32) {
        match res {
            ResourceType::Food => self.food += amount,
            ResourceType::Wood => self.wood += amount,
            ResourceType::Gold => self.gold += amount,
            ResourceType::Stone => self.stone += amount,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VillagerRole {
    Idle,
    Builder,
    Forager,
    Hunter,
    Lumberjack,
    Miner,
    Farmer,
}

impl VillagerRole {
    pub fn dat_id(self) -> i16 {
        match self {
            VillagerRole::Idle => 83,
            VillagerRole::Builder => 118,
            VillagerRole::Forager => 120,
            VillagerRole::Hunter => 122,
            VillagerRole::Lumberjack => 123,
            VillagerRole::Miner => 124,
            VillagerRole::Farmer => 259,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VillagerAction {
    Idle,
    Walking,
    Proceeding,
    Working,
    Carrying,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UnitKind {
    // Economy
    Villager,
    // Military
    Clubman,
    Axeman,
    Slinger,
    ShortSwordsman,
    Bowman,
    ChariotArcher,
    Scout,
    Chariot,
    Cavalry,
    ImprovedBowman,
    HorseArcher,
    ElephantArcher,
    WarElephant,
    Camel,
    Hoplite,
    StoneThrower,
    Ballista,
    /// Priest (125): converts and heals (`TRIBE_Action_Convert` / `TRIBE_Action_Heal`).
    Priest,
    // Buildings
    TownCenter,
    House,
    Barracks,
    Granary,
    StoragePit,
    ArcheryRange,
    Stable,
    Market,
    WatchTower,
    Farm,
    Academy,
    GovernmentCenter,
    SiegeWorkshop,
    Temple,
    /// `Wall_Small` (72); Medium / Fortified walls are copies into this master.
    Wall,
    // Gaia resources & wildlife
    Tree,
    BerryBush,
    GoldMine,
    StoneMine,
    Gazelle,
    Elephant,
    Lion,
    /// Gaia `Artifact_Ruins1` (158): captured by standing next to it (`TRIBE_Action_Artifact`).
    Ruins,
    /// Gaia `Artifact1` (159): a slow movable artifact, captured the same way.
    Artifact,
}

impl UnitKind {
    pub const ALL: [UnitKind; 43] = [
        UnitKind::Villager,
        UnitKind::Clubman,
        UnitKind::Axeman,
        UnitKind::Slinger,
        UnitKind::ShortSwordsman,
        UnitKind::Bowman,
        UnitKind::ChariotArcher,
        UnitKind::Scout,
        UnitKind::Chariot,
        UnitKind::Cavalry,
        UnitKind::ImprovedBowman,
        UnitKind::HorseArcher,
        UnitKind::ElephantArcher,
        UnitKind::WarElephant,
        UnitKind::Camel,
        UnitKind::Hoplite,
        UnitKind::StoneThrower,
        UnitKind::Ballista,
        UnitKind::Priest,
        UnitKind::TownCenter,
        UnitKind::House,
        UnitKind::Barracks,
        UnitKind::Granary,
        UnitKind::StoragePit,
        UnitKind::ArcheryRange,
        UnitKind::Stable,
        UnitKind::Market,
        UnitKind::WatchTower,
        UnitKind::Farm,
        UnitKind::Academy,
        UnitKind::GovernmentCenter,
        UnitKind::SiegeWorkshop,
        UnitKind::Temple,
        UnitKind::Wall,
        UnitKind::Tree,
        UnitKind::BerryBush,
        UnitKind::GoldMine,
        UnitKind::StoneMine,
        UnitKind::Gazelle,
        UnitKind::Elephant,
        UnitKind::Lion,
        UnitKind::Ruins,
        UnitKind::Artifact,
    ];

    pub fn display_name(self) -> &'static str {
        match self {
            UnitKind::Villager => "Villager",
            UnitKind::Clubman => "Clubman",
            UnitKind::Axeman => "Axeman",
            UnitKind::Slinger => "Slinger",
            UnitKind::ShortSwordsman => "Short Swordsman",
            UnitKind::Bowman => "Bowman",
            UnitKind::ChariotArcher => "Chariot Archer",
            UnitKind::Scout => "Scout",
            UnitKind::Chariot => "Chariot",
            UnitKind::Cavalry => "Cavalry",
            UnitKind::ImprovedBowman => "Improved Bowman",
            UnitKind::HorseArcher => "Horse Archer",
            UnitKind::ElephantArcher => "Elephant Archer",
            UnitKind::WarElephant => "War Elephant",
            UnitKind::Camel => "Camel Rider",
            UnitKind::Hoplite => "Hoplite",
            UnitKind::StoneThrower => "Stone Thrower",
            UnitKind::Ballista => "Ballista",
            UnitKind::Academy => "Academy",
            UnitKind::GovernmentCenter => "Government Center",
            UnitKind::SiegeWorkshop => "Siege Workshop",
            UnitKind::Priest => "Priest",
            UnitKind::Temple => "Temple",
            UnitKind::Wall => "Wall",
            UnitKind::TownCenter => "Town Center",
            UnitKind::House => "House",
            UnitKind::Barracks => "Barracks",
            UnitKind::Granary => "Granary",
            UnitKind::StoragePit => "Storage Pit",
            UnitKind::ArcheryRange => "Archery Range",
            UnitKind::Stable => "Stable",
            UnitKind::Market => "Market",
            UnitKind::WatchTower => "Watch Tower",
            UnitKind::Farm => "Farm",
            UnitKind::Tree => "Tree",
            UnitKind::BerryBush => "Berry Bush",
            UnitKind::GoldMine => "Gold Mine",
            UnitKind::StoneMine => "Stone Mine",
            UnitKind::Gazelle => "Gazelle",
            UnitKind::Elephant => "Elephant",
            UnitKind::Lion => "Lion",
            UnitKind::Ruins => "Ruins",
            UnitKind::Artifact => "Artifact",
        }
    }

    pub fn dat_id(self) -> i16 {
        match self {
            UnitKind::Villager => 83,
            UnitKind::Clubman => 73,
            UnitKind::Axeman => 74,
            UnitKind::Slinger => 347,
            UnitKind::ShortSwordsman => 75,
            UnitKind::Bowman => 4,
            UnitKind::ChariotArcher => 41,
            UnitKind::Scout => 299,
            UnitKind::Chariot => 40,
            UnitKind::Cavalry => 37,
            UnitKind::ImprovedBowman => 5,
            UnitKind::HorseArcher => 39,
            UnitKind::ElephantArcher => 25,
            UnitKind::WarElephant => 46,
            UnitKind::Camel => 338,
            UnitKind::Hoplite => 93,
            UnitKind::StoneThrower => 35,
            UnitKind::Ballista => 11,
            UnitKind::Academy => 0,
            UnitKind::GovernmentCenter => 82,
            UnitKind::SiegeWorkshop => 49,
            UnitKind::Priest => 125,
            UnitKind::Temple => 104,
            UnitKind::Wall => 72,
            UnitKind::TownCenter => 109,
            UnitKind::House => 70,
            UnitKind::Barracks => 12,
            UnitKind::Granary => 68,
            UnitKind::StoragePit => 103,
            UnitKind::ArcheryRange => 87,
            // Buildable master (tech 97 enables 101; Bronze Age copies Stable1 (86) into it).
            UnitKind::Stable => 101,
            UnitKind::Market => 84,
            UnitKind::WatchTower => 79,
            UnitKind::Farm => 50,
            UnitKind::Tree => 134,
            UnitKind::BerryBush => 59,
            UnitKind::GoldMine => 66,
            UnitKind::StoneMine => 102,
            UnitKind::Gazelle => 65,
            UnitKind::Elephant => 48,
            UnitKind::Lion => 126,
            UnitKind::Ruins => 158,
            UnitKind::Artifact => 159,
        }
    }

    pub fn is_building(self) -> bool {
        matches!(
            self,
            UnitKind::TownCenter
                | UnitKind::House
                | UnitKind::Barracks
                | UnitKind::Granary
                | UnitKind::StoragePit
                | UnitKind::ArcheryRange
                | UnitKind::Stable
                | UnitKind::Market
                | UnitKind::WatchTower
                | UnitKind::Farm
                | UnitKind::Academy
                | UnitKind::GovernmentCenter
                | UnitKind::SiegeWorkshop
                | UnitKind::Temple
                | UnitKind::Wall
        )
    }

    /// Object group 27 (`OBJECT_GROUP_WALL`).
    pub fn is_wall(self) -> bool {
        self == UnitKind::Wall
    }

    pub fn is_military(self) -> bool {
        matches!(
            self,
            UnitKind::Clubman
                | UnitKind::Axeman
                | UnitKind::Slinger
                | UnitKind::ShortSwordsman
                | UnitKind::Bowman
                | UnitKind::ChariotArcher
                | UnitKind::Scout
                | UnitKind::Chariot
                | UnitKind::Cavalry
                | UnitKind::ImprovedBowman
                | UnitKind::HorseArcher
                | UnitKind::ElephantArcher
                | UnitKind::WarElephant
                | UnitKind::Camel
                | UnitKind::Hoplite
                | UnitKind::StoneThrower
                | UnitKind::Ballista
        )
    }

    pub fn is_infantry(self) -> bool {
        matches!(
            self,
            UnitKind::Clubman | UnitKind::Axeman | UnitKind::ShortSwordsman | UnitKind::Hoplite
        )
    }

    pub fn is_cavalry(self) -> bool {
        matches!(self, UnitKind::Scout | UnitKind::Cavalry | UnitKind::Camel | UnitKind::WarElephant)
    }

    pub fn is_chariot(self) -> bool {
        matches!(self, UnitKind::Chariot | UnitKind::ChariotArcher)
    }

    pub fn is_archer(self) -> bool {
        matches!(
            self,
            UnitKind::Bowman
                | UnitKind::ImprovedBowman
                | UnitKind::ChariotArcher
                | UnitKind::HorseArcher
                | UnitKind::ElephantArcher
        )
    }

    pub fn is_siege(self) -> bool {
        matches!(self, UnitKind::StoneThrower | UnitKind::Ballista)
    }

    pub fn is_mobile(self) -> bool {
        matches!(
            self,
            UnitKind::Villager
                | UnitKind::Clubman
                | UnitKind::Axeman
                | UnitKind::Slinger
                | UnitKind::ShortSwordsman
                | UnitKind::Bowman
                | UnitKind::ChariotArcher
                | UnitKind::Scout
                | UnitKind::Chariot
                | UnitKind::Cavalry
                | UnitKind::ImprovedBowman
                | UnitKind::HorseArcher
                | UnitKind::ElephantArcher
                | UnitKind::WarElephant
                | UnitKind::Camel
                | UnitKind::Hoplite
                | UnitKind::StoneThrower
                | UnitKind::Ballista
                | UnitKind::Priest
                | UnitKind::Gazelle
                | UnitKind::Elephant
                | UnitKind::Lion
                | UnitKind::Artifact
        )
    }

    /// Object group 1 (`OBJECT_GROUP_ARTIFACT`): ruins and artifacts.
    pub fn is_artifact(self) -> bool {
        matches!(self, UnitKind::Ruins | UnitKind::Artifact)
    }

    pub fn is_wildlife(self) -> bool {
        matches!(self, UnitKind::Gazelle | UnitKind::Elephant | UnitKind::Lion)
    }

    pub fn is_gaia_resource(self) -> bool {
        matches!(
            self,
            UnitKind::Tree | UnitKind::BerryBush | UnitKind::GoldMine | UnitKind::StoneMine
        )
    }

    pub fn resource_yield(self) -> Option<ResourceType> {
        match self {
            UnitKind::Tree => Some(ResourceType::Wood),
            UnitKind::BerryBush
            | UnitKind::Farm
            | UnitKind::Gazelle
            | UnitKind::Elephant
            | UnitKind::Lion => Some(ResourceType::Food),
            UnitKind::GoldMine => Some(ResourceType::Gold),
            UnitKind::StoneMine => Some(ResourceType::Stone),
            _ => None,
        }
    }

    pub fn footprint(self) -> (i32, i32) {
        match self {
            UnitKind::TownCenter
            | UnitKind::Barracks
            | UnitKind::Granary
            | UnitKind::StoragePit
            | UnitKind::ArcheryRange
            | UnitKind::Stable
            | UnitKind::Market
            | UnitKind::Farm
            | UnitKind::Academy
            | UnitKind::GovernmentCenter
            | UnitKind::SiegeWorkshop
            | UnitKind::Temple => (3, 3),
            UnitKind::House | UnitKind::WatchTower => (2, 2),
            _ => (1, 1),
        }
    }

    pub fn required_age(self) -> Age {
        match self {
            UnitKind::Villager
            | UnitKind::Clubman
            | UnitKind::TownCenter
            | UnitKind::House
            | UnitKind::Barracks
            | UnitKind::Granary
            | UnitKind::StoragePit
            | UnitKind::Farm => Age::Stone,
            UnitKind::Axeman
            | UnitKind::Slinger
            | UnitKind::Bowman
            | UnitKind::Scout
            | UnitKind::ArcheryRange
            | UnitKind::Stable
            | UnitKind::Market
            | UnitKind::WatchTower
            | UnitKind::Wall => Age::Tool,
            UnitKind::ShortSwordsman
            | UnitKind::ChariotArcher
            | UnitKind::Chariot
            | UnitKind::Cavalry
            | UnitKind::ImprovedBowman
            | UnitKind::Camel
            | UnitKind::Academy
            | UnitKind::GovernmentCenter
            | UnitKind::SiegeWorkshop
            | UnitKind::Temple
            | UnitKind::Priest => Age::Bronze,
            UnitKind::HorseArcher
            | UnitKind::ElephantArcher
            | UnitKind::WarElephant
            | UnitKind::Hoplite
            | UnitKind::StoneThrower
            | UnitKind::Ballista => Age::Iron,
            _ => Age::Stone,
        }
    }

    pub fn train_location(self) -> Option<UnitKind> {
        match self {
            UnitKind::Villager => Some(UnitKind::TownCenter),
            UnitKind::Clubman | UnitKind::Axeman | UnitKind::Slinger | UnitKind::ShortSwordsman => {
                Some(UnitKind::Barracks)
            }
            UnitKind::Bowman
            | UnitKind::ImprovedBowman
            | UnitKind::ChariotArcher
            | UnitKind::HorseArcher
            | UnitKind::ElephantArcher => Some(UnitKind::ArcheryRange),
            UnitKind::Scout
            | UnitKind::Chariot
            | UnitKind::Cavalry
            | UnitKind::WarElephant
            | UnitKind::Camel => Some(UnitKind::Stable),
            UnitKind::Hoplite => Some(UnitKind::Academy),
            UnitKind::StoneThrower | UnitKind::Ballista => Some(UnitKind::SiegeWorkshop),
            UnitKind::Priest => Some(UnitKind::Temple),
            _ => None,
        }
    }

    pub fn pop_bonus(self) -> u16 {
        match self {
            UnitKind::TownCenter | UnitKind::House => 4,
            _ => 0,
        }
    }

    pub fn accepts_dropoff(self, res: ResourceType, from_hunt: bool) -> bool {
        match self {
            UnitKind::TownCenter => true,
            UnitKind::Granary => res == ResourceType::Food && !from_hunt,
            UnitKind::StoragePit => res != ResourceType::Food || from_hunt,
            _ => false,
        }
    }

    pub fn buildable_list() -> &'static [UnitKind] {
        &[
            UnitKind::House,
            UnitKind::Granary,
            UnitKind::StoragePit,
            UnitKind::Barracks,
            UnitKind::Market,
            UnitKind::Farm,
            UnitKind::ArcheryRange,
            UnitKind::Stable,
            UnitKind::WatchTower,
            UnitKind::Wall,
            UnitKind::Temple,
            UnitKind::Academy,
            UnitKind::GovernmentCenter,
            UnitKind::SiegeWorkshop,
            UnitKind::TownCenter,
        ]
    }

    pub fn trainable_at(building: UnitKind) -> &'static [UnitKind] {
        match building {
            UnitKind::TownCenter => &[UnitKind::Villager],
            UnitKind::Barracks => &[
                UnitKind::Clubman,
                UnitKind::Axeman,
                UnitKind::Slinger,
                UnitKind::ShortSwordsman,
            ],
            UnitKind::ArcheryRange => &[
                UnitKind::Bowman,
                UnitKind::ImprovedBowman,
                UnitKind::ChariotArcher,
                UnitKind::HorseArcher,
                UnitKind::ElephantArcher,
            ],
            UnitKind::Stable => &[
                UnitKind::Scout,
                UnitKind::Chariot,
                UnitKind::Cavalry,
                UnitKind::WarElephant,
                UnitKind::Camel,
            ],
            UnitKind::Academy => &[UnitKind::Hoplite],
            UnitKind::SiegeWorkshop => &[UnitKind::StoneThrower, UnitKind::Ballista],
            UnitKind::Temple => &[UnitKind::Priest],
            _ => &[],
        }
    }
}

#[derive(Debug, Clone)]
pub struct UnitStats {
    pub kind: UnitKind,
    pub max_hp: f32,
    pub speed: f32,
    pub los: f32,
    pub range: f32,
    pub reload_time: f32,
    pub attack: f32,
    pub armor: f32,
    pub is_ranged: bool,
    pub projectile_slp: u32,
    /// `minimum_weapon_range` (siege cannot hit closer).
    pub min_range: f32,
    /// `area_effect_range` / `area_effect_level` (blast).
    pub area_range: f32,
    pub area_level: u8,
    /// `area_effect_object_level` of this object as a blast victim.
    pub area_object_level: u8,
    /// `missile_id` (-1: melee).
    pub missile_id: i16,
    pub cost: Resources,
    pub train_time_sec: f32,
    pub build_time_sec: f32,
    pub radius: f32,
    pub radius_z: f32,
    pub turn_speed: f32,
    pub initial_resource: f32,
    pub decay_rate: f32,
    pub standing_graphic: i16,
    pub walking_graphic: i16,
    pub running_graphic: i16,
    pub attack_graphic: i16,
    pub dying_graphic: i16,
    pub construction_graphic: i16,
    pub carcass_graphic: i16,
}

#[derive(Debug, Clone, Copy)]
pub struct VillagerTaskGraphics {
    pub standing: i16,
    pub walking: i16,
    pub proceeding: i16,
    pub working: i16,
    pub carrying: i16,
    pub dying: i16,
}

/// `RGE_Master_Static_Object` fields `check_placement` reads.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacementInfo {
    /// `radius_x` / `radius_y` (collision box half size).
    pub radius: (f32, f32),
    /// `construction_radius_x` / `_y` (used for the object being placed).
    pub construction_radius: (f32, f32),
    /// DAT `radius_z` (only "> 0 or not" matters for placement).
    pub radius_z: f32,
    pub can_be_built_on: u8,
    /// 0 any slope, 1 flat or one-side slope, 2 flat only.
    pub elevation_flag: u8,
    /// Terrain restriction table index (`terrain`).
    pub terrain_table: i16,
    /// Object class (`object_group`), used to pick task masters by target class.
    pub class: i16,
}

impl PlacementInfo {
    fn fallback(kind: UnitKind, st: &UnitStats) -> Self {
        let r = if kind.is_building() {
            let fp = kind.footprint();
            (fp.0 as f32 * 0.5, fp.1 as f32 * 0.5)
        } else {
            (st.radius, st.radius)
        };
        Self {
            radius: r,
            construction_radius: r,
            radius_z: if kind == UnitKind::Farm { 1.0 } else { st.radius_z },
            can_be_built_on: 0,
            elevation_flag: if kind.is_building() && !matches!(kind, UnitKind::House | UnitKind::WatchTower) { 2 } else { 0 },
            terrain_table: -1,
            class: if kind.is_building() { 3 } else { -1 },
        }
    }

    fn from_dat(u: &aoe_assets::DatUnit) -> Self {
        Self {
            radius: u.collision_size,
            construction_radius: u.static_ext.construction_radius,
            radius_z: u.static_ext.radius_z,
            can_be_built_on: u.static_ext.can_be_built_on,
            elevation_flag: u.static_ext.elevation_flag,
            terrain_table: u.static_ext.terrain,
            class: u.class,
        }
    }
}

#[derive(Debug, Clone)]
pub struct UnitStatsTable {
    entries: Vec<UnitStats>,
    /// Placement fields per kind (same order as `UnitKind::ALL`).
    placement: Vec<PlacementInfo>,
    /// Placement fields per tree variant (forest trees are 0.5, open trees 0.15..0.3).
    pub tree_variant_placement: Vec<PlacementInfo>,
    pub villager_roles: [VillagerTaskGraphics; 7],
    pub tree_variant_graphics: Vec<i16>,
    /// DAT unit id of each tree variant (empty without a DAT).
    pub tree_variant_ids: Vec<i16>,
    /// Standing graphic of ruins 1 (158), artifact (159) and ruins 2 (163): `[gaia, player]`.
    /// A captured object switches to its new owner's master (`change_ownership`,
    /// `stat_obj.cpp:1696`); the Gaia sprites are grey, the player ones carry the player colour.
    pub artifact_graphics: [[i16; 2]; 3],
    /// Wood held by each tree variant (`resource_storages[0]`).
    pub tree_variant_wood: Vec<f32>,
    pub felled_tree_graphic: i16,
    civ_buildings: HashMap<(u8, UnitKind, bool), i16>, // (civ_id, kind, is_tool_or_higher) -> graphic_id
    /// Villager work rates from the task masters (after effects for a player's table).
    pub work: VillagerWork,
}

/// Gathering and building rates of the villager task masters: `work_rate × task.work_val1`
/// per second (`act_gath.cpp` state 7) and carry capacity (`attribute_max_amount`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorkRate {
    pub rate: f32,
    pub capacity: f32,
    /// The player attribute named by the task's `attribute_type2` (gold miners: 47), or 1:
    /// it multiplies what the gatherer gets and its capacity, not what the target loses.
    pub modifier: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VillagerWork {
    pub forage: WorkRate,
    pub hunt: WorkRate,
    pub wood: WorkRate,
    pub stone: WorkRate,
    pub gold: WorkRate,
    pub farm: WorkRate,
    /// Builder (118) `work_rate`; build progress speed multiplier.
    pub build: f32,
    /// Repairman (156) `work_rate × work_val1` of each repair task (action 106) by target
    /// class (`-1` = any other class): build points restored per second.
    /// Unused slots have class `i16::MIN`.
    pub repair: [(i16, f32); 8],
    /// Farm (50) production rate (`RGE_Action_Make`): a farm makes food at this rate into a
    /// small stock the farmer takes from, so the farmer never gathers faster than this.
    pub farm_make_rate: f32,
    /// `PLAYER_ATTRIBUTE` 36: food a farm yields in total.
    pub farm_food: f32,
}

impl Default for VillagerWork {
    /// Values of the RoR DAT (all civs) before effects.
    fn default() -> Self {
        let w = |rate| WorkRate { rate, capacity: 10.0, modifier: 1.0 };
        Self {
            forage: w(0.45),
            hunt: w(0.45),
            wood: w(0.55),
            stone: w(0.45),
            gold: w(0.45),
            farm: w(0.45),
            build: 1.0,
            repair: [
                (-1, 0.3),
                (21, 2.0),
                (2, 2.0),
                (20, 2.0),
                (22, 2.0),
                (i16::MIN, 0.0),
                (i16::MIN, 0.0),
                (i16::MIN, 0.0),
            ],
            farm_make_rate: 0.4,
            farm_food: 250.0,
        }
    }
}

impl VillagerWork {
    /// Reads the task masters of `units` (a civ table or a player's effect-modified copy).
    pub fn from_masters(units: &HashMap<i16, aoe_assets::DatUnit>, attrs: &[f32]) -> Self {
        let mut w = Self::default();
        let read = |id: i16, action: &[i16], fallback: WorkRate| -> WorkRate {
            let Some(u) = units.get(&id) else { return fallback };
            let task = u.tasks.iter().find(|t| action.contains(&t.action_type) && t.attribute_types[0] >= 0);
            let val1 = task.map_or(1.0, |t| t.work_val1);
            let modifier = match task.map_or(-1, |t| t.attribute_types[1]) {
                a if a >= 0 => attrs.get(a as usize).copied().unwrap_or(1.0),
                _ => 1.0,
            };
            WorkRate {
                rate: u.moving_ext.work_rate * val1,
                capacity: if u.resource_capacity > 0 { u.resource_capacity as f32 } else { fallback.capacity },
                modifier,
            }
        };
        let farm_food = attrs.get(crate::tech::attr::FARM_FOOD).copied();
        w.forage = read(120, &[5], w.forage);
        w.hunt = read(122, &[110, 5], w.hunt);
        w.wood = read(123, &[110, 5], w.wood);
        w.stone = read(124, &[5], w.stone);
        w.gold = read(251, &[5], w.gold);
        w.farm = read(259, &[5], w.farm);
        if let Some(b) = units.get(&118) {
            w.build = b.moving_ext.work_rate;
        }
        if let Some(r) = units.get(&156) {
            w.repair = [(i16::MIN, 0.0); 8];
            for (slot, t) in w.repair.iter_mut().zip(r.tasks.iter().filter(|t| t.action_type == 106)) {
                *slot = (t.class_id, r.moving_ext.work_rate * t.work_val1);
            }
        }
        if let Some(f) = units.get(&50) {
            let val1 = f.tasks.iter().find(|t| t.action_type == 21).map_or(1.0, |t| t.work_val1);
            w.farm_make_rate = f.moving_ext.work_rate * val1;
        }
        if let Some(ff) = farm_food {
            w.farm_food = ff;
        }
        w
    }

    /// Repair points per second against a target of `class` (`RGE_Task_List::get_target_task`:
    /// a task for the class wins over the `-1` one).
    pub fn repair_rate(&self, class: i16) -> f32 {
        self.repair
            .iter()
            .find(|(c, _)| *c == class)
            .or_else(|| self.repair.iter().find(|(c, _)| *c == -1))
            .map_or(0.3, |(_, r)| *r)
    }

    pub fn for_resource(&self, res: ResourceType, from_hunt: bool, from_farm: bool) -> WorkRate {
        if from_hunt {
            return self.hunt;
        }
        if from_farm {
            return WorkRate { rate: self.farm.rate.min(self.farm_make_rate), ..self.farm };
        }
        match res {
            ResourceType::Food => self.forage,
            ResourceType::Wood => self.wood,
            ResourceType::Stone => self.stone,
            ResourceType::Gold => self.gold,
        }
    }
}

impl UnitStatsTable {
    /// Graphic of a ruins / artifact entity for its owner (see `artifact_graphics`).
    pub fn artifact_graphic(&self, kind: UnitKind, variant: u8, gaia: bool) -> i16 {
        let row = match (kind, variant) {
            (UnitKind::Artifact, _) => 1,
            (_, 1) => 2,
            _ => 0,
        };
        self.artifact_graphics[row][usize::from(!gaia)]
    }

    pub fn from_dat(dat: Option<&DatFile>) -> Self {
        let mut entries = Vec::with_capacity(UnitKind::ALL.len());
        let mut placement = Vec::with_capacity(UnitKind::ALL.len());
        for kind in UnitKind::ALL {
            let mut st = fallback_stats(kind);
            let mut pl = PlacementInfo::fallback(kind, &st);
            if let Some(dat) = dat {
                let civ_idx = if kind.is_gaia_resource() || kind.is_wildlife() {
                    0
                } else {
                    1.min(dat.civs.len().saturating_sub(1))
                };
                if let Some(civ) = dat.civs.get(civ_idx)
                    && let Some(u) = civ.units.get(&kind.dat_id())
                {
                    apply_dat_unit(&mut st, u, kind);
                    pl = PlacementInfo::from_dat(u);
                }
            }
            entries.push(st);
            placement.push(pl);
        }

        let roles = [
            VillagerRole::Idle,
            VillagerRole::Builder,
            VillagerRole::Forager,
            VillagerRole::Hunter,
            VillagerRole::Lumberjack,
            VillagerRole::Miner,
            VillagerRole::Farmer,
        ];
        let villager_roles = roles.map(|role| {
            let mut gp = fallback_villager_role(role);
            if let Some(dat) = dat
                && let Some(civ) = dat.civs.get(1)
                && let Some(u) = civ.units.get(&role.dat_id())
            {
                if u.standing_graphic >= 0 {
                    gp.standing = u.standing_graphic;
                }
                if u.walking_graphic >= 0 {
                    gp.walking = u.walking_graphic;
                }
                if u.dying_graphic >= 0 {
                    gp.dying = u.dying_graphic;
                }
                if let Some(task) = u
                    .tasks
                    .iter()
                    .find(|t| matches!(t.action_type, 5 | 101 | 110))
                {
                    if task.proceeding_graphic >= 0 {
                        gp.proceeding = task.proceeding_graphic;
                    }
                    gp.working = if task.working_graphic >= 0 {
                        task.working_graphic
                    } else if task.proceeding_graphic >= 0 {
                        task.proceeding_graphic
                    } else {
                        gp.working
                    };
                    if task.carrying_graphic >= 0 {
                        gp.carrying = task.carrying_graphic;
                    }
                }
            }
            gp
        });

        // Lush forest trees (0..5 = 40W dense forest) + open/pine trees (5..11 = 75W)
        let tree_ids = [113i16, 114, 121, 129, 161, 134, 135, 136, 141, 391, 392];
        let mut tree_variant_graphics = Vec::new();
        let mut tree_variant_ids = Vec::new();
        let mut tree_variant_placement = Vec::new();
        let mut tree_variant_wood = Vec::new();
        let mut felled_tree_graphic = 538i16;
        if let Some(dat) = dat
            && let Some(gaia) = dat.civs.first()
        {
            // The fixed list first (old generator variant ranges), then every other DAT tree
            // (class 15) so RMM trees keep their own sprite and wood amount.
            let mut extra: Vec<i16> = gaia
                .units
                .values()
                .filter(|u| u.class == 15 && !tree_ids.contains(&u.id))
                .map(|u| u.id)
                .collect();
            extra.sort_unstable();
            for id in tree_ids.into_iter().chain(extra) {
                if let Some(u) = gaia.units.get(&id)
                    && u.standing_graphic >= 0
                {
                    tree_variant_graphics.push(u.standing_graphic);
                    tree_variant_ids.push(id);
                    tree_variant_placement.push(PlacementInfo::from_dat(u));
                    tree_variant_wood.push(u.resource_storages[0].amount);
                }
            }
            if let Some(dead_tree) = gaia.units.get(&343)
                && dead_tree.standing_graphic >= 0
            {
                felled_tree_graphic = dead_tree.standing_graphic;
            }
        }
        let mut artifact_graphics = [[8i16, 7], [12, 11], [10, 9]];
        if let Some(dat) = dat {
            for (k, id) in [158i16, 159, 163].into_iter().enumerate() {
                for (j, civ) in [0usize, 1].into_iter().enumerate() {
                    if let Some(u) = dat.civs.get(civ).and_then(|c| c.units.get(&id))
                        && u.standing_graphic >= 0
                    {
                        artifact_graphics[k][j] = u.standing_graphic;
                    }
                }
            }
        }
        if tree_variant_graphics.is_empty() {
            tree_variant_graphics = vec![648, 649, 650, 651, 653, 601, 602, 603, 608, 928, 929];
        }

        let mut civ_buildings = HashMap::new();
        if let Some(dat) = dat {
            for civ_id in CivId::ALL {
                let Some(civ) = dat.civs.get(civ_id.dat_civ_index()) else {
                    continue;
                };
                for (kind, stone_id, tool_id) in [
                    (UnitKind::TownCenter, 109i16, 71i16),
                    (UnitKind::Barracks, 12, 132),
                    (UnitKind::Granary, 68, 68),
                    (UnitKind::StoragePit, 103, 105),
                    (UnitKind::Market, 84, 116),
                    (UnitKind::ArcheryRange, 87, 87),
                    (UnitKind::Stable, 86, 86),
                    (UnitKind::WatchTower, 79, 79),
                    (UnitKind::House, 70, 70),
                    (UnitKind::Farm, 50, 50),
                ] {
                    if let Some(u) = civ.units.get(&stone_id)
                        && u.standing_graphic >= 0
                    {
                        civ_buildings.insert((civ_id as u8, kind, false), u.standing_graphic);
                    }
                    if let Some(u) = civ.units.get(&tool_id)
                        && u.standing_graphic >= 0
                    {
                        civ_buildings.insert((civ_id as u8, kind, true), u.standing_graphic);
                    }
                }
            }
        }

        let work = dat
            .and_then(|d| d.civs.get(1))
            .map_or_else(VillagerWork::default, |c| {
                VillagerWork::from_masters(&c.units, &c.attributes)
            });

        Self {
            entries,
            placement,
            tree_variant_placement,
            villager_roles,
            tree_variant_graphics,
            tree_variant_ids,
            tree_variant_wood,
            artifact_graphics,
            felled_tree_graphic,
            civ_buildings,
            work,
        }
    }

    /// This table with a player's effect-modified masters applied (civ bonus, techs).
    /// Gaia resources and wildlife keep the Gaia values.
    pub fn for_player(&self, tech: &crate::tech::PlayerTech) -> Self {
        let mut t = self.clone();
        for (i, kind) in UnitKind::ALL.iter().copied().enumerate() {
            if kind.is_gaia_resource() || kind.is_wildlife() {
                continue;
            }
            if let Some(u) = tech.master(kind.dat_id()) {
                apply_dat_unit(&mut t.entries[i], u, kind);
            }
        }
        t.work = VillagerWork::from_masters(&tech.masters, &tech.attributes);
        t
    }

    /// Placement fields of an object (`variant` picks the tree type).
    pub fn placement(&self, kind: UnitKind, variant: u8) -> PlacementInfo {
        if kind == UnitKind::Tree
            && let Some(p) = self.tree_variant_placement.get(variant as usize)
        {
            return *p;
        }
        let idx = UnitKind::ALL.iter().position(|&k| k == kind).expect("all UnitKinds registered");
        self.placement[idx]
    }

    pub fn get(&self, kind: UnitKind) -> &UnitStats {
        let idx = UnitKind::ALL
            .iter()
            .position(|&k| k == kind)
            .expect("all UnitKinds registered");
        &self.entries[idx]
    }

    pub fn villager_graphics(&self, role: VillagerRole) -> &VillagerTaskGraphics {
        let idx = match role {
            VillagerRole::Idle => 0,
            VillagerRole::Builder => 1,
            VillagerRole::Forager => 2,
            VillagerRole::Hunter => 3,
            VillagerRole::Lumberjack => 4,
            VillagerRole::Miner => 5,
            VillagerRole::Farmer => 6,
        };
        &self.villager_roles[idx]
    }

    pub fn building_graphic(&self, civ: CivId, kind: UnitKind, age: Age) -> i16 {
        let is_tool = age >= Age::Tool;
        if let Some(&gid) = self.civ_buildings.get(&(civ as u8, kind, is_tool)) {
            return gid;
        }
        self.get(kind).standing_graphic
    }

    /// Training/building cost (from this table; use the player's table for civ effects).
    pub fn cost(&self, kind: UnitKind) -> Resources {
        self.get(kind).cost
    }
}

fn fallback_villager_role(role: VillagerRole) -> VillagerTaskGraphics {
    match role {
        VillagerRole::Idle => VillagerTaskGraphics {
            standing: 285,
            walking: 665,
            proceeding: 465,
            working: 465,
            carrying: 665,
            dying: 149,
        },
        VillagerRole::Builder => VillagerTaskGraphics {
            standing: 286,
            walking: 666,
            proceeding: 466,
            working: 466,
            carrying: 666,
            dying: 149,
        },
        VillagerRole::Forager => VillagerTaskGraphics {
            standing: 300,
            walking: 681,
            proceeding: 470,
            working: 470,
            carrying: 681,
            dying: 149,
        },
        VillagerRole::Hunter => VillagerTaskGraphics {
            standing: 303,
            walking: 685,
            proceeding: 471,
            working: 472,
            carrying: 92,
            dying: 149,
        },
        VillagerRole::Lumberjack => VillagerTaskGraphics {
            standing: 310,
            walking: 692,
            proceeding: 473,
            working: 467,
            carrying: 93,
            dying: 149,
        },
        VillagerRole::Miner => VillagerTaskGraphics {
            standing: 311,
            walking: 693,
            proceeding: 474,
            working: 474,
            carrying: 94,
            dying: 149,
        },
        VillagerRole::Farmer => VillagerTaskGraphics {
            standing: 298,
            walking: 679,
            proceeding: 468,
            working: 468,
            carrying: 829,
            dying: 149,
        },
    }
}

/// Copies the DAT master `u`'s values into `st` (`kind`'s stats).
fn apply_dat_unit(st: &mut UnitStats, u: &aoe_assets::DatUnit, kind: UnitKind) {
    if u.hp > 0 {
        st.max_hp = u.hp as f32;
    }
    if u.speed > 0.0 {
        st.speed = u.speed;
    }
    if u.los > 0.0 {
        st.los = u.los;
    }
    if u.max_range > 0.0 {
        st.range = u.max_range;
    }
    if u.reload_time > 0.0 {
        st.reload_time = u.reload_time;
    }
    let rx = u.collision_size.0.max(u.collision_size.1);
    if rx > 0.0 {
        st.radius = rx;
    }
    if kind == UnitKind::Farm {
        st.radius_z = 0.0;
    } else if u.static_ext.radius_z > 0.0 {
        st.radius_z = u.static_ext.radius_z;
    }
    if u.moving_ext.turn_speed >= 0.0 {
        st.turn_speed = u.moving_ext.turn_speed;
    }
    if u.standing_graphic >= 0 {
        st.standing_graphic = u.standing_graphic;
    }
    if u.walking_graphic >= 0 {
        st.walking_graphic = u.walking_graphic;
    }
    if u.running_graphic >= 0 {
        st.running_graphic = u.running_graphic;
    }
    if u.attack_graphic >= 0 {
        st.attack_graphic = u.attack_graphic;
    }
    if u.dying_graphic >= 0 {
        st.dying_graphic = u.dying_graphic;
    }
    if u.construction_graphic >= 0 {
        st.construction_graphic = u.construction_graphic;
    }
    let dat_atk = u
        .attacks
        .iter()
        .filter(|&&(cls, val)| (cls == 3 || cls == 4 || cls == 12) && val > 0)
        .map(|&(_, val)| val as f32)
        .max_by(|a, b| a.total_cmp(b));
    if let Some(a) = dat_atk {
        st.attack = a;
    }
    if !kind.is_building() && u.train_time > 0 {
        st.train_time_sec = u.train_time as f32;
    }
    // For buildings the same DAT field is `build_pts_required` (`tm_co_ob.cpp:64`): build
    // points, 1 per second per villager (Builder work_rate 1 × task work_val1 1).
    if kind.is_building() && u.train_time > 0 {
        st.build_time_sec = u.train_time as f32;
    }
    if (kind.is_gaia_resource() || kind.is_wildlife())
        && u.resource_storages[0].amount > 0.0
    {
        st.initial_resource = u.resource_storages[0].amount;
    }
    if u.unit_type >= 50 {
        st.min_range = u.combat_ext.minimum_weapon_range;
        st.area_range = u.combat_ext.area_effect_range;
        st.area_level = u.combat_ext.area_effect_level;
        st.missile_id = u.combat_ext.missile_id;
        if !kind.is_building() {
            st.is_ranged = u.combat_ext.missile_id >= 0;
        }
    }
    st.area_object_level = u.static_ext.area_effect_object_level;
    let parsed_cost = parse_dat_cost(u);
    if parsed_cost.food + parsed_cost.wood + parsed_cost.gold + parsed_cost.stone
        > 0.0
    {
        st.cost = parsed_cost;
    }
}

fn parse_dat_cost(u: &aoe_assets::DatUnit) -> Resources {
    let mut r = Resources::default();
    for c in u.costs {
        if c.paid != 1 || c.amount <= 0 {
            continue;
        }
        match c.resource_type {
            0 => r.food += c.amount as f32,
            1 => r.wood += c.amount as f32,
            2 => r.stone += c.amount as f32,
            3 => r.gold += c.amount as f32,
            _ => {}
        }
    }
    r
}

fn cost(food: f32, wood: f32, gold: f32, stone: f32) -> Resources {
    Resources {
        food,
        wood,
        gold,
        stone,
    }
}

fn fallback_stats(kind: UnitKind) -> UnitStats {
    // Kinds added with the full tech tree reuse a close template; the DAT overrides it.
    let template = match kind {
        UnitKind::ImprovedBowman | UnitKind::HorseArcher | UnitKind::ElephantArcher => UnitKind::Bowman,
        UnitKind::WarElephant | UnitKind::Camel => UnitKind::Cavalry,
        UnitKind::Hoplite => UnitKind::ShortSwordsman,
        UnitKind::StoneThrower | UnitKind::Ballista => UnitKind::ChariotArcher,
        UnitKind::Academy | UnitKind::GovernmentCenter | UnitKind::SiegeWorkshop | UnitKind::Temple => {
            UnitKind::Barracks
        }
        UnitKind::Wall => UnitKind::House,
        UnitKind::Priest => UnitKind::Bowman,
        k => k,
    };
    if template != kind {
        let mut st = fallback_stats(template);
        st.kind = kind;
        return st;
    }
    match kind {
        UnitKind::Villager => UnitStats {
            kind,
            max_hp: 25.0,
            speed: 1.1, // DAT: Man (83) and every villager task master
            los: 4.5,
            range: 0.4,
            reload_time: 1.5,
            attack: 3.0,
            armor: 0.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: cost(50.0, 0.0, 0.0, 0.0),
            train_time_sec: 16.0,
            build_time_sec: 0.0,
            radius: 0.2,
            radius_z: 1.0,
            turn_speed: 0.0,
            initial_resource: 0.0,
            decay_rate: 0.0,
            standing_graphic: 285,
            walking_graphic: 665,
            attack_graphic: 465,
            dying_graphic: 149,
            construction_graphic: -1,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::Clubman => UnitStats {
            kind,
            max_hp: 40.0,
            speed: 1.25,
            los: 4.5,
            range: 0.4,
            reload_time: 1.4,
            attack: 3.0,
            armor: 0.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: cost(50.0, 0.0, 0.0, 0.0),
            train_time_sec: 18.0,
            build_time_sec: 0.0,
            radius: 0.3,
            radius_z: 1.0,
            turn_speed: 0.0,
            initial_resource: 0.0,
            decay_rate: 0.0,
            standing_graphic: 304,
            walking_graphic: 686,
            attack_graphic: 30,
            dying_graphic: 138,
            construction_graphic: -1,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::Axeman => UnitStats {
            kind,
            max_hp: 50.0,
            speed: 1.25,
            los: 4.5,
            range: 0.4,
            reload_time: 1.4,
            attack: 5.0,
            armor: 0.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: cost(50.0, 0.0, 0.0, 0.0),
            train_time_sec: 18.0,
            build_time_sec: 0.0,
            radius: 0.3,
            radius_z: 1.0,
            turn_speed: 0.0,
            initial_resource: 0.0,
            decay_rate: 0.0,
            standing_graphic: 305,
            walking_graphic: 687,
            attack_graphic: 31,
            dying_graphic: 138,
            construction_graphic: -1,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::Slinger => UnitStats {
            kind,
            max_hp: 25.0,
            speed: 1.25,
            los: 6.0,
            range: 4.0,
            reload_time: 1.5,
            attack: 2.0,
            armor: 0.0,
            is_ranged: true,
            projectile_slp: 360,
            cost: cost(40.0, 0.0, 0.0, 10.0),
            train_time_sec: 18.0,
            build_time_sec: 0.0,
            radius: 0.3,
            radius_z: 1.0,
            turn_speed: 0.0,
            initial_resource: 0.0,
            decay_rate: 0.0,
            standing_graphic: 854,
            walking_graphic: 903,
            attack_graphic: 848,
            dying_graphic: 850,
            construction_graphic: -1,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::ShortSwordsman => UnitStats {
            kind,
            max_hp: 60.0,
            speed: 1.25,
            los: 5.0,
            range: 0.4,
            reload_time: 1.35,
            attack: 7.0,
            armor: 1.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: cost(35.0, 0.0, 15.0, 0.0),
            train_time_sec: 20.0,
            build_time_sec: 0.0,
            radius: 0.3,
            radius_z: 1.0,
            turn_speed: 0.0,
            initial_resource: 0.0,
            decay_rate: 0.0,
            standing_graphic: 306,
            walking_graphic: 688,
            attack_graphic: 32,
            dying_graphic: 138,
            construction_graphic: -1,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::Bowman => UnitStats {
            kind,
            max_hp: 35.0,
            speed: 1.25,
            los: 7.0,
            range: 5.0,
            reload_time: 1.4,
            attack: 3.0,
            armor: 0.0,
            is_ranged: true,
            projectile_slp: 243,
            cost: cost(40.0, 20.0, 0.0, 0.0),
            train_time_sec: 20.0,
            build_time_sec: 0.0,
            radius: 0.3,
            radius_z: 1.0,
            turn_speed: 0.0,
            initial_resource: 0.0,
            decay_rate: 0.0,
            standing_graphic: 281,
            walking_graphic: 661,
            attack_graphic: 15,
            dying_graphic: 138,
            construction_graphic: -1,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::ChariotArcher => UnitStats {
            kind,
            max_hp: 70.0,
            speed: 2.0,
            los: 9.0,
            range: 7.0,
            reload_time: 1.5,
            attack: 4.0,
            armor: 0.0,
            is_ranged: true,
            projectile_slp: 243,
            cost: cost(40.0, 70.0, 0.0, 0.0),
            train_time_sec: 26.0,
            build_time_sec: 0.0,
            radius: 0.48,
            radius_z: 1.0,
            turn_speed: 0.0,
            initial_resource: 0.0,
            decay_rate: 0.0,
            standing_graphic: 293,
            walking_graphic: 673,
            attack_graphic: 25,
            dying_graphic: 144,
            construction_graphic: -1,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::Scout => UnitStats {
            kind,
            max_hp: 60.0,
            speed: 2.0,
            los: 7.0,
            range: 0.4,
            reload_time: 1.4,
            attack: 3.0,
            armor: 0.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: cost(100.0, 0.0, 0.0, 0.0),
            train_time_sec: 22.0,
            build_time_sec: 0.0,
            radius: 0.4,
            radius_z: 1.0,
            turn_speed: 0.0,
            initial_resource: 0.0,
            decay_rate: 0.0,
            standing_graphic: 315,
            walking_graphic: 697,
            attack_graphic: 37,
            dying_graphic: 164,
            construction_graphic: -1,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::Chariot => UnitStats {
            kind,
            max_hp: 100.0,
            speed: 2.0,
            los: 6.0,
            range: 0.5,
            reload_time: 1.4,
            attack: 7.0,
            armor: 0.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: cost(40.0, 60.0, 0.0, 0.0),
            train_time_sec: 24.0,
            build_time_sec: 0.0,
            radius: 0.48,
            radius_z: 1.0,
            turn_speed: 0.0,
            initial_resource: 0.0,
            decay_rate: 0.0,
            standing_graphic: 292,
            walking_graphic: 672,
            attack_graphic: 24,
            dying_graphic: 144,
            construction_graphic: -1,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::Cavalry => UnitStats {
            kind,
            max_hp: 150.0,
            speed: 2.0,
            los: 6.0,
            range: 0.5,
            reload_time: 1.4,
            attack: 8.0,
            armor: 1.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: cost(70.0, 0.0, 80.0, 0.0),
            train_time_sec: 26.0,
            build_time_sec: 0.0,
            radius: 0.4,
            radius_z: 1.0,
            turn_speed: 0.0,
            initial_resource: 0.0,
            decay_rate: 0.0,
            standing_graphic: 289,
            walking_graphic: 669,
            attack_graphic: 21,
            dying_graphic: 155,
            construction_graphic: -1,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::TownCenter => UnitStats {
            kind,
            max_hp: 600.0,
            speed: 0.0,
            los: 8.5,
            range: 0.0,
            reload_time: 0.0,
            attack: 0.0,
            armor: 2.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: cost(0.0, 200.0, 0.0, 0.0),
            train_time_sec: 0.0,
            build_time_sec: 32.0,
            radius: 1.5,
            radius_z: 2.0,
            turn_speed: 0.0,
            initial_resource: 0.0,
            decay_rate: 0.0,
            standing_graphic: 598,
            walking_graphic: -1,
            attack_graphic: -1,
            dying_graphic: 492,
            construction_graphic: 82,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::House => UnitStats {
            kind,
            max_hp: 75.0,
            speed: 0.0,
            los: 4.5,
            range: 0.0,
            reload_time: 0.0,
            attack: 0.0,
            armor: 0.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: cost(0.0, 30.0, 0.0, 0.0),
            train_time_sec: 0.0,
            build_time_sec: 12.0,
            radius: 1.0,
            radius_z: 2.0,
            turn_speed: 0.0,
            initial_resource: 0.0,
            decay_rate: 0.0,
            standing_graphic: 817,
            walking_graphic: -1,
            attack_graphic: -1,
            dying_graphic: 491,
            construction_graphic: 86,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::Barracks => UnitStats {
            kind,
            max_hp: 350.0,
            speed: 0.0,
            los: 5.5,
            range: 0.0,
            reload_time: 0.0,
            attack: 0.0,
            armor: 1.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: cost(0.0, 125.0, 0.0, 0.0),
            train_time_sec: 0.0,
            build_time_sec: 18.0,
            radius: 1.5,
            radius_z: 2.0,
            turn_speed: 0.0,
            initial_resource: 0.0,
            decay_rate: 0.0,
            standing_graphic: 13,
            walking_graphic: -1,
            attack_graphic: -1,
            dying_graphic: 492,
            construction_graphic: 82,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::Granary => UnitStats {
            kind,
            max_hp: 350.0,
            speed: 0.0,
            los: 5.5,
            range: 0.0,
            reload_time: 0.0,
            attack: 0.0,
            armor: 1.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: cost(0.0, 120.0, 0.0, 0.0),
            train_time_sec: 0.0,
            build_time_sec: 16.0,
            radius: 1.5,
            radius_z: 2.0,
            turn_speed: 0.0,
            initial_resource: 0.0,
            decay_rate: 0.0,
            standing_graphic: 228,
            walking_graphic: -1,
            attack_graphic: -1,
            dying_graphic: 492,
            construction_graphic: 82,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::StoragePit => UnitStats {
            kind,
            max_hp: 350.0,
            speed: 0.0,
            los: 5.5,
            range: 0.0,
            reload_time: 0.0,
            attack: 0.0,
            armor: 1.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: cost(0.0, 120.0, 0.0, 0.0),
            train_time_sec: 0.0,
            build_time_sec: 16.0,
            radius: 1.5,
            radius_z: 2.0,
            turn_speed: 0.0,
            initial_resource: 0.0,
            decay_rate: 0.0,
            standing_graphic: 515,
            walking_graphic: -1,
            attack_graphic: -1,
            dying_graphic: 492,
            construction_graphic: 82,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::ArcheryRange => UnitStats {
            kind,
            max_hp: 350.0,
            speed: 0.0,
            los: 5.5,
            range: 0.0,
            reload_time: 0.0,
            attack: 0.0,
            armor: 1.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: cost(0.0, 150.0, 0.0, 0.0),
            train_time_sec: 0.0,
            build_time_sec: 20.0,
            radius: 1.5,
            radius_z: 2.0,
            turn_speed: 0.0,
            initial_resource: 0.0,
            decay_rate: 0.0,
            standing_graphic: 238,
            walking_graphic: -1,
            attack_graphic: -1,
            dying_graphic: 492,
            construction_graphic: 82,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::Stable => UnitStats {
            kind,
            max_hp: 350.0,
            speed: 0.0,
            los: 5.5,
            range: 0.0,
            reload_time: 0.0,
            attack: 0.0,
            armor: 1.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: cost(0.0, 150.0, 0.0, 0.0),
            train_time_sec: 0.0,
            build_time_sec: 20.0,
            radius: 1.5,
            radius_z: 2.0,
            turn_speed: 0.0,
            initial_resource: 0.0,
            decay_rate: 0.0,
            standing_graphic: 242,
            walking_graphic: -1,
            attack_graphic: -1,
            dying_graphic: 492,
            construction_graphic: 82,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::Market => UnitStats {
            kind,
            max_hp: 350.0,
            speed: 0.0,
            los: 5.5,
            range: 0.0,
            reload_time: 0.0,
            attack: 0.0,
            armor: 1.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: cost(0.0, 150.0, 0.0, 0.0),
            train_time_sec: 0.0,
            build_time_sec: 20.0,
            radius: 1.5,
            radius_z: 2.0,
            turn_speed: 0.0,
            initial_resource: 0.0,
            decay_rate: 0.0,
            standing_graphic: 475,
            walking_graphic: -1,
            attack_graphic: -1,
            dying_graphic: 492,
            construction_graphic: 82,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::WatchTower => UnitStats {
            kind,
            max_hp: 100.0,
            speed: 0.0,
            los: 8.0,
            range: 5.0,
            reload_time: 1.8,
            attack: 3.0,
            armor: 1.0,
            is_ranged: true,
            projectile_slp: 243,
            cost: cost(0.0, 0.0, 0.0, 150.0),
            train_time_sec: 0.0,
            build_time_sec: 22.0,
            radius: 1.0,
            radius_z: 2.0,
            turn_speed: 0.0,
            initial_resource: 0.0,
            decay_rate: 0.0,
            standing_graphic: 826,
            walking_graphic: -1,
            attack_graphic: 264,
            dying_graphic: 491,
            construction_graphic: 79,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::Farm => UnitStats {
            kind,
            max_hp: 50.0,
            speed: 0.0,
            los: 4.0,
            range: 0.0,
            reload_time: 0.0,
            attack: 0.0,
            armor: 0.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: cost(0.0, 75.0, 0.0, 0.0),
            train_time_sec: 0.0,
            build_time_sec: 14.0,
            radius: 1.5,
            radius_z: 0.0,
            turn_speed: 0.0,
            initial_resource: 250.0,
            decay_rate: 0.0,
            standing_graphic: 273,
            walking_graphic: -1,
            attack_graphic: -1,
            dying_graphic: 148,
            construction_graphic: 82,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::Tree => UnitStats {
            kind,
            max_hp: 25.0,
            speed: 0.0,
            los: 0.0,
            range: 0.0,
            reload_time: 0.0,
            attack: 0.0,
            armor: 0.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: Resources::default(),
            train_time_sec: 0.0,
            build_time_sec: 0.0,
            radius: 0.35,
            radius_z: 2.0,
            turn_speed: 0.0,
            initial_resource: 75.0,
            decay_rate: 0.0,
            standing_graphic: 601,
            walking_graphic: -1,
            attack_graphic: -1,
            dying_graphic: 538,
            construction_graphic: -1,
            running_graphic: -1,
            carcass_graphic: 538,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::BerryBush => UnitStats {
            kind,
            max_hp: 1.0,
            speed: 0.0,
            los: 0.0,
            range: 0.0,
            reload_time: 0.0,
            attack: 0.0,
            armor: 0.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: Resources::default(),
            train_time_sec: 0.0,
            build_time_sec: 0.0,
            radius: 0.32,
            radius_z: 1.0,
            turn_speed: 0.0,
            initial_resource: 150.0,
            decay_rate: 0.0,
            standing_graphic: 333,
            walking_graphic: -1,
            attack_graphic: -1,
            dying_graphic: -1,
            construction_graphic: -1,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::GoldMine => UnitStats {
            kind,
            max_hp: 1.0,
            speed: 0.0,
            los: 0.0,
            range: 0.0,
            reload_time: 0.0,
            attack: 0.0,
            armor: 0.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: Resources::default(),
            train_time_sec: 0.0,
            build_time_sec: 0.0,
            radius: 0.45,
            radius_z: 1.0,
            turn_speed: 0.0,
            initial_resource: 400.0,
            decay_rate: 0.0,
            standing_graphic: 477,
            walking_graphic: -1,
            attack_graphic: -1,
            dying_graphic: -1,
            construction_graphic: -1,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::StoneMine => UnitStats {
            kind,
            max_hp: 1.0,
            speed: 0.0,
            los: 0.0,
            range: 0.0,
            reload_time: 0.0,
            attack: 0.0,
            armor: 0.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: Resources::default(),
            train_time_sec: 0.0,
            build_time_sec: 0.0,
            radius: 0.45,
            radius_z: 1.0,
            turn_speed: 0.0,
            initial_resource: 250.0,
            decay_rate: 0.0,
            standing_graphic: 478,
            walking_graphic: -1,
            attack_graphic: -1,
            dying_graphic: -1,
            construction_graphic: -1,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::Gazelle => UnitStats {
            kind,
            max_hp: 8.0,
            speed: 1.10,
            los: 3.0,
            range: 0.0,
            reload_time: 0.0,
            attack: 0.0,
            armor: 0.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: Resources::default(),
            train_time_sec: 0.0,
            build_time_sec: 0.0,
            radius: 0.2,
            radius_z: 1.0,
            turn_speed: 0.0,
            initial_resource: 150.0,
            decay_rate: 0.30,
            standing_graphic: 397,
            walking_graphic: 399,
            running_graphic: 398,
            attack_graphic: -1,
            dying_graphic: 396,
            construction_graphic: -1,
            carcass_graphic: 395,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::Elephant => UnitStats {
            kind,
            max_hp: 45.0,
            speed: 1.0,
            los: 4.5,
            range: 0.5,
            reload_time: 1.5,
            attack: 10.0,
            armor: 0.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: Resources::default(),
            train_time_sec: 0.0,
            build_time_sec: 0.0,
            radius: 0.5,
            radius_z: 1.0,
            turn_speed: 0.0,
            initial_resource: 300.0,
            decay_rate: 0.20,
            standing_graphic: 297,
            walking_graphic: 678,
            running_graphic: -1,
            attack_graphic: 29,
            dying_graphic: 183,
            construction_graphic: -1,
            carcass_graphic: 147,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        UnitKind::Lion => UnitStats {
            kind,
            max_hp: 20.0,
            speed: 1.10,
            los: 5.5,
            range: 0.4,
            reload_time: 1.4,
            attack: 3.5,
            armor: 0.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: Resources::default(),
            train_time_sec: 0.0,
            build_time_sec: 0.0,
            radius: 0.3,
            radius_z: 1.0,
            turn_speed: 0.0,
            initial_resource: 100.0,
            decay_rate: 1.00,
            standing_graphic: 462,
            walking_graphic: 464,
            running_graphic: 463,
            attack_graphic: 459,
            dying_graphic: 461,
            construction_graphic: -1,
            carcass_graphic: 460,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        // DAT 158 / 159 (gaia): 1 HP, no attack, attribute 14 / 7 while owned.
        UnitKind::Ruins | UnitKind::Artifact => UnitStats {
            kind,
            max_hp: 1.0,
            speed: if kind == UnitKind::Artifact { 1.0 } else { 0.0 },
            los: if kind == UnitKind::Artifact { 2.0 } else { 4.0 },
            range: 0.0,
            reload_time: 0.0,
            attack: 0.0,
            armor: 0.0,
            is_ranged: false,
            projectile_slp: 0,
            cost: cost(0.0, 0.0, 0.0, 0.0),
            train_time_sec: 0.0,
            build_time_sec: 0.0,
            radius: if kind == UnitKind::Artifact { 0.35 } else { 1.5 },
            radius_z: if kind == UnitKind::Artifact { 0.75 } else { 1.5 },
            turn_speed: 0.0,
            initial_resource: 0.0,
            decay_rate: 0.0,
            standing_graphic: if kind == UnitKind::Artifact { 12 } else { 8 },
            walking_graphic: -1,
            attack_graphic: -1,
            dying_graphic: -1,
            construction_graphic: -1,
            running_graphic: -1,
            carcass_graphic: -1,
            min_range: 0.0,
            area_range: 0.0,
            area_level: 0,
            area_object_level: 0,
            missile_id: -1,
        },
        _ => unreachable!("templated kinds return above"),
    }
}
