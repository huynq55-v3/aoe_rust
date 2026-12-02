//! Hierarchical skills (`docs/HIERARCHY_DRAFT.md`): every skill reads only [`Belief`],
//! emits commands exclusively through [`Ctx::emit`] (gated by `World::check_command`),
//! and implements graceful [`Skill::cancel`] (dropping off cargo before releasing units).

pub mod age;
pub mod belief;
pub mod build;
pub mod ctx;
pub mod elephant;
pub mod gazelle;
pub mod harvest;
pub mod scout;

pub use belief::{Belief, OwnEntity, SeenObject};
pub use ctx::{Ctx, EmitStats, drain_cargo};

use aoe_core::{Command, EntityId, PlayerId};

pub const P1: PlayerId = PlayerId(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Running,
    Done,
    /// Could not be done (the caller picks something else).
    Failed,
    /// Gracefully cancelled (carried cargo dropped off, owned units stopped & released).
    Cancelled,
}

pub type Cmds = Vec<(PlayerId, Command)>;

/// Common interface implemented by every leaf and macro skill.
pub trait Skill {
    fn step(&mut self, ctx: &mut Ctx, belief: &Belief) -> Status;
    fn cancel(&mut self, ctx: &mut Ctx, belief: &Belief) -> Status;
    fn value(&self, belief: &Belief) -> f32;
    fn units(&self) -> Vec<EntityId>;
}
