//! Batched environments with action masks and auto-reset.

pub trait VecEnv {
    fn n_envs(&self) -> usize;
    fn obs_dim(&self) -> usize;
    fn n_actions(&self) -> usize;
    /// Fills `obs` (n_envs × obs_dim) and `mask` (n_envs × n_actions, true = allowed).
    fn reset(&mut self, obs: &mut [f32], mask: &mut [bool]);
    /// Steps every env; a finished env is reset and its new first observation written.
    /// Returns (return, length, success) of the episodes that finished.
    fn step(&mut self, act: &[usize], obs: &mut [f32], mask: &mut [bool], rew: &mut [f32], done: &mut [bool]) -> Vec<Episode>;
}

#[derive(Debug, Clone, Copy)]
pub struct Episode {
    pub ret: f32,
    pub len: u32,
    pub success: bool,
}
