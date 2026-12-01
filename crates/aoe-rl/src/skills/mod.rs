//! Scripted skills (docs/HIERARCHY_DRAFT.md): each owns some units, is ticked once a frame
//! on the world and gives commands, and ends with a status for the skill that called it.

pub mod elephant;
pub mod gazelle;
pub mod build;
pub mod harvest;
pub mod scout;
pub mod age;

use aoe_core::{Command, PlayerId};

pub const P1: PlayerId = PlayerId(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Running,
    Done,
    /// Could not be done (the caller picks something else).
    Failed,
}

pub type Cmds = Vec<(PlayerId, Command)>;
