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

    /// One-line summary of the civ effect in the RoR DAT (`tribe_effect`). The gameplay
    /// values come from the effect itself (`crate::tech`), not from this text.
    pub fn short_bonus(self) -> &'static str {
        match self {
            CivId::Egyptian => "Gold miners +0.2 rate +2 carry, Chariots HP x1.33, Priests +3 range",
            CivId::Greek => "Phalanx & war boats +0.3 speed",
            CivId::Babylonian => "Stone miners +0.2 rate +3 carry, Walls & towers HP x2",
            CivId::Assyrian => "Villagers +0.2 speed, Archers reload 1.1",
            CivId::Minoan => "Boats cost x0.7, Composite Bowman +2 range, Farms +60",
            CivId::Hittite => "Archers +1 attack, Siege HP x2, War boats +4 range",
            CivId::Phoenician => "Lumberjacks +0.2 rate +3 carry, Elephants cost x0.75",
            CivId::Sumerian => "Villagers +15 HP, Farms +250, Siege reload 3.5",
            CivId::Persian => "Hunters +0.3 rate +3 carry, Elephants +0.5 speed",
            CivId::Shang => "Villagers cost 35, Walls HP x2",
            CivId::Yamato => "Villagers +0.2 speed, Cavalry cost x0.75, Boats HP x1.3",
            CivId::Choson => "Towers +2 range, Legion +80 HP, Priests cost x0.68",
            CivId::Roman => "Buildings cost x0.85, Towers x0.5, Swordsmen reload 1.0",
            CivId::Carthage => "Phalanx & elephants HP x1.25, Transports faster",
            CivId::Palmyra => "Villagers +0.2 work rate, +1 armor, cost x1.5; free tribute",
            CivId::Macedonian => "Most units +2 LOS, Phalanx +2 pierce armor, Siege cost x0.5",
        }
    }

    pub fn dat_civ_index(self) -> usize {
        self as usize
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

    /// `TRIBE_Game::start_game` (`tribegam.cpp:2865`): a random civ is
    /// `rand() * CIVILIZATION_COUNT / 0x7FFF + CIVILIZATION_FIRST` from the game RNG.
    /// `rand() == 0x7FFF` gives 17 in the original (out of range); clamped here.
    pub fn resolve(self, rand: &mut crate::sim::MsvcRand) -> CivId {
        match self {
            CivChoice::Fixed(c) => c,
            CivChoice::Random => {
                let n = CivId::ALL.len() as i32;
                let id = rand.rand() * n / crate::sim::MsvcRand::RAND_MAX + 1;
                CivId::ALL[(id.clamp(1, n) - 1) as usize]
            }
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

    /// Index into `DatFile::random_maps` (`TRIBE_Game::MapType`; the RMM reads
    /// `maps[map_type]` by position, not by the stored `map_id`).
    pub fn dat_index(self) -> usize {
        match self {
            MapType::Inland => 3,
            MapType::Highland => 4,
            MapType::Continental => 5,
            MapType::HillCountry => 7,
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
            MapSize::Huge => 200, // TRIBE_MAP_DIMENSION_HUGE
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
    /// "Full tech tree": effect 210 instead of the civ effect (`tworld.cpp:797`). The
    /// original then also skips the civ bonus.
    #[serde(default)]
    pub full_tech_tree: bool,
    /// Lobby "randomize positions": off keeps allies' lands next to each other
    /// (`add_land_module` team swap, `fixed_position = !randomizePositions()`).
    #[serde(default)]
    pub randomize_positions: bool,
    /// Simulation-loop settings: step length, speed, unit-AI schedule.
    #[serde(default)]
    pub sim: crate::sim::SimConfig,
    /// Cheat codes typed in chat are accepted.
    #[serde(default)]
    pub cheats: bool,
    /// Farms never run out: always a full load (attribute 36, 250 food). The original
    /// empties a farm unless it is stopped (`RGE_Action_Make` timer); set false for that.
    #[serde(default = "default_true")]
    pub infinite_farms: bool,
    /// Training option (not in the original): no player may advance past this age. `None`
    /// (the default) leaves ages open.
    #[serde(default)]
    pub max_age: Option<crate::types::Age>,
    /// Starting stock (`TRIBE_Game::ResourceLevel`, `tworld.cpp:806-831`): `None` keeps the
    /// default; see [`ResourceLevel`].
    #[serde(default)]
    pub resource_level: Option<ResourceLevel>,
}

/// The game setup's starting resources.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResourceLevel {
    /// 200 food, 200 wood, 0 gold, 100 stone.
    Low,
    /// 500 food, 500 wood, 0 gold, 250 stone.
    Medium,
    /// 1000 food, 1000 wood, 0 gold, 750 stone.
    High,
}

impl ResourceLevel {
    pub fn stock(self) -> crate::types::Resources {
        let (food, wood, stone) = match self {
            ResourceLevel::Low => (200.0, 200.0, 100.0),
            ResourceLevel::Medium => (500.0, 500.0, 250.0),
            ResourceLevel::High => (1000.0, 1000.0, 750.0),
        };
        crate::types::Resources { food, wood, gold: 0.0, stone }
    }
}

fn default_true() -> bool {
    true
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
            full_tech_tree: false,
            randomize_positions: false,
            sim: crate::sim::SimConfig::default(),
            cheats: false,
            infinite_farms: true,
            max_age: None,
            resource_level: None,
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
