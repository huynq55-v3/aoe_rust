use crate::config::RevealMode;
use crate::types::PlayerId;
use glam::Vec2;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum FogState {
    Unexplored = 0,
    Explored = 1,
    Visible = 2,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FogOfWar {
    pub width: usize,
    pub height: usize,
    pub grids: Vec<Vec<FogState>>,
}

impl FogOfWar {
    pub fn new(width: usize, height: usize, num_players: usize, mode: RevealMode) -> Self {
        let len = width * height;
        let init = match mode {
            RevealMode::Normal => FogState::Unexplored,
            RevealMode::Explored => FogState::Explored,
            RevealMode::AllVisible => FogState::Visible,
        };
        let total = num_players.clamp(1, 8) + 1;
        Self {
            width,
            height,
            grids: vec![vec![init; len]; total],
        }
    }

    pub fn grid(&self, player: PlayerId) -> &[FogState] {
        let idx = (player.0 as usize).min(self.grids.len().saturating_sub(1));
        &self.grids[idx]
    }

    pub fn grid_mut(&mut self, player: PlayerId) -> &mut [FogState] {
        let idx = (player.0 as usize).min(self.grids.len().saturating_sub(1));
        &mut self.grids[idx]
    }

    pub fn state_at(&self, player: PlayerId, x: i32, y: i32) -> FogState {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return FogState::Unexplored;
        }
        self.grid(player)[y as usize * self.width + x as usize]
    }

    pub fn begin_frame(&mut self, player: PlayerId, mode: RevealMode) {
        if mode == RevealMode::AllVisible {
            return;
        }
        for s in self.grid_mut(player) {
            if *s == FogState::Visible {
                *s = FogState::Explored;
            }
        }
    }

    pub fn reveal_circle(&mut self, player: PlayerId, center: Vec2, radius: f32) {
        let r = radius.max(2.0);
        let r_sq = r * r;
        let min_x = (center.x - r).floor().max(0.0) as usize;
        let max_x = ((center.x + r).ceil() as usize).min(self.width.saturating_sub(1));
        let min_y = (center.y - r).floor().max(0.0) as usize;
        let max_y = ((center.y + r).ceil() as usize).min(self.height.saturating_sub(1));

        let w = self.width;
        let grid = self.grid_mut(player);
        for y in min_y..=max_y {
            let dy = (y as f32 + 0.5) - center.y;
            let dy_sq = dy * dy;
            for x in min_x..=max_x {
                let dx = (x as f32 + 0.5) - center.x;
                if dx * dx + dy_sq <= r_sq {
                    grid[y * w + x] = FogState::Visible;
                }
            }
        }
    }
}
