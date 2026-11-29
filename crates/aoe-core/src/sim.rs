//! Simulation clock, RNG and unit-AI scheduling.
//!
//! Mirrors `RGE_Game_World::update()` (`aoe1-decomp/src/world.cpp:1206`):
//! integer millisecond world time, per-step elapsed time capped at 100 ms and
//! scaled by game speed, and an MSVC `rand()` reseeded at the start of every step.

use serde::{Deserialize, Serialize};

/// Default step length in ms. Integer ms like the original; ~30 Hz.
pub const DEFAULT_STEP_MS: u32 = 33;
/// `RGE_Game_World::update`: `if (elapsed > 100) elapsed = 100;`
pub const MAX_ELAPSED_MS: u32 = 100;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SimClock {
    /// `world_time` (ms).
    pub world_time_ms: u32,
    /// `world_time_delta` (ms) of the current step.
    pub delta_ms: u32,
    /// `world_time_delta_seconds` = `delta_ms * 0.001`.
    pub dt: f32,
}

impl SimClock {
    /// Advances by `elapsed_ms` real ms at `game_speed`. Fractional ms are dropped, as in
    /// the original `world_time += (unsigned long)(elapsed * game_speed)`.
    pub fn advance(&mut self, elapsed_ms: u32, game_speed: f32) {
        let elapsed = elapsed_ms.min(MAX_ELAPSED_MS);
        self.delta_ms = (elapsed as f32 * game_speed) as u32;
        self.world_time_ms = self.world_time_ms.wrapping_add(self.delta_ms);
        self.dt = self.delta_ms as f32 * 0.001;
    }
}

/// MSVC CRT `srand`/`rand` (`debug_srand`/`debug_rand` in the decomp): LCG with 15-bit output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MsvcRand {
    state: u32,
}

impl MsvcRand {
    pub const RAND_MAX: i32 = 0x7fff;

    pub fn new(seed: u32) -> Self {
        Self { state: seed }
    }

    pub fn srand(&mut self, seed: u32) {
        self.state = seed;
    }

    pub fn rand(&mut self) -> i32 {
        self.state = self.state.wrapping_mul(214_013).wrapping_add(2_531_011);
        ((self.state >> 16) & 0x7fff) as i32
    }
}

/// When unit AI (`UnitAIModule::update`) runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiSchedule {
    /// Original behaviour (`com_obj.cpp:504`): only the units of the player whose turn it is
    /// run AI, inline right after their own object update, with the time the player
    /// accumulated since its last turn. `player_turn` rotates over all players incl. Gaia.
    /// Asymmetric between players; use to validate against decomp traces.
    PlayerTurn,
    /// AI runs in its own phase after all objects updated, so every unit sees the same
    /// world state. Each unit runs once every `period_ms`, phase-shifted by its spawn
    /// sequence so no player is favoured. Each unit gets the time it accumulated since its
    /// last run.
    ///
    /// `period_ms == 0` means "original average latency": `num_players_incl_gaia * step_ms`.
    /// `period_ms <= step_ms` runs AI every step.
    Interval { period_ms: u32 },
}

impl Default for AiSchedule {
    fn default() -> Self {
        AiSchedule::Interval { period_ms: 0 }
    }
}

/// Simulation-loop settings (separate from the lobby `GameConfig`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SimConfig {
    /// Real ms fed to the clock per `World::step` (capped at 100).
    pub step_ms: u32,
    /// Multiplier applied to `step_ms`, like the original game speed. Keep 1.0 when the
    /// caller already scales speed by calling `step` more often (the client does).
    pub game_speed: f32,
    pub ai_schedule: AiSchedule,
}

impl Default for SimConfig {
    fn default() -> Self {
        Self {
            step_ms: DEFAULT_STEP_MS,
            game_speed: 1.0,
            ai_schedule: AiSchedule::default(),
        }
    }
}

/// Events delivered to a unit's AI (`UnitAIModule::notify` → notify queue).
/// Queued by the simulation and consumed when that unit's AI next runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Notify {
    /// `UNIT_AI_NOTIFY_ATTACKED`, sent from `RGE_Combat_Object::damage`.
    Attacked { attacker: crate::types::EntityId },
}

// `UnitAIModule` action and order ids (`stat_obj.h`).
pub const AI_ACTION_ATTACK: i32 = 0x258;
pub const AI_ACTION_BUILD: i32 = 0x25A;
pub const AI_ACTION_HEAL: i32 = 0x25B;
pub const AI_ACTION_CONVERT: i32 = 0x25C;
pub const AI_ACTION_GATHER: i32 = 0x261;
pub const AI_ACTION_MOVE: i32 = 0x262;
pub const AI_ACTION_HUNT: i32 = 0x265;
pub const AI_ACTION_REPAIR: i32 = 0x26A;
pub const AI_ORDER_ATTACK: i32 = 0x2BC;
pub const AI_ORDER_BUILD: i32 = 0x2BE;
pub const AI_ORDER_HEAL: i32 = 0x2BF;
pub const AI_ORDER_CONVERT: i32 = 0x2C0;
pub const AI_ORDER_GATHER: i32 = 0x2C5;
pub const AI_ORDER_MOVE: i32 = 0x2C6;
pub const AI_ORDER_HUNT: i32 = 0x2C9;
pub const AI_ORDER_REPAIR: i32 = 0x2CE;

/// An order waiting in `UnitAIModule::orderQueueValue` (only the fields used here).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct QueuedOrder {
    pub order: i32,
    pub target: Option<crate::types::EntityId>,
    pub pos: glam::Vec2,
}

/// `UnitAIModule` state of one object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnitAi {
    /// `currentOrderValue` (-1: none).
    pub order: i32,
    /// `lastOrderValue`.
    pub last_order: i32,
    /// `currentActionValue` (-1: none).
    pub action: i32,
    /// `currentTargetValue`.
    pub target: Option<crate::types::EntityId>,
    /// `currentTargetX/YValue`: where the target was when the order or attack began.
    pub target_pos: glam::Vec2,
    /// `idleTimerValue`, ms.
    pub idle_timer: u32,
    /// `adjustedIdleTimeoutValue`, ms (0: not rolled yet).
    pub idle_timeout: u32,
    /// `attackingUnitsValue`.
    pub attackers: Vec<crate::types::EntityId>,
    /// `orderQueueValue`.
    pub queue: Vec<QueuedOrder>,
    /// `stopAfterTargetKilledValue`.
    #[serde(default)]
    pub stop_after_kill: bool,
}

impl Default for UnitAi {
    fn default() -> Self {
        Self {
            order: -1,
            last_order: -1,
            action: -1,
            target: None,
            target_pos: glam::Vec2::new(-1.0, -1.0),
            idle_timer: 0,
            idle_timeout: 0,
            attackers: Vec::new(),
            queue: Vec::new(),
            stop_after_kill: false,
        }
    }
}

/// Maps a user seed (often 0, 1, 2, ...) to the 32-bit value passed to `srand`.
/// MSVC `rand()` mixes small seeds poorly (the first output after `srand(0..1000)` is
/// always < 0x0D00), while the original seeds from the clock or a previous `rand()`.
/// SplitMix64 keeps runs reproducible per seed and spreads nearby seeds.
pub fn srand_seed(seed: u64) -> u32 {
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)) as u32
}

/// Deterministic per-unit AI RNG seed, independent of the order units run AI in.
pub fn ai_seed(world_seed: u64, world_time_ms: u32, unit_seq: u64) -> u32 {
    let mut h = world_seed ^ 0x9E37_79B9_7F4A_7C15;
    for v in [world_time_ms as u64, unit_seq] {
        h ^= v.wrapping_add(0x9E37_79B9_7F4A_7C15).wrapping_add(h << 6).wrapping_add(h >> 2);
        h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    }
    (h ^ (h >> 31)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn msvc_rand_matches_crt() {
        // MSVC: srand(1); rand() x3 -> 41, 18467, 6334
        let mut r = MsvcRand::new(1);
        assert_eq!([r.rand(), r.rand(), r.rand()], [41, 18467, 6334]);
    }

    #[test]
    fn clock_caps_and_truncates() {
        let mut c = SimClock::default();
        c.advance(250, 1.5);
        assert_eq!(c.delta_ms, 150);
        c.advance(33, 1.5);
        assert_eq!(c.delta_ms, 49); // 49.5 truncated
        assert_eq!(c.world_time_ms, 199);
    }
}
