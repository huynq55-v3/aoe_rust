//! A game as its config and every player's commands per tick: replaying it on the same
//! engine and DAT gives the same game (the simulation is deterministic, `tests/determinism.rs`).
//! `digests` are [`World::state_digest`] samples to check that the replay did not diverge.
//! A game that did not start as its config makes it (a drill whose map was edited first)
//! carries the edits as a [`WorldSetup`].

use crate::command::Command;
use crate::config::GameConfig;
use crate::types::{Age, EntityId, PlayerId, Resources, UnitKind};
use crate::world::World;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Replay {
    /// Which game of the producer this is (it grows by one per game).
    pub game_id: u64,
    pub config: GameConfig,
    /// Ticks the game lasted.
    pub ticks: u64,
    /// `(tick, player, command)`: commands given to `World::step` at that tick, in order.
    pub cmds: Vec<(u64, PlayerId, Command)>,
    /// `(tick, digest)` after the step that reached `tick`.
    pub digests: Vec<(u64, u64)>,
    /// A line about the game (e.g. its result).
    pub note: String,
    /// Edits made to the world built from `config` before the first tick (none for a game
    /// that starts as its config makes it).
    #[serde(default)]
    pub setup: Option<WorldSetup>,
    /// The lesson this game is (its name as `aoe-rl` parses it; empty: none said), e.g. for
    /// a demonstration played in the game client.
    #[serde(default)]
    pub lesson: String,
}

/// What was done to a fresh world before its first tick: entities removed and added, the
/// stock set, techs done, ages, tiles explored. `World::apply_setup` does it again.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorldSetup {
    pub removed: Vec<EntityId>,
    /// In id order.
    pub spawned: Vec<Spawn>,
    pub next_entity_id: u32,
    pub resources: Vec<(PlayerId, Resources)>,
    pub techs: Vec<(PlayerId, usize)>,
    pub ages: Vec<(PlayerId, Age)>,
    /// Per player, the tiles (`y * width + x`) explored after the edits and not before.
    pub explored: Vec<(PlayerId, Vec<u32>)>,
    /// Areas seen for good (`World::add_static_sight`).
    #[serde(default)]
    pub sights: Vec<crate::fog::SightArea>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Spawn {
    pub id: EntityId,
    pub owner: PlayerId,
    pub kind: UnitKind,
    pub pos: [f32; 2],
    pub variant: u8,
    pub build_progress: f32,
    pub tile: (i32, i32),
}

/// Ticks between two digests in a recorded replay.
pub const DIGEST_EVERY: u64 = 300;

impl Replay {
    pub fn new(game_id: u64, config: GameConfig) -> Self {
        Replay { game_id, config, ticks: 0, cmds: Vec::new(), digests: Vec::new(), note: String::new(), setup: None, lesson: String::new() }
    }

    /// Records the commands of one `World::step` on `w` (call before the step).
    pub fn record(&mut self, w: &World, cmds: &[(PlayerId, Command)]) {
        self.cmds.extend(cmds.iter().map(|(p, c)| (w.tick, *p, c.clone())));
    }

    /// After a step: the tick count and, every `DIGEST_EVERY` ticks, the state digest.
    pub fn after_step(&mut self, w: &World) {
        self.ticks = w.tick;
        if w.tick % DIGEST_EVERY == 0 {
            self.digests.push((w.tick, w.state_digest()));
        }
    }
}

/// Plays a [`Replay`] on a world built from its config.
pub struct Player<'a> {
    pub rep: &'a Replay,
    next: usize,
}

impl<'a> Player<'a> {
    pub fn new(rep: &'a Replay) -> Self {
        Player { rep, next: 0 }
    }

    /// True once `w` has played every recorded tick.
    pub fn finished(&self, w: &World) -> bool {
        w.tick >= self.rep.ticks
    }

    /// Steps `w` once with the recorded commands of its tick. `Err(tick)` when the state
    /// differs from the recorded digest (the replay diverged).
    pub fn step(&mut self, w: &mut World) -> Result<(), u64> {
        self.rep.step(w, &mut self.next)
    }
}

impl Replay {
    /// Steps `w` once with the commands recorded for its tick; `next` is the index of the
    /// first command not played yet (start at 0). `Err(tick)` when the state differs from
    /// the recorded digest.
    pub fn step(&self, w: &mut World, next: &mut usize) -> Result<(), u64> {
        let mut c = Vec::new();
        while *next < self.cmds.len() && self.cmds[*next].0 <= w.tick {
            let (t, p, cmd) = &self.cmds[*next];
            if *t == w.tick {
                c.push((*p, cmd.clone()));
            }
            *next += 1;
        }
        w.step(&c);
        match self.digests.binary_search_by_key(&w.tick, |d| d.0) {
            Ok(i) if self.digests[i].1 != w.state_digest() => Err(w.tick),
            _ => Ok(()),
        }
    }
}

impl World {
    /// The edits that turn `base` (a world fresh from the same config) into `self`.
    pub fn setup_since(&self, base: &World) -> WorldSetup {
        let ids: std::collections::HashSet<EntityId> = self.entities.iter().map(|e| e.id).collect();
        let old: std::collections::HashSet<EntityId> = base.entities.iter().map(|e| e.id).collect();
        let mut spawned: Vec<Spawn> = self
            .entities
            .iter()
            .filter(|e| !old.contains(&e.id))
            .map(|e| Spawn {
                id: e.id,
                owner: e.owner,
                kind: e.kind,
                pos: [e.pos.x, e.pos.y],
                variant: e.variant,
                build_progress: e.build_progress,
                tile: e.building_tile,
            })
            .collect();
        spawned.sort_by_key(|s| s.id.0);
        let players: Vec<PlayerId> = (1..self.players.len()).map(|i| PlayerId(i as u8)).collect();
        let (mw, mh) = (self.map.width as i32, self.map.height as i32);
        WorldSetup {
            removed: base.entities.iter().map(|e| e.id).filter(|id| !ids.contains(id)).collect(),
            spawned,
            next_entity_id: self.next_entity_id,
            resources: players.iter().map(|&p| (p, self.player(p).resources)).collect(),
            techs: players
                .iter()
                .flat_map(|&p| {
                    (0..self.techs().len())
                        .filter(move |&t| self.tech_state(p, t) == crate::tech::tech_state::DONE && base.tech_state(p, t) != crate::tech::tech_state::DONE)
                        .map(move |t| (p, t))
                })
                .collect(),
            ages: players.iter().map(|&p| (p, self.player(p).age)).collect(),
            explored: players
                .iter()
                .map(|&p| {
                    let tiles = (0..mh)
                        .flat_map(|y| (0..mw).map(move |x| (x, y)))
                        .filter(|&(x, y)| {
                            base.fog.state_at(p, x, y) == crate::FogState::Unexplored && self.fog.state_at(p, x, y) != crate::FogState::Unexplored
                        })
                        .map(|(x, y)| (y * mw + x) as u32)
                        .collect();
                    (p, tiles)
                })
                .collect(),
            sights: self.static_sights.iter().skip(base.static_sights.len()).copied().collect(),
        }
    }

    /// Makes the edits of `s` on a world fresh from its config.
    pub fn apply_setup(&mut self, s: &WorldSetup) {
        let gone: std::collections::HashSet<EntityId> = s.removed.iter().copied().collect();
        self.retain_entities(|e| !gone.contains(&e.id));
        for sp in &s.spawned {
            self.next_entity_id = sp.id.0;
            self.spawn_entity(sp.owner, sp.kind, glam::Vec2::new(sp.pos[0], sp.pos[1]), sp.variant, sp.build_progress, sp.tile);
        }
        self.next_entity_id = s.next_entity_id;
        // Rebuilds the obstruction map with the new entities in it.
        self.retain_entities(|_| true);
        for &(p, t) in &s.techs {
            self.do_tech(p, t);
        }
        for &(p, age) in &s.ages {
            let pl = self.player_mut(p);
            pl.age = pl.age.max(age);
        }
        for &(p, r) in &s.resources {
            self.player_mut(p).resources = r;
        }
        let mw = self.map.width as i32;
        for (p, tiles) in &s.explored {
            for &i in tiles {
                let (x, y) = (i as i32 % mw, i as i32 / mw);
                let area = crate::fog::SightArea::Rect { player: p.0, x1: x, y1: y, x2: x, y2: y };
                self.fog.explore(area);
                self.fog.unexplore(area);
            }
        }
        for &a in &s.sights {
            self.add_static_sight(a);
        }
    }

    /// A hash of the state (entities: id, kind, position, hp, state; players: resources,
    /// population) to tell whether two worlds have diverged.
    pub fn state_digest(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mix = |x: u64| {
            h ^= x;
            h = h.wrapping_mul(0x0100_0000_01b3);
        };
        mix(self.tick);
        for e in &self.entities {
            mix(e.id.0 as u64);
            mix(e.kind as u64);
            mix(e.pos.x.to_bits() as u64);
            mix(e.pos.y.to_bits() as u64);
            mix(e.hp.to_bits() as u64);
            mix(std::mem::discriminant(&e.state).hash_u64());
        }
        for p in &self.players {
            mix(p.resources.food.to_bits() as u64);
            mix(p.resources.wood.to_bits() as u64);
            mix(p.resources.gold.to_bits() as u64);
            mix(p.resources.stone.to_bits() as u64);
            mix(p.pop as u64);
        }
        h
    }
}

trait HashU64 {
    fn hash_u64(&self) -> u64;
}

impl<T: std::hash::Hash> HashU64 for T {
    fn hash_u64(&self) -> u64 {
        use std::hash::Hasher;
        // Fixed-key hasher: `DefaultHasher::new()` is deterministic across processes.
        let mut s = std::collections::hash_map::DefaultHasher::new();
        self.hash(&mut s);
        s.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::ScriptedAi;
    use crate::config::GameConfig;
    use crate::MapSize;

    #[test]
    fn a_recorded_game_replays_to_the_same_digests() {
        let mut cfg = GameConfig::default();
        cfg.map_size = MapSize::Tiny;
        cfg.seed = 5;
        let mut w = World::new(cfg.clone(), None);
        let mut ais = [ScriptedAi::new(PlayerId(1)), ScriptedAi::new(PlayerId(2))];
        let mut rec = Replay::new(1, cfg);
        for _ in 0..1800 {
            let mut c = ais[0].decide(&w);
            c.extend(ais[1].decide(&w));
            rec.record(&w, &c);
            w.step(&c);
            rec.after_step(&w);
        }
        let rec: Replay = serde_json::from_str(&serde_json::to_string(&rec).unwrap()).unwrap();
        let mut v = World::new(rec.config.clone(), None);
        let mut pl = Player::new(&rec);
        while !pl.finished(&v) {
            pl.step(&mut v).expect("replay diverged");
        }
        assert_eq!(rec.digests.len(), 6);
        assert_eq!(v.state_digest(), w.state_digest());
        assert!(!rec.cmds.is_empty());
    }
}
