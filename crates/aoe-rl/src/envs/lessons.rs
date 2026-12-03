//! Lessons for `ĐánhNhau1` (`envs::fight`): short drills on the same map, played by the same
//! network as the full game, so it learns one skill at a time (easy to hard) before it has to
//! put them together. Every lesson is scored by its outcome only (what was gathered in the
//! time given), never by how it was done: a Storage Pit far from the berries brings less food
//! in, and the network has to find that out by itself.
//!
//! The policy sees nothing that tells a lesson from a real game; the critic gets whether this
//! is a lesson and the time left in it (privileged features), never which lesson, so adding
//! one keeps the network's input (and saved models) as they are.

use crate::rng::Rng;
use aoe_core::{PlayerId, UnitKind, World};
use glam::Vec2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lesson {
    /// Nothing on the map but the TC, 5 villagers and a patch of 5 berry bushes 11–14 tiles
    /// from the TC (explored from the start); just the wood for one Granary, no food, no tree
    /// to cut; no building but a Granary, no unit trained: food gathered per minute over 5
    /// minutes.
    Berries,
    /// The berries lesson's start, scored by how well the Granary serves: food gathered per
    /// minute in the 2 minutes after the Granary is finished (0 with no Granary placed within
    /// the first minute). Gives a Granary placement every ~3 minutes, against 5 for `Berries`.
    Granary,
    /// No trees within 12 tiles of the TC: wood gathered in 4 minutes.
    Wood,
    /// The normal start: food + wood + gold + stone gathered in 8 minutes.
    Economy,
    /// The real game (`fight::start`), won by beating the other side.
    Full,
}

pub const LESSONS: [Lesson; 5] = [Lesson::Berries, Lesson::Granary, Lesson::Wood, Lesson::Economy, Lesson::Full];
pub const N_LESSONS: usize = LESSONS.len();

impl Lesson {
    pub fn index(self) -> usize {
        LESSONS.iter().position(|&l| l == self).unwrap()
    }

    pub fn name(self) -> &'static str {
        match self {
            Lesson::Berries => "hái quả",
            Lesson::Granary => "đặt BG",
            Lesson::Wood => "chặt gỗ",
            Lesson::Economy => "kinh tế",
            Lesson::Full => "ván đầy đủ",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "berries" => Some(Lesson::Berries),
            "granary" | "bg" => Some(Lesson::Granary),
            "wood" => Some(Lesson::Wood),
            "eco" | "economy" => Some(Lesson::Economy),
            "full" => Some(Lesson::Full),
            _ => None,
        }
    }

    /// Length in frames; 0 for the full game (it lasts until one side is beaten).
    pub fn ticks(self) -> u64 {
        match self {
            Lesson::Berries => 5 * 60 * 30,
            // A cap: it ends earlier once every side's 2 minutes are measured.
            Lesson::Granary => 4 * 60 * 30,
            Lesson::Wood => 4 * 60 * 30,
            Lesson::Economy => 8 * 60 * 30,
            Lesson::Full => 0,
        }
    }

    /// The outcome so far, about 1 for a good result (`None` for the full game, which is
    /// scored by its winner).
    pub fn score(self, w: &World, p: PlayerId, t: &Track) -> Option<f32> {
        let g = w.player(p).stats.gathered;
        match self {
            // 1 = 75 food a minute over the lesson.
            Lesson::Berries => Some(g.food / (75.0 * 5.0)),
            Lesson::Granary => Some(match (t.start, t.end) {
                (_, Some(f)) => f,
                (Some((_, f0)), None) => g.food - f0,
                _ => 0.0,
            } / (75.0 * GRANARY_WINDOW_MIN)),
            Lesson::Wood => Some(g.wood / 300.0),
            Lesson::Economy => Some((g.food + g.wood + g.gold + g.stone) / 1500.0),
            Lesson::Full => None,
        }
    }

    /// Buildings the lesson lets the policy place.
    pub fn allows_build(self, k: UnitKind) -> bool {
        match self {
            Lesson::Berries | Lesson::Granary => k == UnitKind::Granary,
            _ => true,
        }
    }

    /// Whether the lesson lets buildings train units.
    pub fn allows_train(self) -> bool {
        !matches!(self, Lesson::Berries | Lesson::Granary)
    }

    /// Updates what the lesson keeps track of for `p` (every frame).
    pub fn track(self, w: &World, p: PlayerId, t: &mut Track) {
        if self != Lesson::Granary || t.end.is_some() {
            return;
        }
        let food = w.player(p).stats.gathered.food;
        match t.start {
            None => {
                if own_granary(w, p, true) {
                    t.start = Some((w.tick, food));
                } else if w.tick >= GRANARY_PLACE_BY && !own_granary(w, p, false) {
                    // No Granary placed in time: scored 0.
                    t.end = Some(0.0);
                }
            }
            Some((t0, f0)) => {
                if w.tick >= t0 + (GRANARY_WINDOW_MIN * 60.0 * 30.0) as u64 {
                    t.end = Some(food - f0);
                }
            }
        }
    }

    /// Whether every side's outcome is known before the time cap.
    pub fn finished<'a>(self, _w: &World, mut tracks: impl Iterator<Item = &'a Track>) -> bool {
        self == Lesson::Granary && tracks.all(|t| t.end.is_some())
    }

    /// Turns the full-game start into this lesson's start.
    pub fn setup(self, w: &mut World, rng: &mut Rng) {
        let tcs: Vec<(PlayerId, Vec2)> =
            w.entities.iter().filter(|e| e.kind == UnitKind::TownCenter && !e.owner.is_gaia()).map(|e| (e.owner, e.pos)).collect();
        match self {
            Lesson::Berries | Lesson::Granary => {
                w.retain_entities(|e| !e.owner.is_gaia());
                for (p, tc) in tcs {
                    let vils = w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).count();
                    add_villagers(w, p, tc, BERRY_VILS.saturating_sub(vils));
                    place_berries(w, p, tc, BERRY_VILS, rng);
                    let wood = w.unit_cost(p, UnitKind::Granary).wood;
                    w.player_mut(p).resources = aoe_core::Resources { food: 0.0, wood, gold: 0.0, stone: 0.0 };
                }
                // Rebuilds the obstruction map with the new bushes in it.
                w.retain_entities(|_| true);
            }
            Lesson::Wood => {
                w.retain_entities(|e| !(e.owner.is_gaia() && e.kind == UnitKind::Tree && tcs.iter().any(|t| t.1.distance(e.pos) < 12.0)));
            }
            Lesson::Economy | Lesson::Full => {}
        }
    }
}

/// What a lesson keeps track of for one side.
#[derive(Clone, Copy, Debug, Default)]
pub struct Track {
    /// `Granary`: the frame the Granary was finished and the food gathered by then.
    pub start: Option<(u64, f32)>,
    /// `Granary`: the food gathered in the window after it (0 with no Granary placed in time).
    pub end: Option<f32>,
}

/// `Granary`: minutes measured after the Granary is finished.
pub const GRANARY_WINDOW_MIN: f32 = 2.0;
/// `Granary`: a Granary must be placed (a foundation) by this frame.
pub const GRANARY_PLACE_BY: u64 = 60 * 30;

/// Whether `p` has a Granary (`done`: a finished one; else a foundation is enough).
fn own_granary(w: &World, p: PlayerId, done: bool) -> bool {
    w.entities.iter().any(|e| e.owner == p && e.kind == UnitKind::Granary && !e.is_dying() && (!done || e.is_completed()))
}

/// Villagers, and berry bushes, of each side in the berries lesson.
pub const BERRY_VILS: usize = 5;

/// `n` more villagers of `p` on free tiles next to the TC at `tc`.
fn add_villagers(w: &mut World, p: PlayerId, tc: Vec2, n: usize) {
    let (cx, cy) = (tc.x as i32, tc.y as i32);
    let mut spots: Vec<(i32, i32)> = (-4..=4).flat_map(|dy| (-4..=4).map(move |dx| (cx + dx, cy + dy))).collect();
    spots.sort_by(|a, b| {
        let d = |t: &(i32, i32)| Vec2::new(t.0 as f32 + 0.5, t.1 as f32 + 0.5).distance(tc);
        d(a).total_cmp(&d(b))
    });
    let mut left = n;
    for (x, y) in spots {
        if left == 0 {
            break;
        }
        let pos = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
        if pos.distance(tc) < 2.5 || !w.map.is_walkable(x, y) || w.entities.iter().any(|e| e.pos.distance(pos) < 1.0) {
            continue;
        }
        w.spawn_entity(p, UnitKind::Villager, pos, 0, 1.0, (x, y));
        left -= 1;
    }
}

/// Explored ground (tiles) around the berry patch at the start.
pub const BERRY_SEEN_MARGIN: i32 = 5;

/// Distance (tiles) of the berry patch from the TC centre: past the start's sight (about 9),
/// so a Granary next to it pays; the patch is explored for its side so the villagers know it.
pub const BERRY_DIST: (f32, f32) = (11.0, 14.0);

/// A patch of `n` berry bushes (rows of 3) near `tc` on open ground, explored for `p`.
fn place_berries(w: &mut World, p: PlayerId, tc: Vec2, n: usize, rng: &mut Rng) {
    let (cols, rows) = (n.min(3) as i32, n.div_ceil(3) as i32);
    for _ in 0..500 {
        let a = rng.range(0.0, std::f32::consts::TAU);
        let d = rng.range(BERRY_DIST.0, BERRY_DIST.1);
        let c = tc + Vec2::new(a.cos(), a.sin()) * d;
        let (x0, y0) = (c.x as i32 - cols / 2, c.y as i32 - rows / 2);
        // The patch and a ring of one tile around it must be free.
        let free = (y0 - 1..=y0 + rows).all(|y| (x0 - 1..=x0 + cols).all(|x| w.map.is_walkable(x, y)));
        if !free {
            continue;
        }
        for i in 0..n as i32 {
            let (x, y) = (x0 + i % 3, y0 + i / 3);
            let pos = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            w.spawn_entity(PlayerId::GAIA, UnitKind::BerryBush, pos, 0, 1.0, (x, y));
            w.map.set_blocked(x, y, true);
        }
        // Seen once (explored, not in sight): the tiles stay explored after the viewer leaves.
        // The ground around the patch too, or no building could be placed next to it (a
        // building needs explored tiles).
        let m = BERRY_SEEN_MARGIN;
        let area = aoe_core::fog::SightArea::Rect { player: p.0, x1: x0 - m, y1: y0 - m, x2: x0 + cols - 1 + m, y2: y0 + rows - 1 + m };
        w.fog.explore(area);
        w.fog.unexplore(area);
        return;
    }
}

/// How often each lesson is played: the full game keeps a fixed share, the other lessons
/// split the rest, a lesson played well (recent score near 1) less often.
pub struct Curriculum {
    pub on: [bool; N_LESSONS],
    pub full_share: f32,
    /// Recent score (exponential average) and games played, per lesson.
    pub avg: [f32; N_LESSONS],
    pub games: [u64; N_LESSONS],
}

impl Curriculum {
    pub fn new(on: [bool; N_LESSONS], full_share: f32) -> Self {
        Curriculum { on, full_share, avg: [0.0; N_LESSONS], games: [0; N_LESSONS] }
    }

    pub fn record(&mut self, l: Lesson, score: f32) {
        let i = l.index();
        let k = if self.games[i] < 20 { 1.0 / (self.games[i] + 1) as f32 } else { 0.05 };
        self.avg[i] += k * (score - self.avg[i]);
        self.games[i] += 1;
    }

    /// The chance of each lesson for the next game.
    pub fn probs(&self) -> [f32; N_LESSONS] {
        let full = Lesson::Full.index();
        let mut p = [0.0; N_LESSONS];
        let mut sum = 0.0;
        for (i, &l) in LESSONS.iter().enumerate() {
            if self.on[i] && l != Lesson::Full {
                p[i] = (1.2 - self.avg[i]).clamp(0.2, 1.0);
                sum += p[i];
            }
        }
        let full_share = if !self.on[full] { 0.0 } else if sum == 0.0 { 1.0 } else { self.full_share };
        for x in p.iter_mut() {
            *x *= if sum > 0.0 { (1.0 - full_share) / sum } else { 0.0 };
        }
        p[full] = full_share;
        p
    }

    pub fn pick(&self, rng: &mut Rng) -> Lesson {
        let p = self.probs();
        let mut u = rng.f32() * p.iter().sum::<f32>();
        for (i, &x) in p.iter().enumerate() {
            if u < x {
                return LESSONS[i];
            }
            u -= x;
        }
        *LESSONS.iter().rev().find(|l| self.on[l.index()]).unwrap_or(&Lesson::Full)
    }

    pub fn report(&self) -> String {
        let p = self.probs();
        LESSONS
            .iter()
            .enumerate()
            .filter(|(i, _)| self.on[*i])
            .map(|(i, l)| format!("{} {:.2} ({} ván, {:.0}%)", l.name(), self.avg[i], self.games[i], p[i] * 100.0))
            .collect::<Vec<_>>()
            .join(" | ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn berries_lesson_has_only_berries_and_wood_for_one_granary() {
        // The DAT gives berry bushes their fog flag (shown in explored fog).
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
        let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
        for seed in 1..=8 {
            let mut w = crate::envs::fight::start(seed, dat.as_ref());
            let mut rng = Rng::new(seed);
            Lesson::Berries.setup(&mut w, &mut rng);
            w.step(&[]);
            assert!(w.entities.iter().all(|e| !e.owner.is_gaia() || e.kind == UnitKind::BerryBush), "only berries on the map");
            let bushes: Vec<Vec2> = w.entities.iter().filter(|e| e.kind == UnitKind::BerryBush).map(|e| e.pos).collect();
            let tcs: Vec<(PlayerId, Vec2)> = w.entities.iter().filter(|e| e.kind == UnitKind::TownCenter).map(|e| (e.owner, e.pos)).collect();
            for (p, tc) in tcs {
                let vils = w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).count();
                let near: Vec<&Vec2> = bushes.iter().filter(|b| b.distance(tc) < 20.0).collect();
                assert_eq!(vils, BERRY_VILS, "map {seed}: villagers");
                assert_eq!(near.len(), vils, "map {seed}: one bush per villager");
                let r = w.player(p).resources;
                assert_eq!((r.food, r.wood), (0.0, w.unit_cost(p, UnitKind::Granary).wood));
                assert!(near.iter().all(|b| b.distance(tc) >= 9.0), "map {seed}: patch too close");
                let belief = crate::envs::hunt::as_player(p, || {
                    let mut b = crate::skills::Belief::new(&w, p);
                    b.update(&w);
                    b
                });
                let known = belief.live_resources(UnitKind::BerryBush).filter(|o| o.pos.distance(tc) < 20.0).count();
                if dat.is_some() {
                    assert_eq!(known, vils, "map {seed}: the side knows its bushes");
                }
                // A Granary fits right next to the patch.
                let c = near.iter().fold(Vec2::ZERO, |a, b| a + **b) / near.len() as f32;
                let spot = crate::skills::build::spot_for_building(&w, &belief, UnitKind::Granary, c, 5, c, true);
                let at = spot.map(|t| Vec2::new(t.0 as f32 + 1.5, t.1 as f32 + 1.5)).expect("a Granary spot by the berries");
                assert!(near.iter().any(|b| b.distance(at) < 3.5), "map {seed}: Granary at {at} is not next to the berries");
            }
        }
    }

    /// The Granary lesson measures from the Granary's completion for 2 minutes; a side with
    /// no Granary placed in the first minute scores 0; the lesson ends once both are known.
    #[test]
    fn granary_lesson_measures_two_minutes_after_the_granary() {
        let mut w = crate::envs::fight::start(2, None);
        let mut rng = Rng::new(2);
        Lesson::Granary.setup(&mut w, &mut rng);
        let (p1, p2) = (PlayerId(1), PlayerId(2));
        let tc = w.entities.iter().find(|e| e.owner == p1 && e.kind == UnitKind::TownCenter).unwrap().pos;
        let bush = w.entities.iter().filter(|e| e.kind == UnitKind::BerryBush).min_by(|a, b| a.pos.distance(tc).total_cmp(&b.pos.distance(tc))).unwrap().pos;
        let belief = crate::envs::hunt::as_player(p1, || {
            let mut b = crate::skills::Belief::new(&w, p1);
            b.update(&w);
            b
        });
        let tile = crate::skills::build::spot_for_building(&w, &belief, UnitKind::Granary, bush, 5, bush, true).unwrap();
        w.spawn_entity(p1, UnitKind::Granary, Vec2::new(tile.0 as f32 + 1.5, tile.1 as f32 + 1.5), 0, 1.0, tile);
        let mut tr = [Track::default(); 2];
        let mut ended = None;
        while w.tick < Lesson::Granary.ticks() {
            w.step(&[]);
            for (t, p) in tr.iter_mut().zip([p1, p2]) {
                Lesson::Granary.track(&w, p, t);
            }
            if Lesson::Granary.finished(&w, tr.iter()) {
                ended = Some(w.tick);
                break;
            }
        }
        let (t0, _) = tr[0].start.expect("P1's Granary counted");
        assert_eq!(tr[1].end, Some(0.0), "P2 placed no Granary");
        assert_eq!(ended, Some(t0 + (GRANARY_WINDOW_MIN * 60.0 * 30.0) as u64), "ends when P1's window closes");
        assert_eq!(Lesson::Granary.score(&w, p2, &tr[1]), Some(0.0));
    }

    #[test]
    fn a_lesson_played_well_comes_up_less() {
        let mut c = Curriculum::new([true; N_LESSONS], 0.3);
        for _ in 0..50 {
            c.record(Lesson::Berries, 1.3);
        }
        let p = c.probs();
        assert!((p.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        assert!((p[Lesson::Full.index()] - 0.3).abs() < 1e-5);
        assert!(p[Lesson::Berries.index()] < p[Lesson::Wood.index()]);
    }
}
