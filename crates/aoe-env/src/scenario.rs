//! Scenarios: how an episode's world is built and when it ends early.

use crate::{Controller, MAX_PLAYERS, Side};
use aoe_assets::DatFile;
use aoe_core::{CivChoice, CivId, Command, GameConfig, MapSize, PlayerId, PlayerSlot, UnitKind, World};
use glam::Vec2;

#[derive(Debug, Clone)]
pub enum Scenario {
    /// A normal random-map game, two sides of 1..=7 players (2..=8 in total).
    Match { map_size: MapSize, side_a: Vec<Controller>, side_b: Vec<Controller>, pop_limit: u16 },
    /// M1 skill arena on Tiny: P1 (side A, RL) has `scouts` Scouts and nothing else; P2
    /// (side B, idle "human") has its Town Center and `villagers` villagers gathering.
    /// Wildlife, artifacts and ruins are removed; trees, berries and mines stay.
    /// Ends when all P2 villagers or all P1 scouts are dead.
    ScoutRaid { scouts: u8, villagers: u8 },
}

pub(crate) struct Built {
    pub world: World,
    /// Player i+1's side and controller.
    pub slots: Vec<(Side, Controller)>,
}

/// Players' slots for two sides; teams 2 and 3, all `is_human` (see lib.rs).
pub fn two_side_config(map_size: MapSize, a: usize, b: usize, seed: u64) -> GameConfig {
    assert!(a >= 1 && b >= 1 && a + b <= MAX_PLAYERS, "need two sides, 2..=8 players (got {a} + {b})");
    let mut cfg = GameConfig::default();
    cfg.map_size = map_size;
    cfg.seed = seed;
    cfg.players = (0..a + b)
        .map(|i| PlayerSlot {
            is_human: true,
            civ: CivChoice::Random,
            color_idx: i as u8,
            team: if i < a { Side::A.team() } else { Side::B.team() },
        })
        .collect();
    cfg
}

pub fn open_tile_near(w: &World, p: Vec2) -> Vec2 {
    // First pass: walkable 3x3 and no object within 1.5 tiles (units spawned on top of each
    // other block each other's paths and never move). Second pass: walkable 3x3 only.
    for spaced in [true, false] {
        for r in 0..40i32 {
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx.abs() != r && dy.abs() != r {
                        continue;
                    }
                    let (x, y) = (p.x as i32 + dx, p.y as i32 + dy);
                    let c = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                    if (-1..=1).all(|oy| (-1..=1).all(|ox| w.map.is_walkable(x + ox, y + oy)))
                        && (!spaced || !w.entities.iter().any(|e| e.pos.distance(c) < 1.5))
                    {
                        return c;
                    }
                }
            }
        }
    }
    panic!("no open tile near {p:?}");
}

impl Scenario {
    pub(crate) fn build(&self, seed: u64, dat: Option<&DatFile>) -> Built {
        match self {
            Scenario::Match { map_size, side_a, side_b, pop_limit } => {
                let mut cfg = two_side_config(*map_size, side_a.len(), side_b.len(), seed);
                cfg.pop_limit = *pop_limit;
                let slots = side_a
                    .iter()
                    .map(|&c| (Side::A, c))
                    .chain(side_b.iter().map(|&c| (Side::B, c)))
                    .collect();
                Built { world: World::new(cfg, dat), slots }
            }
            Scenario::ScoutRaid { scouts, villagers } => {
                let mut cfg = two_side_config(MapSize::Tiny, 1, 1, seed);
                // Fixed civs keep unit costs, hence rewards, the same in every episode
                // (Palmyra villagers cost 75 food, others 50).
                for s in &mut cfg.players {
                    s.civ = CivChoice::Fixed(CivId::Greek);
                }
                let mut w = World::new(cfg, dat);
                let (p1, p2) = (PlayerId(1), PlayerId(2));
                let home = w.player_spawns[1];
                let mut keep_vils = *villagers as usize;
                // P1 loses everything; P2 keeps its TC and up to `villagers` villagers;
                // wildlife goes (no hunting, no wolves).
                w.retain_entities(|e| {
                    if e.owner == p1 || e.kind.is_wildlife() || e.kind.is_artifact() || e.kind == UnitKind::Ruins {
                        return false;
                    }
                    if e.owner == p2 && e.kind == UnitKind::Villager {
                        if keep_vils == 0 {
                            return false;
                        }
                        keep_vils -= 1;
                    }
                    e.owner != p2 || matches!(e.kind, UnitKind::Villager | UnitKind::TownCenter)
                });
                for _ in 0..keep_vils {
                    let at = open_tile_near(&w, home + Vec2::new(3.0, 3.0));
                    w.spawn_entity(p2, UnitKind::Villager, at, 0, 1.0, (at.x as i32, at.y as i32));
                }
                // Scouts start 22 tiles from P2's TC, towards the map centre.
                let centre = Vec2::new(w.map.width as f32, w.map.height as f32) * 0.5;
                let dir = (centre - home).try_normalize().unwrap_or(Vec2::X);
                let start = open_tile_near(&w, home + dir * 22.0);
                for k in 0..*scouts {
                    let at = open_tile_near(&w, start + Vec2::new(k as f32, 0.0));
                    w.spawn_entity(p1, UnitKind::Scout, at, 0, 1.0, (at.x as i32, at.y as i32));
                }
                // P2's villagers gather the resource nearest to them.
                let res: Vec<_> = w
                    .entities
                    .iter()
                    .filter(|e| e.owner.is_gaia() && e.kind.resource_yield().is_some() && e.resource_left > 0.0)
                    .map(|e| (e.id, e.pos))
                    .collect();
                let vils: Vec<_> =
                    w.entities.iter().filter(|e| e.owner == p2 && e.kind == UnitKind::Villager).map(|e| (e.id, e.pos)).collect();
                let cmds: Vec<_> = vils
                    .iter()
                    .filter_map(|&(v, vp)| {
                        let t = res.iter().min_by(|a, b| a.1.distance(vp).total_cmp(&b.1.distance(vp)))?;
                        Some((p2, Command::Gather { units: vec![v], target: t.0 }))
                    })
                    .collect();
                w.step(&cmds);
                Built { world: w, slots: vec![(Side::A, Controller::Rl), (Side::B, Controller::Idle)] }
            }
        }
    }

    /// Scenario-specific end: `Some(winner)`.
    pub(crate) fn terminal(&self, w: &World, _sides: &[Option<Side>]) -> Option<Option<Side>> {
        match self {
            Scenario::Match { .. } => None,
            Scenario::ScoutRaid { .. } => {
                let alive = |p: PlayerId, k: UnitKind| w.entities.iter().any(|e| e.owner == p && e.kind == k && !e.is_dying());
                if !alive(PlayerId(2), UnitKind::Villager) {
                    Some(Some(Side::A))
                } else if !alive(PlayerId(1), UnitKind::Scout) {
                    Some(Some(Side::B))
                } else {
                    None
                }
            }
        }
    }
}
