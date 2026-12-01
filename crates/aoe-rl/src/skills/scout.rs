//! `TrinhSát`, scripted (the M1a policy is for its own env): one unit walks to the
//! unexplored walkable tile with the least (walk from the unit + distance from home), so it
//! opens the map in rings round home; a new target when that tile is seen. Runs until the
//! caller stops it. (The two-level reward of M1a v2 is for learning; this script only opens
//! fog.)

use super::{Cmds, P1, Status};
use aoe_core::{Command, EntityId, FogState, World};
use glam::Vec2;

#[derive(Clone)]
pub struct Scout {
    pub unit: EntityId,
    pub home: Vec2,
    target: Option<(i32, i32)>,
    /// Frames on the same target without getting nearer (unreachable: pick another).
    stuck: u32,
    best: f32,
    skip: Vec<(i32, i32)>,
    /// Only tiles whose direction from home is within `half` radians of `angle`.
    sector: Option<(f32, f32)>,
}

impl Scout {
    pub fn new(unit: EntityId, home: Vec2) -> Self {
        Self { unit, home, target: None, stuck: 0, best: f32::INFINITY, skip: Vec::new(), sector: None }
    }

    /// Scouts only the sector round `angle` (± `half`), seen from home; a new target now.
    pub fn set_sector(&mut self, angle: f32, half: f32) {
        self.sector = Some((angle, half));
        self.target = None;
    }

    pub fn tick(&mut self, w: &World, out: &mut Cmds) -> Status {
        let Some(u) = w.entity(self.unit).filter(|e| !e.is_dying() && e.hp > 0.0) else { return Status::Failed };
        if let Some((x, y)) = self.target {
            let d = u.pos.distance(Vec2::new(x as f32 + 0.5, y as f32 + 0.5));
            if d < self.best - 0.1 {
                self.best = d;
                self.stuck = 0;
            } else {
                self.stuck += 1;
            }
            // Stuck for 5 s.
            if self.stuck > 5 * aoe_core::types::TICK_RATE as u32 {
                self.skip.push((x, y));
                self.target = None;
            } else if w.view_state(P1, x, y) == FogState::Unexplored {
                return Status::Running;
            } else {
                self.target = None;
            }
        }
        let (mw, mh) = (w.map.width as i32, w.map.height as i32);
        let mut best: Option<((i32, i32), f32)> = None;
        for y in 0..mh {
            for x in 0..mw {
                if w.view_state(P1, x, y) != FogState::Unexplored || !w.map.is_walkable(x, y) || self.skip.contains(&(x, y)) {
                    continue;
                }
                let c = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                if let Some((a, half)) = self.sector {
                    let d = c - self.home;
                    let off = (d.y.atan2(d.x) - a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
                    if off.abs() > half {
                        continue;
                    }
                }
                let s = c.distance(u.pos) + c.distance(self.home);
                if best.is_none_or(|(_, b)| s < b) {
                    best = Some(((x, y), s));
                }
            }
        }
        let Some((t, _)) = best else { return Status::Done };
        self.target = Some(t);
        self.best = f32::INFINITY;
        self.stuck = 0;
        out.push((P1, Command::Move { units: vec![self.unit], target: Vec2::new(t.0 as f32 + 0.5, t.1 as f32 + 0.5) }));
        Status::Running
    }
}
