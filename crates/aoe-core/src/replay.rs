//! A game as its config and every player's commands per tick: replaying it on the same
//! engine and DAT gives the same game (the simulation is deterministic, `tests/determinism.rs`).
//! `digests` are [`World::state_digest`] samples to check that the replay did not diverge.

use crate::command::Command;
use crate::config::GameConfig;
use crate::types::PlayerId;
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
}

/// Ticks between two digests in a recorded replay.
pub const DIGEST_EVERY: u64 = 300;

impl Replay {
    pub fn new(game_id: u64, config: GameConfig) -> Self {
        Replay { game_id, config, ticks: 0, cmds: Vec::new(), digests: Vec::new(), note: String::new() }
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
