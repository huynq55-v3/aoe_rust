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
    /// The normal map with a TC and a single villager per side, nothing to build, train or
    /// gather: new tiles explored in 3 minutes.
    Scout,
    /// 5 villagers, no tree within 12 tiles of the TC, nothing else of Gaia's on the map; the
    /// ground within 24 tiles explored; just the wood for one Storage Pit, no food; no building
    /// but a Storage Pit, no unit trained: wood gathered per minute over 5 minutes.
    Wood,
    /// The wood lesson's start, scored by how well the Storage Pit serves: wood gathered per
    /// minute in the 2 minutes after the Storage Pit is finished (0 with none placed within
    /// the first minute), as `Granary` for the Granary.
    StoragePit,
    /// 5 villagers and a herd of 5 gazelles near the TC (in sight); nothing else of Gaia's on
    /// the map, no stock, no building, no unit trained; half the games have a finished Storage
    /// Pit besides the TC (it takes meat too). Food gathered per minute from the first
    /// gazelle's death until the herd's meat is all delivered, or until the 5 minutes are up
    /// (then the food delivered so far).
    Hunt,
    /// As `Hunt` with 6 villagers and 2 elephants.
    Elephant,
    /// The normal start, no soldier trained: reach the Tool Age (research done) fast and with
    /// many villagers: `0.25 + 0.75·(1 − minutes / 15) + 0.03·villagers` then; short of it after
    /// 15 minutes, up to 0.2 for the way there (food toward the 500, the two buildings).
    Age,
    /// The normal start with 500 food (the age's cost) and 250 wood, no unit trained (the food stays for the
    /// age), no building but one each of the Granary, Storage Pit and Barracks (the wood
    /// stays for the two the age needs): reach the Tool Age in 4 minutes, `0.25 + 0.75·(1 − minutes / 4)`, else up to 0.2 for the way there.
    AgeEasy,
    /// Between the two: the normal start, villagers trained, at most one each of the Granary,
    /// Storage Pit and Barracks and `AGE_MID_HOUSES` houses (no other building), so the wood
    /// cannot all go to houses; scored as `Age`.
    AgeMid,
    /// The normal start: what the economy holds after 8 minutes, stock plus 50 a villager,
    /// against the start (spending on what brings nothing back, such as houses nobody needs,
    /// is a loss; a house that lets a villager come pays).
    Economy,
    /// The real game (`fight::start`), won by beating the other side.
    Full,
}

pub const LESSONS: [Lesson; 12] = [
    Lesson::Berries,
    Lesson::Granary,
    Lesson::Scout,
    Lesson::Wood,
    Lesson::StoragePit,
    Lesson::Hunt,
    Lesson::Elephant,
    Lesson::AgeEasy,
    Lesson::AgeMid,
    Lesson::Age,
    Lesson::Economy,
    Lesson::Full,
];
pub const N_LESSONS: usize = LESSONS.len();

impl Lesson {
    pub fn index(self) -> usize {
        LESSONS.iter().position(|&l| l == self).unwrap()
    }

    pub fn name(self) -> &'static str {
        match self {
            Lesson::Berries => "hái quả",
            Lesson::Granary => "đặt BG",
            Lesson::Scout => "trinh sát",
            Lesson::Wood => "chặt gỗ",
            Lesson::StoragePit => "đặt BS",
            Lesson::Hunt => "lùa hươu",
            Lesson::Elephant => "câu voi",
            Lesson::Age => "lên đời",
            Lesson::AgeEasy => "lên đời dễ",
            Lesson::AgeMid => "lên đời vừa",
            Lesson::Economy => "kinh tế",
            Lesson::Full => "ván đầy đủ",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "berries" => Some(Lesson::Berries),
            "granary" | "bg" => Some(Lesson::Granary),
            "scout" => Some(Lesson::Scout),
            "wood" => Some(Lesson::Wood),
            "bs" | "pit" | "storagepit" => Some(Lesson::StoragePit),
            "hunt" | "gazelle" => Some(Lesson::Hunt),
            "elephant" => Some(Lesson::Elephant),
            "age" => Some(Lesson::Age),
            "age_easy" | "ageeasy" => Some(Lesson::AgeEasy),
            "age_mid" | "agemid" => Some(Lesson::AgeMid),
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
            Lesson::Granary | Lesson::StoragePit => 4 * 60 * 30,
            Lesson::Scout => 3 * 60 * 30,
            Lesson::Hunt | Lesson::Elephant => 5 * 60 * 30,
            Lesson::Age | Lesson::AgeMid => 15 * 60 * 30,
            Lesson::AgeEasy => 4 * 60 * 30,
            Lesson::Wood => 5 * 60 * 30,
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
            Lesson::Granary | Lesson::StoragePit => {
                let (_, res) = self.drop_site().unwrap();
                Some(match (t.start, t.end) {
                    (_, Some(f)) => f,
                    (Some((_, f0)), None) => res(g) - f0,
                    _ => 0.0,
                } / (75.0 * GRANARY_WINDOW_MIN))
            }
            // 1 = 1500 new tiles (about 7% of a Large map).
            Lesson::Scout => Some(t.start.map_or(0.0, |(_, e0)| (explored(w, p) - e0) / SCOUT_TILES)),
            // 1 = 75 food a minute over the hunt.
            Lesson::Hunt | Lesson::Elephant => Some(match (t.start, t.end) {
                (_, Some(rate)) => rate,
                (Some(s0), None) => hunt_rate(w, p, s0),
                _ => 0.0,
            } / 75.0),
            Lesson::Age | Lesson::AgeMid | Lesson::AgeEasy => Some(t.end.unwrap_or_else(|| age_progress(w, p))),
            // 1 = 75 wood a minute over the lesson.
            Lesson::Wood => Some(g.wood / (75.0 * 5.0)),
            // 1 = 1000 more than at the start.
            Lesson::Economy => Some(t.start.map_or(0.0, |(_, v0)| (economy_value(w, p) - v0) / 1000.0)),
            Lesson::Full => None,
        }
    }

    /// Buildings the lesson lets the policy place.
    pub fn allows_build(self, k: UnitKind) -> bool {
        match self {
            Lesson::Berries | Lesson::Granary => k == UnitKind::Granary,
            Lesson::Wood | Lesson::StoragePit => k == UnitKind::StoragePit,
            Lesson::Scout | Lesson::Hunt | Lesson::Elephant => false,
            // The wood is just enough for the two buildings that open the age.
            Lesson::AgeEasy => matches!(k, UnitKind::Granary | UnitKind::StoragePit | UnitKind::Barracks),
            Lesson::AgeMid => matches!(k, UnitKind::Granary | UnitKind::StoragePit | UnitKind::Barracks | UnitKind::House),
            _ => true,
        }
    }

    /// At most this many buildings of kind `k` (foundations count): one of each in the easy
    /// and middle age lessons, so a second Granary cannot eat the wood the second building
    /// needs; `AGE_MID_HOUSES` houses in the middle one.
    pub fn build_cap(self, k: UnitKind) -> usize {
        match self {
            Lesson::AgeEasy => 1,
            Lesson::AgeMid if k == UnitKind::House => AGE_MID_HOUSES,
            Lesson::AgeMid => 1,
            _ => usize::MAX,
        }
    }

    /// The hunting lessons: the prey, how many, and the villagers.
    pub fn prey(self) -> Option<(UnitKind, usize, usize)> {
        match self {
            Lesson::Hunt => Some((UnitKind::Gazelle, 5, 5)),
            Lesson::Elephant => Some((UnitKind::Elephant, 2, 6)),
            _ => None,
        }
    }

    /// Whether units may right-click Gaia's objects (gather, hunt): not while scouting, so
    /// the villager walks instead of cutting the nearest tree.
    pub fn allows_gather(self) -> bool {
        self != Lesson::Scout
    }

    /// Whether the lesson lets buildings train unit `u`.
    pub fn allows_train(self, u: UnitKind) -> bool {
        match self {
            Lesson::Berries
            | Lesson::Granary
            | Lesson::Scout
            | Lesson::Wood
            | Lesson::StoragePit
            | Lesson::Hunt
            | Lesson::Elephant
            | Lesson::AgeEasy => false,
            Lesson::Age | Lesson::AgeMid => u == UnitKind::Villager,
            _ => true,
        }
    }

    /// The placement lessons: the drop site measured and the resource it takes.
    pub fn drop_site(self) -> Option<(UnitKind, fn(aoe_core::Resources) -> f32)> {
        match self {
            Lesson::Granary => Some((UnitKind::Granary, |r| r.food)),
            Lesson::StoragePit => Some((UnitKind::StoragePit, |r| r.wood)),
            _ => None,
        }
    }

    /// Updates what the lesson keeps track of for `p` (every frame).
    pub fn track(self, w: &World, p: PlayerId, t: &mut Track) {
        if self == Lesson::Scout && t.start.is_none() {
            t.start = Some((w.tick, explored(w, p)));
        }
        if self == Lesson::Economy && t.start.is_none() {
            t.start = Some((w.tick, economy_value(w, p)));
        }
        if let Some((kind, _, _)) = self.prey() {
            track_hunt(w, p, kind, t);
            return;
        }
        if matches!(self, Lesson::Age | Lesson::AgeMid | Lesson::AgeEasy) {
            if t.end.is_none() && w.player(p).age >= aoe_core::Age::Tool {
                let min = w.tick as f32 / (60.0 * 30.0);
                let cap = self.ticks() as f32 / (60.0 * 30.0);
                let vils = w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager && !e.is_dying()).count() as f32;
                let per_vil = if self == Lesson::AgeEasy { 0.0 } else { AGE_PER_VILLAGER };
                t.end = Some(0.25 + 0.75 * (1.0 - min / cap).max(0.0) + per_vil * vils);
            }
            return;
        }
        let Some((site, res)) = self.drop_site() else { return };
        if t.end.is_some() {
            return;
        }
        let food = res(w.player(p).stats.gathered);
        match t.start {
            None => {
                if own_building(w, p, site, true) {
                    t.start = Some((w.tick, food));
                } else if w.tick >= GRANARY_PLACE_BY && !own_building(w, p, site, false) {
                    // No drop site placed in time: scored 0.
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
        (self.drop_site().is_some() || self.prey().is_some() || matches!(self, Lesson::Age | Lesson::AgeMid | Lesson::AgeEasy)) && tracks.all(|t| t.end.is_some())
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
            Lesson::Scout => {
                // One villager per side: the one nearest the TC stays.
                let keep: Vec<aoe_core::EntityId> = tcs
                    .iter()
                    .filter_map(|&(p, tc)| {
                        w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).min_by(|a, b| a.pos.distance(tc).total_cmp(&b.pos.distance(tc))).map(|e| e.id)
                    })
                    .collect();
                w.retain_entities(|e| e.kind != UnitKind::Villager || keep.contains(&e.id));
                for &(p, _) in &tcs {
                    w.player_mut(p).resources = aoe_core::Resources::default();
                }
            }
            Lesson::Wood | Lesson::StoragePit => {
                w.retain_entities(|e| !e.owner.is_gaia() || (e.kind == UnitKind::Tree && tcs.iter().all(|t| t.1.distance(e.pos) >= WOOD_CLEAR)));
                for &(p, tc) in &tcs {
                    let vils = w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).count();
                    add_villagers(w, p, tc, BERRY_VILS.saturating_sub(vils));
                    let wood = w.unit_cost(p, UnitKind::StoragePit).wood;
                    w.player_mut(p).resources = aoe_core::Resources { food: 0.0, wood, gold: 0.0, stone: 0.0 };
                    let (x, y, r) = (tc.x as i32, tc.y as i32, WOOD_SEEN);
                    let area = aoe_core::fog::SightArea::Rect { player: p.0, x1: x - r, y1: y - r, x2: x + r, y2: y + r };
                    w.fog.explore(area);
                    w.fog.unexplore(area);
                }
            }
            Lesson::Hunt | Lesson::Elephant => {
                let (kind, n, want) = self.prey().unwrap();
                w.retain_entities(|e| !e.owner.is_gaia());
                let pit = rng.f32() < 0.5;
                for &(p, tc) in &tcs {
                    let vils = w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).count();
                    add_villagers(w, p, tc, want.saturating_sub(vils));
                    w.player_mut(p).resources = aoe_core::Resources::default();
                    place_herd(w, p, tc, kind, n, rng);
                    if pit {
                        place_pit(w, p, tc, rng);
                    }
                }
            }
            Lesson::AgeEasy => {
                for &(p, _) in &tcs {
                    w.player_mut(p).resources = aoe_core::Resources { food: 500.0, wood: 250.0, gold: 0.0, stone: 0.0 };
                }
            }
            Lesson::Age | Lesson::AgeMid | Lesson::Economy | Lesson::Full => {}
        }
    }
}

/// `Scout`: new tiles for a score of 1.
pub const SCOUT_TILES: f32 = 1500.0;
/// `Wood`: no tree this close (tiles) to a TC.
pub const WOOD_CLEAR: f32 = 12.0;
/// `Wood`: ground explored at the start within this many tiles of the TC.
pub const WOOD_SEEN: i32 = 24;

/// Tiles `p` has explored.
fn explored(w: &World, p: PlayerId) -> f32 {
    w.fog.grid(p).iter().filter(|&&f| f != aoe_core::FogState::Unexplored).count() as f32
}

/// What a lesson keeps track of for one side.
#[derive(Clone, Copy, Debug, Default)]
pub struct Track {
    /// `Granary`: the frame the Granary was finished and the food gathered by then.
    /// `Scout`: the first frame and the tiles explored then.
    /// `Hunt`: the frame the first gazelle died and the food gathered by then.
    /// `Economy`: the first frame and [`economy_value`] then.
    pub start: Option<(u64, f32)>,
    /// `Granary`: the food gathered in the window after it (0 with no Granary placed in time).
    pub end: Option<f32>,
    /// `Hunt`: gazelles of the side's herd at the start.
    pub herd: usize,
}

/// `Economy`: stock plus 50 a villager.
pub fn economy_value(w: &World, p: PlayerId) -> f32 {
    let r = w.player(p).resources;
    let vils = w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager && !e.is_dying()).count();
    r.food + r.wood + r.gold + r.stone + 50.0 * vils as f32
}

/// `AgeMid`: at most this many houses (with the TC, room for 20 villagers).
pub const AGE_MID_HOUSES: usize = 4;

/// `Age`: score per villager alive when the Tool Age is reached.
pub const AGE_PER_VILLAGER: f32 = 0.03;

/// `Age`, `AgeEasy` short of the Tool Age: up to 0.1 for food toward the 500 (all of it while
/// the age is being researched) and 0.05 for each of two buildings that open it.
fn age_progress(w: &World, p: PlayerId) -> f32 {
    let pl = w.player(p);
    let food = if pl.researching_age.is_some() { 1.0 } else { (pl.resources.food / 500.0).min(1.0) };
    // The engine has no Dock: Granary, Storage Pit, Barracks.
    let opens = [UnitKind::Granary, UnitKind::StoragePit, UnitKind::Barracks]
        .iter()
        .filter(|&&k| w.entities.iter().any(|e| e.owner == p && e.kind == k && e.is_completed() && !e.is_dying()))
        .count()
        .min(2);
    0.1 * food + 0.05 * opens as f32
}

/// Hunting lessons: the herd's animals are the ones within this many tiles of the side's TC.
pub const HERD_NEAR: f32 = 40.0;

fn own_tc(w: &World, p: PlayerId) -> Option<Vec2> {
    w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).map(|e| e.pos)
}

/// `Hunt`: food a minute since the first death `(frame, food then)`; at least a minute counted.
fn hunt_rate(w: &World, p: PlayerId, (t0, f0): (u64, f32)) -> f32 {
    let min = ((w.tick - t0) as f32 / (60.0 * 30.0)).max(1.0);
    (w.player(p).stats.gathered.food - f0) / min
}

fn track_hunt(w: &World, p: PlayerId, kind: UnitKind, t: &mut Track) {
    if t.end.is_some() {
        return;
    }
    let Some(tc) = own_tc(w, p) else { return };
    let herd = || w.entities.iter().filter(|e| e.kind == kind && e.pos.distance(tc) < HERD_NEAR);
    let alive = herd().filter(|e| !e.is_dying() && !e.is_carcass).count();
    if w.tick == 0 || t.herd == 0 {
        t.herd = t.herd.max(alive);
    }
    match t.start {
        None => {
            if alive < t.herd {
                t.start = Some((w.tick, w.player(p).stats.gathered.food));
            }
        }
        Some(s0) => {
            let meat: f32 = herd().map(|e| e.resource_left.max(0.0)).sum();
            let carrying = w.entities.iter().any(|e| e.owner == p && e.kind == UnitKind::Villager && e.carry_amount > 0.0 && e.carry_type == Some(aoe_core::ResourceType::Food));
            if meat <= 0.0 && !carrying {
                t.end = Some(hunt_rate(w, p, s0));
            }
        }
    }
}

/// Hunting lessons: `n` animals of `kind` 6–9 tiles from `tc`, on tiles `p` sees.
fn place_herd(w: &mut World, p: PlayerId, tc: Vec2, kind: UnitKind, n: usize, rng: &mut Rng) {
    let gap = if kind == UnitKind::Elephant { 3.0 } else { 1.5 };
    for _ in 0..500 {
        let a = rng.range(0.0, std::f32::consts::TAU);
        let c = tc + Vec2::new(a.cos(), a.sin()) * rng.range(6.0, 9.0);
        let spots: Vec<Vec2> = (0..n).map(|i| c + Vec2::new((i % 2) as f32 * gap, (i / 2) as f32 * gap)).collect();
        let ok = spots.iter().all(|s| w.map.is_walkable(s.x as i32, s.y as i32) && w.fog.state_at(p, s.x as i32, s.y as i32) == aoe_core::FogState::Visible);
        if !ok {
            continue;
        }
        for s in spots {
            w.spawn_entity(PlayerId::GAIA, kind, s, 0, 1.0, (s.x as i32, s.y as i32));
        }
        return;
    }
}

/// `Hunt`: a finished Storage Pit of `p` 5–8 tiles from `tc`.
fn place_pit(w: &mut World, p: PlayerId, tc: Vec2, rng: &mut Rng) {
    let (fw, fh) = UnitKind::StoragePit.footprint();
    for _ in 0..500 {
        let a = rng.range(0.0, std::f32::consts::TAU);
        let c = tc + Vec2::new(a.cos(), a.sin()) * rng.range(5.0, 8.0);
        let tl = (c.x as i32 - fw / 2, c.y as i32 - fh / 2);
        let free = (tl.1 - 1..=tl.1 + fh).all(|y| (tl.0 - 1..=tl.0 + fw).all(|x| w.map.is_walkable(x, y)));
        if !free || w.check_build_placement(p, UnitKind::StoragePit, tl) != 0 {
            continue;
        }
        let pos = Vec2::new(tl.0 as f32 + fw as f32 * 0.5, tl.1 as f32 + fh as f32 * 0.5);
        w.spawn_entity(p, UnitKind::StoragePit, pos, 0, 1.0, tl);
        return;
    }
}

/// `Granary`, `StoragePit`: minutes measured after the drop site is finished.
pub const GRANARY_WINDOW_MIN: f32 = 2.0;
/// `Granary`, `StoragePit`: the drop site must be placed (a foundation) by this frame.
pub const GRANARY_PLACE_BY: u64 = 60 * 30;

/// Whether `p` has a `kind` building (`done`: a finished one; else a foundation is enough).
fn own_building(w: &World, p: PlayerId, kind: UnitKind, done: bool) -> bool {
    w.entities.iter().any(|e| e.owner == p && e.kind == kind && !e.is_dying() && (!done || e.is_completed()))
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
    fn scout_lesson_has_one_villager_and_counts_new_tiles() {
        let mut w = crate::envs::fight::start(4, None);
        Lesson::Scout.setup(&mut w, &mut Rng::new(4));
        let p = PlayerId(1);
        let vils: Vec<_> = w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).map(|e| (e.id, e.pos)).collect();
        assert_eq!(vils.len(), 1);
        let mut t = Track::default();
        Lesson::Scout.track(&w, p, &mut t);
        assert_eq!(Lesson::Scout.score(&w, p, &t), Some(0.0));
        let goal = (vils[0].1 + Vec2::new(25.0, 0.0)).min(Vec2::splat(w.map.width as f32 - 2.0));
        let cmd = vec![(p, aoe_core::Command::Move { units: vec![vils[0].0], target: goal })];
        w.step(&cmd);
        for _ in 0..900 {
            w.step(&[]);
        }
        assert!(Lesson::Scout.score(&w, p, &t).unwrap() > 0.03, "walking explores new tiles");
    }

    #[test]
    fn wood_lesson_has_trees_only_away_from_the_tc_and_they_are_known() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
        let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
        for seed in 1..=8 {
            let mut w = crate::envs::fight::start(seed, dat.as_ref());
            Lesson::Wood.setup(&mut w, &mut Rng::new(seed));
            assert!(w.entities.iter().all(|e| !e.owner.is_gaia() || e.kind == UnitKind::Tree), "only trees");
            for (p, tc) in w.entities.iter().filter(|e| e.kind == UnitKind::TownCenter).map(|e| (e.owner, e.pos)).collect::<Vec<_>>() {
                assert_eq!(w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).count(), BERRY_VILS);
                assert_eq!(w.player(p).resources.wood, w.unit_cost(p, UnitKind::StoragePit).wood);
                let belief = crate::envs::hunt::as_player(p, || {
                    let mut b = crate::skills::Belief::new(&w, p);
                    b.update(&w);
                    b
                });
                assert!(belief.live_trees().all(|t| t.pos.distance(tc) >= WOOD_CLEAR));
                if dat.is_some() {
                    let known = belief.live_trees().filter(|t| t.pos.distance(tc) < WOOD_SEEN as f32).count();
                    assert!(known >= 10, "map {seed}: {known} trees known near the TC");
                }
            }
        }
    }

    #[test]
    fn hunting_lessons_have_a_herd_in_sight_and_time_the_hunt() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
        let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
        for lesson in [Lesson::Hunt, Lesson::Elephant] {
            let (kind, n, vils) = lesson.prey().unwrap();
            let mut pits = 0;
            for seed in 1..=8 {
                let mut w = crate::envs::fight::start(seed, dat.as_ref());
                lesson.setup(&mut w, &mut Rng::new(seed.wrapping_mul(0x2545_F491_4F6C_DD1D)));
                assert!(w.entities.iter().all(|e| !e.owner.is_gaia() || e.kind == kind), "{lesson:?}: only the prey");
                let p = PlayerId(1);
                let tc = own_tc(&w, p).unwrap();
                let herd: Vec<_> = w.entities.iter().filter(|e| e.kind == kind && e.pos.distance(tc) < HERD_NEAR).map(|e| e.id).collect();
                assert_eq!(herd.len(), n, "{lesson:?} map {seed}");
                assert_eq!(w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).count(), vils);
                pits += w.entities.iter().any(|e| e.owner == p && e.kind == UnitKind::StoragePit && e.is_completed()) as usize;
                if dat.is_some() {
                    let belief = crate::envs::hunt::as_player(p, || {
                        let mut b = crate::skills::Belief::new(&w, p);
                        b.update(&w);
                        b
                    });
                    assert_eq!(belief.live_wildlife(kind).count(), n, "{lesson:?} map {seed}: the herd is in sight");
                }
                // The clock starts at the first death.
                let mut t = Track::default();
                lesson.track(&w, p, &mut t);
                assert!(t.start.is_none());
                let i = w.entity_index(herd[0]).unwrap();
                w.entities[i].state = aoe_core::EntityState::Dying;
                lesson.track(&w, p, &mut t);
                assert!(t.start.is_some(), "{lesson:?} map {seed}: a death starts the clock");
            }
            assert!(pits > 0 && pits < 8, "{lesson:?}: some games have a Storage Pit, some not ({pits}/8)");
        }
    }

    #[test]
    fn age_lessons_pay_for_the_way_there_and_more_for_the_tool_age() {
        let mut w = crate::envs::fight::start(5, None);
        Lesson::AgeEasy.setup(&mut w, &mut Rng::new(5));
        let p = PlayerId(1);
        assert_eq!(w.player(p).resources.food, 500.0);
        assert!(!Lesson::AgeEasy.allows_train(UnitKind::Villager) && Lesson::Age.allows_train(UnitKind::Villager));
        assert!(!Lesson::Age.allows_train(UnitKind::Clubman));
        assert!(!Lesson::AgeEasy.allows_build(UnitKind::House) && Lesson::AgeEasy.allows_build(UnitKind::Granary));
        assert_eq!(Lesson::AgeEasy.build_cap(UnitKind::Granary), 1);
        assert_eq!(Lesson::AgeMid.build_cap(UnitKind::House), AGE_MID_HOUSES);
        assert_eq!(Lesson::AgeMid.build_cap(UnitKind::StoragePit), 1);
        assert!(Lesson::AgeMid.allows_train(UnitKind::Villager) && !Lesson::AgeMid.allows_build(UnitKind::Farm));
        let mut t = Track::default();
        Lesson::AgeEasy.track(&w, p, &mut t);
        let before = Lesson::AgeEasy.score(&w, p, &t).unwrap();
        assert!((before - 0.1).abs() < 1e-4, "all 500 food: {before}");
        w.player_mut(p).age = aoe_core::Age::Tool;
        Lesson::AgeEasy.track(&w, p, &mut t);
        let after = Lesson::AgeEasy.score(&w, p, &t).unwrap();
        assert!(after > 0.99, "the Tool Age at once pays about 1: {after}");
        assert!(!Lesson::AgeEasy.finished(&w, [t, Track::default()].iter()));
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
