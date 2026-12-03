//! Plays a lesson with a saved model and measures it: where each side put its Granary and
//! the score. The build cell is the most likely one (training samples it), the rest of the
//! actions are sampled as in training (a rare verb such as a build is never the most likely
//! one). Used by `eval_fight --lesson` and, every few minutes, by `train_fight`.

use crate::entity_ppo::EntityPpo;
use crate::envs::fight::{DIMS, Game, MASK, OBS, Opponent, heads, start};
use crate::envs::lessons::Lesson;
use crate::ppo::PpoConfig;
use aoe_core::{PlayerId, UnitKind};
use burn::module::Module;
use burn::tensor::Device;
use glam::Vec2;
use rayon::prelude::*;

/// One side of one game.
pub struct SideEval {
    /// Distance from the first Granary's centre to the nearest own berry bush.
    pub granary: Option<f32>,
    /// Distance from the TC to the nearest own berry bush.
    pub tc: f32,
    pub score: f32,
}

pub struct LessonEval {
    pub games: Vec<[SideEval; 2]>,
}

impl LessonEval {
    fn sides(&self) -> impl Iterator<Item = &SideEval> {
        self.games.iter().flatten()
    }

    pub fn built(&self) -> usize {
        self.sides().filter(|s| s.granary.is_some()).count()
    }

    /// Granaries within 3 tiles of a bush.
    pub fn next_to(&self) -> usize {
        self.sides().filter(|s| s.granary.is_some_and(|d| d <= 3.0)).count()
    }

    pub fn mean_dist(&self) -> f32 {
        let d: Vec<f32> = self.sides().filter_map(|s| s.granary).collect();
        d.iter().sum::<f32>() / d.len().max(1) as f32
    }

    pub fn mean_score(&self) -> f32 {
        self.sides().map(|s| s.score).sum::<f32>() / (self.games.len() * 2).max(1) as f32
    }

    pub fn rows_text(&self) -> String {
        let mut out = String::new();
        for (i, g) in self.games.iter().enumerate() {
            for (s, e) in g.iter().enumerate() {
                let bg = e.granary.map_or("không xây BG".to_string(), |d| format!("BG cách bụi gần nhất {d:4.1} ô"));
                out += &format!("  ván {:2} P{}: {bg} (TC cách {:4.1}) | điểm {:.2} = {:.0} thịt/phút\n", i + 1, s + 1, e.tc, e.score, e.score * 75.0);
            }
        }
        out
    }

    pub fn summary(&self) -> String {
        let n = self.games.len() * 2;
        format!(
            "xây BG {}/{n} | BG sát bụi (≤ 3 ô) {}/{n} | khoảng cách TB {:.1} ô | điểm TB {:.2} ({:.0} thịt/phút)",
            self.built(),
            self.next_to(),
            self.mean_dist(),
            self.mean_score(),
            self.mean_score() * 75.0
        )
    }
}

/// Plays `n` games of `lesson` with the model at `model` (`.bpk`).
pub fn eval_lesson(lesson: Lesson, n: usize, maps: u64, model: &str, dat: Option<&aoe_assets::DatFile>, greedy_cells: bool) -> LessonEval {
    let games = (0..n)
        .into_par_iter()
        .map(|i| {
            let seed = 1 + (i as u64 * 37) % maps;
            let cfg = PpoConfig { hidden: 128, ..Default::default() };
            let mut ppo = EntityPpo::new(cfg, DIMS, heads(), Device::flex());
            ppo.eps = 0.0;
            ppo.greedy_cells = greedy_cells;
            let m = ppo.model().clone().load_file(model.trim_end_matches(".bpk"));
            ppo.set_model(m);
            let mut w = start(seed, dat);
            lesson.setup(&mut w, &mut crate::rng::Rng::new(seed ^ 0x5eed));
            let bushes: Vec<Vec2> = w.entities.iter().filter(|e| e.kind == UnitKind::BerryBush).map(|e| e.pos).collect();
            let mut g = Game::with_lesson(w, seed, Opponent::Policy, lesson);
            let (mut o, mut mk) = (vec![0.0; OBS], vec![false; MASK]);
            let mut first_bg: [Option<Vec2>; 2] = [None; 2];
            while !g.done {
                g.ask_reward();
                g.obs(&mut o, &mut mk);
                let a = ppo.act_probs(&o, &mk, false).0[0];
                g.act(a);
                for (s, bg) in first_bg.iter_mut().enumerate() {
                    if bg.is_none() {
                        *bg = g.w.entities.iter().find(|e| e.owner == PlayerId(s as u8 + 1) && e.kind == UnitKind::Granary).map(|e| e.pos);
                    }
                }
            }
            std::array::from_fn(|s| {
                let p = PlayerId(s as u8 + 1);
                let tc = g.w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).map_or(Vec2::ZERO, |e| e.pos);
                let mine: Vec<Vec2> = bushes.iter().copied().filter(|b| b.distance(tc) < 20.0).collect();
                let near = |x: Vec2| mine.iter().map(|b| b.distance(x)).fold(f32::MAX, f32::min);
                SideEval { granary: first_bg[s].map(near), tc: near(tc), score: g.sides[s].result.unwrap_or(0.0) }
            })
        })
        .collect();
    LessonEval { games }
}
