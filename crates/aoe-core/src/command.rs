use crate::fog::FogState;
use crate::types::{Age, EntityId, PlayerId, ResourceType, Resources, UnitKind};
use glam::Vec2;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Command {
    Move { units: Vec<EntityId>, target: Vec2 },
    AttackMove { units: Vec<EntityId>, target: Vec2 },
    AttackUnit { units: Vec<EntityId>, target: EntityId },
    Gather { units: Vec<EntityId>, target: EntityId },
    DropOff { units: Vec<EntityId>, dropoff: EntityId },
    Build { builders: Vec<EntityId>, kind: UnitKind, tile: (i32, i32) },
    RepairOrBuild { builders: Vec<EntityId>, target: EntityId },
    /// `TRIBE_Command_Queue` with `train_count` 1: one more `kind` in the building's queue,
    /// paid now. A different unit than the last queued one empties the queue first (with a
    /// refund).
    Train { building: EntityId, kind: UnitKind },
    /// `TRIBE_Command_Queue` with `train_count` -1 (right click): one `kind` out of the
    /// queue, refunded; the one in training loses its progress if it was the last.
    Untrain { building: EntityId, kind: UnitKind },
    AdvanceAge { town_center: EntityId },
    SetRally { building: EntityId, target: Vec2 },
    /// `TRIBE_Command_Research`: research DAT tech `tech` at `building`.
    Research { building: EntityId, tech: u16 },
    /// `Stop`; on a building it cancels the research there with a refund.
    Stop { units: Vec<EntityId> },
    /// Priests heal an own or allied unit (`TRIBE_Action_Heal`).
    Heal { units: Vec<EntityId>, target: EntityId },
    /// `TRIBE_Command_Build_Wall`: a line of wall foundations between two tiles.
    BuildWall { builders: Vec<EntityId>, from: (i32, i32), to: (i32, i32) },
    /// Cheat (only with `GameConfig::cheats`): "resource" gives 1000 of each resource.
    Cheat { code: String },
    /// Delete key (`TRIBE_Command::do_command_cancel_build` → `cancel_object`): a foundation
    /// is cancelled with a partial refund, anything else just dies.
    Delete { target: EntityId },
    /// `TRIBE_Command_Attack_Ground` → `RGE_Combat_Object::attack(x, y, 0, 1)`: keep
    /// firing at a spot (the UI offers it to missile units with a blast radius).
    AttackGround { units: Vec<EntityId>, target: Vec2 },
    /// Tribute (`TRIBE_Command::do_command_give_attribute`, `tcommand.cpp:453`): `to` gets
    /// `amount` of `resource`; the sender pays `amount × (1 + fee)`, fee = player attribute
    /// 46 (0.25 in the DAT, 0 for Palmyra and after Coinage). With less than that in stock
    /// the sender pays everything it has and `to` gets `stock × (1 − fee)`. Any other
    /// player may receive it, allied or not.
    Tribute { to: PlayerId, resource: ResourceType, amount: f32 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObservedEntity {
    pub id: EntityId,
    pub owner: PlayerId,
    pub kind: UnitKind,
    pub pos: Vec2,
    pub hp: f32,
    pub max_hp: f32,
    pub is_completed: bool,
    pub is_idle: bool,
    pub carry_type: Option<ResourceType>,
    pub carry_amount: f32,
    pub resource_left: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Observation {
    pub tick: u64,
    pub player: PlayerId,
    pub resources: Resources,
    pub age: Age,
    pub pop: u16,
    pub pop_cap: u16,
    pub winner: Option<PlayerId>,
    pub own_entities: Vec<ObservedEntity>,
    pub visible_enemies: Vec<ObservedEntity>,
    pub known_resources: Vec<ObservedEntity>,
    /// Fog ghosts (`RGE_Doppleganger_Object`): objects as last seen, on explored tiles the
    /// player does not see now — enemy buildings it lost sight of, resources used up
    /// out of its sight.
    #[serde(default)]
    pub remembered: Vec<ObservedEntity>,
    pub fog: Vec<FogState>,
}
