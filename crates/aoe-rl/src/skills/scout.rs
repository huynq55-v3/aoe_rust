//! `TrinhSát`, scripted (the M1a policy is for its own env): one unit walks to the
//! unexplored walkable tile with the least (walk from the unit + distance from home), so it
//! opens the map in rings round home; a new target when that tile is seen.

use super::belief::SeenObject;
use super::{Belief, Ctx, Skill, Status, drain_cargo};
use aoe_core::{Command, EntityId, EntityState, FogState, PlayerId, UnitKind};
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
    vil_hp: f32,
    fighting: Option<EntityId>,
    cancelling: bool,
    drain_ticks: u32,
}

impl Scout {
    pub fn new(unit: EntityId, home: Vec2) -> Self {
        Self {
            unit,
            home,
            target: None,
            stuck: 0,
            best: f32::INFINITY,
            skip: Vec::new(),
            sector: None,
            vil_hp: f32::INFINITY,
            fighting: None,
            cancelling: false,
            drain_ticks: 0,
        }
    }

    /// Scouts only the sector round `angle` (± `half`), seen from home; a new target now.
    pub fn set_sector(&mut self, angle: f32, half: f32) {
        self.sector = Some((angle, half));
        self.target = None;
    }

    pub fn is_fighting(&self) -> bool {
        self.fighting.is_some()
    }
}

impl Skill for Scout {
    fn step(&mut self, ctx: &mut Ctx, belief: &Belief) -> Status {
        let Some(u) = belief.own_entity(self.unit).filter(|e| e.is_alive()) else {
            return Status::Failed;
        };
        if self.cancelling {
            return if drain_cargo(ctx, belief, &[self.unit], &mut self.drain_ticks) {
                Status::Cancelled
            } else {
                Status::Running
            };
        }

        let bitten = u.hp < self.vil_hp;
        self.vil_hp = u.hp;

        if let Some(lid) = self.fighting {
            let lion = belief
                .wildlife_by_id(lid)
                .filter(|l| l.is_live_wildlife() && l.visible_now && l.aggro == Some(self.unit));
            match lion {
                None => {
                    self.fighting = None;
                    self.target = None;
                }
                Some(_) => {
                    if matches!(u.state, EntityState::Idle) {
                        ctx.emit(Command::Gather { units: vec![self.unit], target: lid });
                    }
                    return Status::Running;
                }
            }
        }

        if bitten {
            let after: Vec<&SeenObject> = belief
                .live_wildlife(UnitKind::Lion)
                .filter(|l| l.visible_now && l.aggro == Some(self.unit))
                .collect();
            if let Some(lion) = after.first() {
                let (vs, ls) = (
                    ctx.world.stats_for(belief.player).get(UnitKind::Villager),
                    ctx.world.stats_for(PlayerId::GAIA).get(UnitKind::Lion),
                );
                let (v_dps, l_dps) = (vs.attack / vs.reload_time.max(0.1), ls.attack / ls.reload_time.max(0.1));
                let mut bites = 0.0;
                for (k, l) in after.iter().enumerate() {
                    let kill = l.hp / v_dps.max(0.01);
                    bites += kill * l_dps * (after.len() - k) as f32;
                }
                if bites < u.hp {
                    self.fighting = Some(lion.id);
                    ctx.emit(Command::Gather { units: vec![self.unit], target: lion.id });
                    return Status::Running;
                }
            }
        }

        if let Some((x, y)) = self.target {
            let d = u.pos.distance(Vec2::new(x as f32 + 0.5, y as f32 + 0.5));
            if d < self.best - 0.1 {
                self.best = d;
                self.stuck = 0;
            } else {
                self.stuck += 1;
            }
            // Stuck for 5 s (or 0.5 s idle on an unreachable target).
            if self.stuck > 5 * aoe_core::types::TICK_RATE as u32 || (matches!(u.state, EntityState::Idle) && self.stuck >= 15) {
                self.skip.push((x, y));
                self.target = None;
            } else if belief.fog_at(x, y) == FogState::Unexplored {
                return Status::Running;
            } else {
                self.target = None;
            }
        }

        let (mw, mh) = (belief.width as i32, belief.height as i32);
        let mut best: Option<((i32, i32), f32)> = None;
        for y in 0..mh {
            for x in 0..mw {
                if belief.fog_at(x, y) != FogState::Unexplored
                    || !ctx.world.map.is_walkable(x, y)
                    || self.skip.contains(&(x, y))
                {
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
        let Some((t, _)) = best else {
            ctx.emit(Command::Stop { units: vec![self.unit] });
            return Status::Done;
        };
        self.target = Some(t);
        self.best = f32::INFINITY;
        self.stuck = 0;
        ctx.emit(Command::Move {
            units: vec![self.unit],
            target: Vec2::new(t.0 as f32 + 0.5, t.1 as f32 + 0.5),
        });
        Status::Running
    }

    fn cancel(&mut self, ctx: &mut Ctx, belief: &Belief) -> Status {
        self.cancelling = true;
        self.fighting = None;
        self.target = None;
        self.step(ctx, belief)
    }

    fn value(&self, belief: &Belief) -> f32 {
        if self.cancelling { 0.0 } else { belief.unexplored_fraction() }
    }

    fn units(&self) -> Vec<EntityId> {
        vec![self.unit]
    }
}
