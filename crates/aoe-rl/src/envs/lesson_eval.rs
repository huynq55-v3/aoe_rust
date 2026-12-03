//! Plays a lesson with a saved model and measures it, each lesson by what it is about: where
//! the drop site went (berries, Granary, wood, Storage Pit), the tiles found (scouting), the
//! hunt (gazelles), the Tool Age (age lessons), the farms (farming lessons), what the economy holds (economy), plus the
//! verbs each side used most. The build cell is the most likely one (training samples it),
//! the rest of the actions, walks included, are sampled as in training (a rare verb such as a
//! build is never the most likely one; a walk always to its most likely cell goes nowhere). Used by `eval_fight --lesson` and, every few minutes, by
//! `train_fight`.

use crate::entity_ppo::EntityPpo;
use crate::envs::fight::{DIMS, Game, MASK, N_SPATIAL, N_VERBS, OBS, Opponent, heads, start, verb_name};
use crate::envs::lessons::{Lesson, SCOUT_TILES};
use crate::ppo::PpoConfig;
use aoe_core::{PlayerId, UnitKind, World};
use burn::tensor::Device;
use glam::Vec2;
use rayon::prelude::*;

/// One side of one game: the score and the lesson's own measures `(name, value)`.
pub struct SideEval {
    pub score: f32,
    pub metrics: Vec<(&'static str, f32)>,
    /// The verbs used most, with their share.
    pub verbs: String,
}

impl SideEval {
    pub fn metric(&self, name: &str) -> Option<f32> {
        self.metrics.iter().find(|m| m.0 == name).map(|m| m.1)
    }
}

pub struct LessonEval {
    pub lesson: Lesson,
    pub games: Vec<[SideEval; 2]>,
    /// Each game's replay (with the lesson's setup), for `aoe-client --replay`.
    pub replays: Vec<aoe_core::Replay>,
}

/// Measures named `"... (0/1)"` are counted (how many sides), the others averaged.
fn is_count(name: &str) -> bool {
    name.ends_with("(0/1)")
}

impl LessonEval {
    fn sides(&self) -> impl Iterator<Item = &SideEval> {
        self.games.iter().flatten()
    }

    pub fn mean_score(&self) -> f32 {
        self.sides().map(|s| s.score).sum::<f32>() / (self.games.len() * 2).max(1) as f32
    }

    /// The mean of measure `name` over the sides that have it, and how many have it.
    pub fn mean(&self, name: &str) -> (f32, usize) {
        let v: Vec<f32> = self.sides().filter_map(|s| s.metric(name)).collect();
        (v.iter().sum::<f32>() / v.len().max(1) as f32, v.len())
    }

    /// The measures' names, in order.
    fn names(&self) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = Vec::new();
        for s in self.sides() {
            for m in &s.metrics {
                if !out.contains(&m.0) {
                    out.push(m.0);
                }
            }
        }
        out
    }

    pub fn rows_text(&self) -> String {
        let mut out = String::new();
        for (i, g) in self.games.iter().enumerate() {
            for (s, e) in g.iter().enumerate() {
                let m: Vec<String> = e.metrics.iter().map(|(n, v)| format!("{n} {v:.1}")).collect();
                out += &format!("  ván {:2} P{}: điểm {:.2} | {} | lệnh: {}\n", i + 1, s + 1, e.score, m.join(", "), e.verbs);
            }
        }
        out
    }

    pub fn summary(&self) -> String {
        let n = self.games.len() * 2;
        let mut parts = vec![format!("điểm TB {:.2}", self.mean_score())];
        for name in self.names() {
            let (mean, k) = self.mean(name);
            if is_count(name) {
                parts.push(format!("{} {}/{n}", name.trim_end_matches(" (0/1)"), (mean * k as f32).round()));
            } else if k == n {
                parts.push(format!("{name} TB {mean:.1}"));
            } else {
                parts.push(format!("{name} TB {mean:.1} ({k}/{n})"));
            }
        }
        parts.join(" | ")
    }
}

/// What a side watched during the game.
#[derive(Default, Clone, Copy)]
struct Watch {
    drop: Option<Vec2>,
    /// Farthest a villager got from the TC.
    far: f32,
    /// Frame and villagers when the Tool Age was reached.
    tool: Option<(u64, usize)>,
    /// Frames when the Market, then the first farm, were finished.
    market: Option<u64>,
    farm: Option<u64>,
}

/// The TC, or what stands instead of it (the hunting lessons' Storage Pit).
fn own_tc(w: &World, p: PlayerId) -> Vec2 {
    crate::envs::lessons::home(w, p).unwrap_or(Vec2::ZERO)
}

fn villagers(w: &World, p: PlayerId) -> usize {
    w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager && !e.is_dying()).count()
}

/// The drop site a placement lesson measures, and its resource.
fn drop_kinds(l: Lesson) -> Option<(UnitKind, UnitKind, &'static str)> {
    match l {
        Lesson::Berries | Lesson::Granary => Some((UnitKind::Granary, UnitKind::BerryBush, "BG cách bụi")),
        Lesson::Wood | Lesson::StoragePit => Some((UnitKind::StoragePit, UnitKind::Tree, "BS cách cây")),
        _ => None,
    }
}

fn verb_mix(h: &[u32; N_VERBS]) -> String {
    let tot = h.iter().sum::<u32>().max(1) as f32;
    let mut v: Vec<(usize, u32)> = h.iter().copied().enumerate().filter(|x| x.1 > 0).collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    v.iter().take(4).map(|&(i, c)| format!("{} {:.0}%", verb_name(i), c as f32 / tot * 100.0)).collect::<Vec<_>>().join(", ")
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
            // Build cells only: the Move head (spatial 0) keeps sampling.
            ppo.greedy_cells = (0..N_SPATIAL).map(|s| greedy_cells && s > 0).collect();
            crate::envs::fight::load_model(&mut ppo, model);
            let mut w = start(seed, dat);
            let base = w.clone();
            lesson.setup(&mut w, &mut crate::rng::Rng::new(seed ^ 0x5eed));
            let setup = w.setup_since(&base);
            // Hunting lessons: each side's herd at the start.
            let herd0: [usize; 2] = std::array::from_fn(|s| {
                let p = PlayerId(s as u8 + 1);
                let home = own_tc(&w, p);
                lesson.prey().map_or(0, |(k, _)| w.entities.iter().filter(|e| e.kind == k && e.pos.distance(home) < 40.0).count())
            });
            let res_pos: Vec<Vec2> = drop_kinds(lesson).map_or(Vec::new(), |(_, r, _)| w.entities.iter().filter(|e| e.kind == r).map(|e| e.pos).collect());
            let start_value: [f32; 2] = std::array::from_fn(|s| economy_value(&w, PlayerId(s as u8 + 1)));
            let mut g = Game::with_lesson(w, seed, Opponent::Policy, lesson);
            g.set_setup(setup);
            let (mut o, mut mk) = (vec![0.0; OBS], vec![false; MASK]);
            let mut watch = [Watch::default(); 2];
            while !g.done {
                g.ask_reward();
                g.obs(&mut o, &mut mk);
                let a = ppo.act_probs(&o, &mk, false).0[0];
                g.act(a);
                for (s, wa) in watch.iter_mut().enumerate() {
                    let p = PlayerId(s as u8 + 1);
                    if let Some((site, _, _)) = drop_kinds(lesson)
                        && wa.drop.is_none()
                    {
                        wa.drop = g.w.entities.iter().find(|e| e.owner == p && e.kind == site).map(|e| e.pos);
                    }
                    if lesson == Lesson::Scout {
                        let tc = own_tc(&g.w, p);
                        let far = g.w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).map(|e| e.pos.distance(tc)).fold(0.0, f32::max);
                        wa.far = wa.far.max(far);
                    }
                    let done = |k: UnitKind| g.w.entities.iter().any(|e| e.owner == p && e.kind == k && e.is_completed() && !e.is_dying());
                    if lesson.allows_build(UnitKind::Farm) && lesson != Lesson::Full && lesson != Lesson::Economy {
                        if wa.market.is_none() && done(UnitKind::Market) {
                            wa.market = Some(g.w.tick);
                        }
                        if wa.farm.is_none() && done(UnitKind::Farm) {
                            wa.farm = Some(g.w.tick);
                        }
                    }
                    if wa.tool.is_none() && g.w.player(p).age >= aoe_core::Age::Tool {
                        wa.tool = Some((g.w.tick, villagers(&g.w, p)));
                    }
                }
            }
            let sides: [SideEval; 2] = std::array::from_fn(|s| {
                let p = PlayerId(s as u8 + 1);
                let w = &g.w;
                let score = g.sides[s].result.unwrap_or(0.0);
                let tc = own_tc(w, p);
                let mut metrics: Vec<(&'static str, f32)> = Vec::new();
                match lesson {
                    Lesson::Berries | Lesson::Granary | Lesson::Wood | Lesson::StoragePit => {
                        let (_, _, name) = drop_kinds(lesson).unwrap();
                        let mine: Vec<Vec2> = res_pos.iter().copied().filter(|b| b.distance(tc) < 40.0).collect();
                        let near = |x: Vec2| mine.iter().map(|b| b.distance(x)).fold(f32::MAX, f32::min);
                        if let Some(d) = watch[s].drop.map(near) {
                            metrics.push((name, d));
                            metrics.push(("sát, ≤ 3 ô (0/1)", (d <= 3.0) as u8 as f32));
                        }
                        metrics.push(("TC cách", near(tc)));
                        metrics.push(("tài nguyên/phút", score * 75.0));
                    }
                    Lesson::Scout => {
                        metrics.push(("ô mới", score * SCOUT_TILES));
                        metrics.push(("dân đi xa nhất", watch[s].far));
                    }
                    Lesson::Herd => {
                        let home_now = |t: &crate::envs::lessons::Track| t.herd_d.iter().filter(|s| s.0 != 0 && s.2 <= crate::envs::lessons::HERD_HOME).count();
                        let start_d = |t: &crate::envs::lessons::Track| {
                            let v: Vec<f32> = t.herd_d.iter().filter(|s| s.0 != 0).map(|s| s.1).collect();
                            v.iter().sum::<f32>() / v.len().max(1) as f32
                        };
                        let end_d = |t: &crate::envs::lessons::Track| {
                            let v: Vec<f32> = t.herd_d.iter().filter(|s| s.0 != 0).map(|s| s.2).collect();
                            v.iter().sum::<f32>() / v.len().max(1) as f32
                        };
                        let t = &g.sides[s].track;
                        metrics.push(("con về nhà", home_now(t) as f32));
                        metrics.push(("cách nhà lúc đầu", start_d(t)));
                        metrics.push(("cách nhà lúc cuối", end_d(t)));
                    }
                    Lesson::Hunt | Lesson::HuntEasy | Lesson::Elephant => {
                        let (kind, vils0) = lesson.prey().unwrap();
                        let n = herd0[s];
                        let left = w.entities.iter().filter(|e| e.kind == kind && !e.is_carcass && !e.is_dying() && e.pos.distance(tc) < 40.0).count();
                        metrics.push(("thịt/phút", score * 75.0));
                        metrics.push(("con giết", (n - left.min(n)) as f32));
                        metrics.push(("con trong bầy", n as f32));
                        metrics.push(("dân chết", vils0.saturating_sub(villagers(w, p)) as f32));
                        metrics.push(("thịt mang về", w.player(p).stats.gathered.food));
                    }
                    Lesson::Age | Lesson::AgeMid | Lesson::AgeEasy => {
                        metrics.push(("lên đời (0/1)", watch[s].tool.is_some() as u8 as f32));
                        if let Some((t, v)) = watch[s].tool {
                            metrics.push(("phút lên đời", t as f32 / 1800.0));
                            metrics.push(("dân lúc lên", v as f32));
                        }
                        metrics.push(("dân cuối", villagers(w, p) as f32));
                        metrics.push(("nhà dân", w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::House).count() as f32));
                    }
                    Lesson::Farm | Lesson::FarmAge | Lesson::FarmFull => {
                        if lesson != Lesson::Farm {
                            metrics.push(("lên đời (0/1)", watch[s].tool.is_some() as u8 as f32));
                            if let Some((t, _)) = watch[s].tool {
                                metrics.push(("phút lên đời", t as f32 / 1800.0));
                            }
                            metrics.push(("Chợ (0/1)", w.entities.iter().any(|e| e.owner == p && e.kind == UnitKind::Market && e.is_completed()) as u8 as f32));
                            if let Some(t) = watch[s].market {
                                metrics.push(("phút Chợ xong", t as f32 / 1800.0));
                            }
                        }
                        if let Some(t) = watch[s].farm {
                            metrics.push(("phút ruộng đầu xong", t as f32 / 1800.0));
                        }
                        let farms = |done: bool| w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Farm && !e.is_dying() && e.is_completed() == done).count() as f32;
                        metrics.push(("ruộng xong", farms(true)));
                        metrics.push(("ruộng dở", farms(false)));
                        metrics.push(("thịt/phút", score * 75.0));
                    }
                    Lesson::Economy | Lesson::Full => {
                        let houses = w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::House && !e.is_dying()).count();
                        metrics.push(("dân", villagers(w, p) as f32));
                        metrics.push(("nhà dân", houses as f32));
                        metrics.push(("kho", { let r = w.player(p).resources; r.food + r.wood + r.gold + r.stone }));
                        metrics.push(("tăng giá trị", economy_value(w, p) - start_value[s]));
                    }
                }
                SideEval { score, metrics, verbs: verb_mix(&g.sides[s].verb_hist) }
            });
            let mut rep = g.replay().cloned().expect("the game is recorded");
            rep.game_id = i as u64 + 1;
            rep.note = format!("bài {} · ván {} (bản đồ {seed}) · điểm P1 {:.2} / P2 {:.2}", lesson.name(), i + 1, sides[0].score, sides[1].score);
            (sides, rep)
        })
        .collect::<Vec<_>>();
    let (games, replays) = games.into_iter().unzip();
    LessonEval { lesson, games, replays }
}

/// Stock plus 50 a villager (the economy lesson's measure).
pub fn economy_value(w: &World, p: PlayerId) -> f32 {
    crate::envs::lessons::economy_value(w, p)
}
