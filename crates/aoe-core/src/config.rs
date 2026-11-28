use rand::Rng;
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum CivId {
    Egyptian = 1,
    Greek = 2,
    Babylonian = 3,
    Assyrian = 4,
    Minoan = 5,
    Hittite = 6,
    Phoenician = 7,
    Sumerian = 8,
    Persian = 9,
    Shang = 10,
    Yamato = 11,
    Choson = 12,
    Roman = 13,
    Carthage = 14,
    Palmyra = 15,
    Macedonian = 16,
}

impl CivId {
    pub const ALL: [CivId; 16] = [
        CivId::Egyptian,
        CivId::Greek,
        CivId::Babylonian,
        CivId::Assyrian,
        CivId::Minoan,
        CivId::Hittite,
        CivId::Phoenician,
        CivId::Sumerian,
        CivId::Persian,
        CivId::Shang,
        CivId::Yamato,
        CivId::Choson,
        CivId::Roman,
        CivId::Carthage,
        CivId::Palmyra,
        CivId::Macedonian,
    ];

    pub fn name(self) -> &'static str {
        match self {
            CivId::Egyptian => "Egyptian",
            CivId::Greek => "Greek",
            CivId::Babylonian => "Babylonian",
            CivId::Assyrian => "Assyrian",
            CivId::Minoan => "Minoan",
            CivId::Hittite => "Hittite",
            CivId::Phoenician => "Phoenician",
            CivId::Sumerian => "Sumerian",
            CivId::Persian => "Persian",
            CivId::Shang => "Shang",
            CivId::Yamato => "Yamato",
            CivId::Choson => "Choson",
            CivId::Roman => "Roman",
            CivId::Carthage => "Carthage",
            CivId::Palmyra => "Palmyra",
            CivId::Macedonian => "Macedonian",
        }
    }

    pub fn short_bonus(self) -> &'static str {
        match self {
            CivId::Egyptian => "+20% Gold gather, +33% Chariot HP",
            CivId::Greek => "+20% Infantry speed",
            CivId::Babylonian => "+30% Stone gather, +60% Tower HP",
            CivId::Assyrian => "+30% Villager speed, +33% Archer fire rate",
            CivId::Minoan => "+60 Farm Food, +1 Archer range",
            CivId::Hittite => "+1 Ranged attack",
            CivId::Phoenician => "+30% Wood gather",
            CivId::Sumerian => "40 HP Villagers, +125 Farm Food",
            CivId::Persian => "+30% Hunting gather",
            CivId::Shang => "Villagers cost 35 Food",
            CivId::Yamato => "+30% Villager speed, -25% Cavalry cost",
            CivId::Choson => "+20 Infantry HP, +2 Tower range",
            CivId::Roman => "-15% Building wood cost",
            CivId::Carthage => "+20% Cavalry & Chariot HP",
            CivId::Palmyra => "+50G start, 75F Vil (+1 arm, +25% gather)",
            CivId::Macedonian => "+2 Line of Sight all units",
        }
    }

    pub fn dat_civ_index(self) -> usize {
        self as usize
    }

    pub fn bonus(self) -> CivBonus {
        let mut b = CivBonus::default();
        match self {
            CivId::Egyptian => {
                b.gold_gather_mult = 1.20;
                b.chariot_hp_mult = 1.33;
            }
            CivId::Greek => {
                b.infantry_speed_mult = 1.20;
            }
            CivId::Babylonian => {
                b.stone_gather_mult = 1.30;
                b.tower_hp_mult = 1.60;
            }
            CivId::Assyrian => {
                b.villager_speed_mult = 1.30;
                b.archer_reload_mult = 0.75;
            }
            CivId::Minoan => {
                b.farm_food_bonus = 60.0;
                b.archer_range_bonus = 1.0;
            }
            CivId::Hittite => {
                b.ranged_attack_bonus = 1.0;
            }
            CivId::Phoenician => {
                b.wood_gather_mult = 1.30;
            }
            CivId::Sumerian => {
                b.villager_hp_bonus = 15.0;
                b.farm_food_bonus = 125.0;
            }
            CivId::Persian => {
                b.hunt_gather_mult = 1.30;
            }
            CivId::Shang => {
                b.villager_food_cost = Some(35.0);
            }
            CivId::Yamato => {
                b.villager_speed_mult = 1.30;
                b.cavalry_cost_mult = 0.75;
            }
            CivId::Choson => {
                b.infantry_hp_bonus = 20.0;
                b.tower_range_bonus = 2.0;
            }
            CivId::Roman => {
                b.building_wood_cost_mult = 0.85;
            }
            CivId::Carthage => {
                b.cavalry_hp_mult = 1.20;
                b.chariot_hp_mult = 1.20;
            }
            CivId::Palmyra => {
                b.starting_gold_bonus = 50.0;
                b.villager_food_cost = Some(75.0);
                b.villager_armor_bonus = 1.0;
                b.villager_work_mult = 1.25;
            }
            CivId::Macedonian => {
                b.los_bonus = 2.0;
            }
        }
        b
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CivBonus {
    pub villager_food_cost: Option<f32>,
    pub villager_speed_mult: f32,
    pub villager_hp_bonus: f32,
    pub villager_armor_bonus: f32,
    pub villager_work_mult: f32,
    pub wood_gather_mult: f32,
    pub gold_gather_mult: f32,
    pub stone_gather_mult: f32,
    pub hunt_gather_mult: f32,
    pub farm_food_bonus: f32,
    pub building_wood_cost_mult: f32,
    pub cavalry_cost_mult: f32,
    pub cavalry_hp_mult: f32,
    pub chariot_hp_mult: f32,
    pub infantry_speed_mult: f32,
    pub infantry_hp_bonus: f32,
    pub archer_reload_mult: f32,
    pub archer_range_bonus: f32,
    pub ranged_attack_bonus: f32,
    pub tower_hp_mult: f32,
    pub tower_range_bonus: f32,
    pub los_bonus: f32,
    pub starting_gold_bonus: f32,
}

impl Default for CivBonus {
    fn default() -> Self {
        Self {
            villager_food_cost: None,
            villager_speed_mult: 1.0,
            villager_hp_bonus: 0.0,
            villager_armor_bonus: 0.0,
            villager_work_mult: 1.0,
            wood_gather_mult: 1.0,
            gold_gather_mult: 1.0,
            stone_gather_mult: 1.0,
            hunt_gather_mult: 1.0,
            farm_food_bonus: 0.0,
            building_wood_cost_mult: 1.0,
            cavalry_cost_mult: 1.0,
            cavalry_hp_mult: 1.0,
            chariot_hp_mult: 1.0,
            infantry_speed_mult: 1.0,
            infantry_hp_bonus: 0.0,
            archer_reload_mult: 1.0,
            archer_range_bonus: 0.0,
            ranged_attack_bonus: 0.0,
            tower_hp_mult: 1.0,
            tower_range_bonus: 0.0,
            los_bonus: 0.0,
            starting_gold_bonus: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CivChoice {
    Random,
    Fixed(CivId),
}

impl CivChoice {
    pub fn label(self) -> &'static str {
        match self {
            CivChoice::Random => "Random",
            CivChoice::Fixed(c) => c.name(),
        }
    }

    pub fn resolve(self, rng: &mut ChaCha8Rng) -> CivId {
        match self {
            CivChoice::Fixed(c) => c,
            CivChoice::Random => CivId::ALL[rng.gen_range(0..CivId::ALL.len())],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MapType {
    HillCountry,
    Highland,
    Continental,
    Inland,
}

impl MapType {
    pub const ALL: [MapType; 4] = [
        MapType::HillCountry,
        MapType::Highland,
        MapType::Continental,
        MapType::Inland,
    ];

    pub fn name(self) -> &'static str {
        match self {
            MapType::HillCountry => "Hill Country (No Water)",
            MapType::Highland => "Highland (No Water)",
            MapType::Continental => "Continental",
            MapType::Inland => "Inland (Corner Lakes)",
        }
    }

    pub fn has_water(self) -> bool {
        matches!(self, MapType::Continental | MapType::Inland)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MapSize {
    Tiny,
    Small,
    Medium,
    Large,
    Huge,
}

impl MapSize {
    pub const ALL: [MapSize; 5] = [
        MapSize::Tiny,
        MapSize::Small,
        MapSize::Medium,
        MapSize::Large,
        MapSize::Huge,
    ];

    pub fn name(self) -> &'static str {
        match self {
            MapSize::Tiny => "Tiny (72x72)",
            MapSize::Small => "Small (96x96)",
            MapSize::Medium => "Medium (120x120)",
            MapSize::Large => "Large (144x144)",
            MapSize::Huge => "Huge (180x180)",
        }
    }

    pub fn tiles(self) -> usize {
        match self {
            MapSize::Tiny => 72,
            MapSize::Small => 96,
            MapSize::Medium => 120,
            MapSize::Large => 144,
            MapSize::Huge => 180,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RevealMode {
    Normal,
    Explored,
    AllVisible,
}

impl RevealMode {
    pub const ALL: [RevealMode; 3] = [
        RevealMode::Normal,
        RevealMode::Explored,
        RevealMode::AllVisible,
    ];

    pub fn name(self) -> &'static str {
        match self {
            RevealMode::Normal => "Normal",
            RevealMode::Explored => "Explored",
            RevealMode::AllVisible => "All Visible",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerSlot {
    pub is_human: bool,
    pub civ: CivChoice,
    pub color_idx: u8,
    pub team: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameConfig {
    pub players: Vec<PlayerSlot>,
    pub map_type: MapType,
    pub map_size: MapSize,
    pub pop_limit: u16,
    pub game_speed: f32,
    pub reveal_mode: RevealMode,
    pub seed: u64,
    pub no_walls_or_towers: bool,
    pub bronze_age_combat_only: bool,
    /// Simulation-loop settings: step length, speed, unit-AI schedule.
    #[serde(default)]
    pub sim: crate::sim::SimConfig,
}

impl Default for GameConfig {
    fn default() -> Self {
        Self {
            players: vec![
                PlayerSlot {
                    is_human: true,
                    civ: CivChoice::Random,
                    color_idx: 0, // Blue
                    team: 1,
                },
                PlayerSlot {
                    is_human: false,
                    civ: CivChoice::Random,
                    color_idx: 1, // Red
                    team: 2,
                },
            ],
            map_type: MapType::HillCountry,
            map_size: MapSize::Medium,
            pop_limit: 200,
            game_speed: 2.0,
            reveal_mode: RevealMode::Normal,
            seed: 42,
            no_walls_or_towers: false,
            bronze_age_combat_only: false,
            sim: crate::sim::SimConfig::default(),
        }
    }
}

impl GameConfig {
    pub fn solo(civ: CivChoice, seed: u64) -> Self {
        Self {
            players: vec![PlayerSlot {
                is_human: true,
                civ,
                color_idx: 0,
                team: 1,
            }],
            seed,
            ..Default::default()
        }
    }

    pub fn with_player_count(&mut self, count: usize) {
        let clamped = count.clamp(1, 8);
        while self.players.len() < clamped {
            let i = self.players.len();
            self.players.push(PlayerSlot {
                is_human: false,
                civ: CivChoice::Random,
                color_idx: (i % 8) as u8,
                team: if i % 2 == 0 { 1 } else { 2 },
            });
        }
        self.players.truncate(clamped);
    }
}
