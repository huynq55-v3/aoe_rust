//! CartPole-v1 (Gymnasium's `cartpole.py`), vectorized: Euler integration, 500-step limit,
//! reward 1 per step, two actions (push left / right).

use crate::rng::Rng;
use crate::vecenv::{Episode, VecEnv};

const GRAVITY: f32 = 9.8;
const MASS_CART: f32 = 1.0;
const MASS_POLE: f32 = 0.1;
const TOTAL_MASS: f32 = MASS_CART + MASS_POLE;
const HALF_LEN: f32 = 0.5;
const POLE_MASS_LEN: f32 = MASS_POLE * HALF_LEN;
const FORCE: f32 = 10.0;
const TAU: f32 = 0.02;
const THETA_LIMIT: f32 = 12.0 * 2.0 * std::f32::consts::PI / 360.0;
const X_LIMIT: f32 = 2.4;
pub const MAX_STEPS: u32 = 500;

pub struct CartPole {
    s: Vec<[f32; 4]>,
    t: Vec<u32>,
    ret: Vec<f32>,
    rng: Rng,
}

impl CartPole {
    pub fn new(n: usize, seed: u64) -> Self {
        CartPole { s: vec![[0.0; 4]; n], t: vec![0; n], ret: vec![0.0; n], rng: Rng::new(seed) }
    }
    fn init(&mut self, i: usize) {
        for k in 0..4 {
            self.s[i][k] = self.rng.range(-0.05, 0.05);
        }
        self.t[i] = 0;
        self.ret[i] = 0.0;
    }
    fn write(&self, i: usize, obs: &mut [f32], mask: &mut [bool]) {
        obs[i * 4..i * 4 + 4].copy_from_slice(&self.s[i]);
        mask[i * 2] = true;
        mask[i * 2 + 1] = true;
    }
}

impl VecEnv for CartPole {
    fn n_envs(&self) -> usize {
        self.s.len()
    }
    fn obs_dim(&self) -> usize {
        4
    }
    fn n_actions(&self) -> usize {
        2
    }
    fn reset(&mut self, obs: &mut [f32], mask: &mut [bool]) {
        for i in 0..self.s.len() {
            self.init(i);
            self.write(i, obs, mask);
        }
    }
    fn step(&mut self, act: &[usize], obs: &mut [f32], mask: &mut [bool], rew: &mut [f32], done: &mut [bool]) -> Vec<Episode> {
        let mut eps = Vec::new();
        for i in 0..self.s.len() {
            let [x, xd, th, thd] = self.s[i];
            let f = if act[i] == 1 { FORCE } else { -FORCE };
            let (c, s) = (th.cos(), th.sin());
            let temp = (f + POLE_MASS_LEN * thd * thd * s) / TOTAL_MASS;
            let thacc = (GRAVITY * s - c * temp) / (HALF_LEN * (4.0 / 3.0 - MASS_POLE * c * c / TOTAL_MASS));
            let xacc = temp - POLE_MASS_LEN * thacc * c / TOTAL_MASS;
            self.s[i] = [x + TAU * xd, xd + TAU * xacc, th + TAU * thd, thd + TAU * thacc];
            self.t[i] += 1;
            rew[i] = 1.0;
            self.ret[i] += 1.0;
            let [x, _, th, _] = self.s[i];
            let fell = x.abs() > X_LIMIT || th.abs() > THETA_LIMIT;
            // Truncation at 500 steps is treated as terminal (no bootstrap), like SB3's
            // default handling; it only makes values near the limit slightly pessimistic.
            done[i] = fell || self.t[i] >= MAX_STEPS;
            if done[i] {
                eps.push(Episode { ret: self.ret[i], len: self.t[i], success: !fell });
                self.init(i);
            }
            self.write(i, obs, mask);
        }
        eps
    }
}
