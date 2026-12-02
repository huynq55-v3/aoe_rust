//! RL for aoe_rust (pure Rust, burn). See docs/RL_DESIGN.md.
//!
//! M0.5: a self-checked PPO. `gae`, `net::masked_log_softmax` and `ppo::clipped_policy_loss`
//! are unit-tested against hand-computed values; `bin/ppo_check` trains CartPole and the
//! ScoutGoto arena.

pub mod envs;
pub mod skills;
pub mod entity_ppo;
pub mod gae;
pub mod net;
pub mod plan_net;
pub mod ppo;
pub mod rng;
pub mod spatial_ppo;
pub mod stream;
pub mod vecenv;
