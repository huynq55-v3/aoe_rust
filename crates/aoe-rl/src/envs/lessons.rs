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
    /// 5 villagers and a herd of gazelles as the map generator gives each player (the DAT's
    /// random-map line: 6±2 gazelles within 3 tiles of a point 10–24 tiles from the TC), the
    /// ground around it seen for good so the herd is known from the start; hunted where it
    /// stands, the meat has a long way home: lure it. The meat goes to the TC, or in half the
    /// games to a finished Storage Pit standing instead of the TC. The rest of the map is as
    /// the generator made it (trees, berries, mines: in the way of the luring, not to be
    /// touched) but for its lions, gazelles and elephants; only gazelles and elephants may be
    /// clicked. No stock, no building, no unit trained. Food gathered per minute from the first death until the
    /// herd's meat is all delivered, or until the 5 minutes are up (then the food delivered
    /// so far).
    Hunt,
    /// `Hunt` without the kill: 5 villagers at home, a herd of 5 gazelles as the generator
    /// places them, nothing may be clicked (a gazelle runs from a unit that comes within its
    /// sight, so it is pushed by walking at it from the far side). Scored by how much of the
    /// way home the herd came: per gazelle `(start − now) / (start − HERD_HOME)` of its
    /// distance to the drop, between −1 and 1, the mean; over once every gazelle is within
    /// `HERD_HOME` tiles of the drop, or after 3 minutes.
    Herd,
    /// `Hunt` with its villagers standing behind the herd (on its far side from the meat's
    /// drop): a gazelle hit flees from the hitter, so from there it runs home. The first step
    /// of luring: the value of standing behind the herd, learnt here, then pulls the
    /// villagers round the herd in `Hunt`.
    HuntEasy,
    /// As `Hunt` with 6 villagers and a group of elephants (the generator's 2±1).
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
    /// Farming, step 1: already in the Tool Age with a Market standing, 5 villagers, the wood
    /// for `FARMS` farms, nothing of Gaia's on the map (the farms are the only food); no
    /// building but farms, no unit trained, no research: food gathered per minute over 6
    /// minutes.
    Farm,
    /// Farming, step 2: the Stone Age with a Granary and a Storage Pit standing (the age is
    /// open), the age's 500 food and the wood for a Market and `FARMS` farms; no building but
    /// the Market and farms, no research but the Tool Age: food gathered per minute over 10
    /// minutes. Nothing pays for the age itself: it is worth what the farms bring after.
    FarmAge,
    /// Farming, step 3: as `FarmAge` without the two buildings, and the wood for them too (one
    /// each of the Granary, Storage Pit and Barracks may be built): over 12 minutes.
    FarmFull,
    /// The normal start: what the economy holds after 8 minutes, stock plus 50 a villager,
    /// against the start (spending on what brings nothing back, such as houses nobody needs,
    /// is a loss; a house that lets a villager come pays).
    Economy,
    /// The real game (`fight::start`), won by beating the other side.
    Full,
}

pub const LESSONS: [Lesson; 17] = [
    Lesson::Berries,
    Lesson::Granary,
    Lesson::Scout,
    Lesson::Wood,
    Lesson::StoragePit,
    Lesson::Herd,
    Lesson::HuntEasy,
    Lesson::Hunt,
    Lesson::Elephant,
    Lesson::AgeEasy,
    Lesson::AgeMid,
    Lesson::Age,
    Lesson::Farm,
    Lesson::FarmAge,
    Lesson::FarmFull,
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
            Lesson::Herd => "đẩy hươu",
            Lesson::HuntEasy => "lùa hươu dễ",
            Lesson::Elephant => "câu voi",
            Lesson::Age => "lên đời",
            Lesson::AgeEasy => "lên đời dễ",
            Lesson::AgeMid => "lên đời vừa",
            Lesson::Farm => "làm ruộng",
            Lesson::FarmAge => "lên đời làm ruộng",
            Lesson::FarmFull => "ruộng từ đầu",
            Lesson::Economy => "kinh tế",
            Lesson::Full => "ván đầy đủ",
        }
    }

    /// The name `parse` takes (files, flags).
    pub fn tag(self) -> &'static str {
        match self {
            Lesson::Berries => "berries",
            Lesson::Granary => "granary",
            Lesson::Scout => "scout",
            Lesson::Wood => "wood",
            Lesson::StoragePit => "bs",
            Lesson::Herd => "herd",
            Lesson::HuntEasy => "hunt_easy",
            Lesson::Hunt => "hunt",
            Lesson::Elephant => "elephant",
            Lesson::AgeEasy => "age_easy",
            Lesson::AgeMid => "age_mid",
            Lesson::Age => "age",
            Lesson::Farm => "farm",
            Lesson::FarmAge => "farm_age",
            Lesson::FarmFull => "farm_full",
            Lesson::Economy => "eco",
            Lesson::Full => "full",
        }
    }

    /// What to do and what is not allowed, for a person playing the lesson as a demonstration
    /// (the game client does not hold them to the rules: orders the lesson forbids are left
    /// out of what the policy learns).
    pub fn brief(self) -> &'static str {
        match self {
            Lesson::Berries => "Hái quả: đặt 1 BG cạnh bụi quả, cho dân hái và mang về. Chỉ xây BG, không ra dân.",
            Lesson::Granary => "Đặt BG: đặt BG sát bụi quả trong phút đầu rồi hái (chấm 2 phút sau khi BG xong). Chỉ xây BG, không ra dân.",
            Lesson::Scout => "Trinh sát: 1 dân đi mở bản đồ càng nhiều càng tốt trong 3 phút. Không click vào cây/quả/mỏ/thú.",
            Lesson::Wood => "Chặt gỗ: đặt BS sát rừng, chặt và mang gỗ về. Chỉ xây BS, không ra dân.",
            Lesson::StoragePit => "Đặt BS: đặt BS sát rừng trong phút đầu rồi chặt (chấm 2 phút sau khi BS xong). Chỉ xây BS, không ra dân.",
            Lesson::Herd => "Đẩy hươu: KHÔNG click vào hươu. Đi vòng ra sau bầy, bước tới để hươu chạy về TC/BS.",
            Lesson::HuntEasy => "Lùa hươu dễ: dân đứng sau bầy; bắn hươu để nó chạy về nhà, giết gần nhà, mang thịt về.",
            Lesson::Hunt => "Lùa hươu: đi vòng ra sau bầy, bắn để hươu chạy về nhà, giết gần nhà, mang thịt về. Chỉ click hươu.",
            Lesson::Elephant => "Câu voi: bắn voi để nó đuổi về gần nhà, cả nhóm cùng đánh, mang thịt về. Chỉ click voi.",
            Lesson::AgeEasy => "Lên đời dễ: có sẵn 500 thịt, xây 2 trong BG/BS/Nhà lính rồi bấm lên Đời Công Cụ ở TC. Không ra dân.",
            Lesson::AgeMid => "Lên đời vừa: ra dân, kiếm 500 thịt, xây 2 trong BG/BS/Nhà lính (mỗi loại 1, tối đa 4 nhà dân), lên Đời Công Cụ thật nhanh.",
            Lesson::Age => "Lên đời: từ đầu ván, lên Đời Công Cụ thật nhanh với nhiều dân. Chỉ ra dân.",
            Lesson::Farm => "Làm ruộng: đã ở Đời Công Cụ, có Chợ; xây ruộng và cho dân làm ruộng. Chỉ xây ruộng, không ra dân, không nghiên cứu.",
            Lesson::FarmAge => "Lên đời làm ruộng: có sẵn BG, BS, 500 thịt; lên Đời Công Cụ, xây Chợ, rồi xây ruộng và làm ruộng. Không ra dân.",
            Lesson::FarmFull => "Ruộng từ đầu: xây 2 trong BG/BS/Nhà lính (mở đời), lên đời, xây Chợ, rồi làm ruộng. Không ra dân.",
            Lesson::Economy => "Kinh tế: làm giàu nhất có thể trong 8 phút (tài nguyên + 50 mỗi dân).",
            Lesson::Full => "Ván đầy đủ: đánh thắng máy. [F9] lưu khi xong.",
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
            "hunt_easy" | "hunteasy" => Some(Lesson::HuntEasy),
            "herd" | "push" => Some(Lesson::Herd),
            "elephant" => Some(Lesson::Elephant),
            "age" => Some(Lesson::Age),
            "age_easy" | "ageeasy" => Some(Lesson::AgeEasy),
            "age_mid" | "agemid" => Some(Lesson::AgeMid),
            "farm" => Some(Lesson::Farm),
            "farm_age" | "farmage" => Some(Lesson::FarmAge),
            "farm_full" | "farmfull" => Some(Lesson::FarmFull),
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
            Lesson::Hunt | Lesson::HuntEasy | Lesson::Elephant => 5 * 60 * 30,
            Lesson::Herd => 3 * 60 * 30,
            Lesson::Age | Lesson::AgeMid => 15 * 60 * 30,
            Lesson::AgeEasy => 4 * 60 * 30,
            Lesson::Wood => 5 * 60 * 30,
            Lesson::Economy => 8 * 60 * 30,
            Lesson::Farm => 6 * 60 * 30,
            Lesson::FarmAge => 10 * 60 * 30,
            Lesson::FarmFull => 12 * 60 * 30,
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
            Lesson::Hunt | Lesson::HuntEasy | Lesson::Elephant => Some(match (t.start, t.end) {
                (_, Some(rate)) => rate,
                (Some(s0), None) => hunt_rate(w, p, s0),
                _ => 0.0,
            } / 75.0),
            // 1 = every gazelle brought home.
            Lesson::Herd => Some(t.end.unwrap_or_else(|| herd_pull(t))),
            Lesson::Age | Lesson::AgeMid | Lesson::AgeEasy => Some(t.end.unwrap_or_else(|| age_progress(w, p))),
            // 1 = 75 wood a minute over the lesson.
            Lesson::Wood => Some(g.wood / (75.0 * 5.0)),
            // 1 = 1000 more than at the start.
            Lesson::Economy => Some(t.start.map_or(0.0, |(_, v0)| (economy_value(w, p) - v0) / 1000.0)),
            // 1 = 75 food a minute over the lesson (the farms are the only food).
            Lesson::Farm | Lesson::FarmAge | Lesson::FarmFull => Some(g.food / (75.0 * self.ticks() as f32 / (60.0 * 30.0))),
            Lesson::Full => None,
        }
    }

    /// Buildings the lesson lets the policy place.
    pub fn allows_build(self, k: UnitKind) -> bool {
        match self {
            Lesson::Berries | Lesson::Granary => k == UnitKind::Granary,
            Lesson::Wood | Lesson::StoragePit => k == UnitKind::StoragePit,
            Lesson::Scout | Lesson::Hunt | Lesson::HuntEasy | Lesson::Herd | Lesson::Elephant => false,
            // The wood is just enough for the two buildings that open the age.
            Lesson::AgeEasy => matches!(k, UnitKind::Granary | UnitKind::StoragePit | UnitKind::Barracks),
            Lesson::AgeMid => matches!(k, UnitKind::Granary | UnitKind::StoragePit | UnitKind::Barracks | UnitKind::House),
            Lesson::Farm => k == UnitKind::Farm,
            Lesson::FarmAge => matches!(k, UnitKind::Market | UnitKind::Farm),
            Lesson::FarmFull => matches!(k, UnitKind::Granary | UnitKind::StoragePit | UnitKind::Barracks | UnitKind::Market | UnitKind::Farm),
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
            Lesson::FarmAge | Lesson::FarmFull if k != UnitKind::Farm => 1,
            _ => usize::MAX,
        }
    }

    /// A potential added to the score while the lesson runs and gone at its end (the reward is
    /// its change, so it sums to nothing; Ng et al. 1999: the best play stays the same) to
    /// give a signal on the way: `HuntEasy`, the herd brought nearer the meat's drop.
    pub fn shaping(self, t: &Track) -> f32 {
        if self == Lesson::Herd {
            // The villagers drawn round to the herd's far side, where they push it home.
            return HERD_GUIDE * t.guide;
        }
        if self != Lesson::HuntEasy {
            return 0.0;
        }
        let pulls: Vec<f32> = t.herd_d.iter().filter(|s| s.0 != 0 && s.1 > 0.0).map(|s| ((s.1 - s.2) / s.1).clamp(-1.0, 1.0)).collect();
        if pulls.is_empty() { 0.0 } else { HERD_PULL * pulls.iter().sum::<f32>() / pulls.len() as f32 }
    }

    /// The hunting lessons: the prey and the villagers.
    pub fn prey(self) -> Option<(UnitKind, usize)> {
        match self {
            Lesson::Hunt | Lesson::HuntEasy | Lesson::Herd => Some((UnitKind::Gazelle, 5)),
            Lesson::Elephant => Some((UnitKind::Elephant, 6)),
            _ => None,
        }
    }

    /// Whether units may right-click Gaia's objects (gather, hunt): not while scouting, so
    /// the villager walks instead of cutting the nearest tree.
    ///
    /// The hunting lessons: only the prey; trees, berries and mines are only in the way.
    pub fn allows_gather(self, k: UnitKind) -> bool {
        match self {
            // `Herd`: the gazelles are pushed, never clicked.
            Lesson::Scout | Lesson::Herd => false,
            Lesson::Hunt | Lesson::HuntEasy | Lesson::Elephant => matches!(k, UnitKind::Gazelle | UnitKind::Elephant),
            _ => true,
        }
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
            | Lesson::HuntEasy
            | Lesson::Herd
            | Lesson::Elephant
            | Lesson::AgeEasy
            | Lesson::Farm
            | Lesson::FarmAge
            | Lesson::FarmFull => false,
            Lesson::Age | Lesson::AgeMid => u == UnitKind::Villager,
            _ => true,
        }
    }

    /// Whether units may attack the other side's: only in the full game (the lessons are two
    /// drills on one map; a villager that wanders to the other base and chases its villagers
    /// is lost to the drill).
    pub fn allows_attack(self) -> bool {
        self == Lesson::Full
    }

    /// Whether the lesson lets a building research DAT tech `tech`: the farming lessons only
    /// the Tool Age (101), none at all in the first.
    pub fn allows_research(self, tech: u16) -> bool {
        match self {
            Lesson::Farm => false,
            Lesson::FarmAge | Lesson::FarmFull => tech == 101,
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
        if let Some((kind, _)) = self.prey() {
            track_hunt(w, p, kind, self == Lesson::Herd, t);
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
            Lesson::Hunt | Lesson::HuntEasy | Lesson::Herd | Lesson::Elephant => {
                let (kind, want) = self.prey().unwrap();
                let size = (self == Lesson::Herd).then_some(HERD_PUSHED);
                // The generator's map stays (obstacles) but for its lions and its own herds.
                w.retain_entities(|e| !e.owner.is_gaia() || !matches!(e.kind, UnitKind::Lion | UnitKind::Gazelle | UnitKind::Elephant));
                // Half the games: a Storage Pit takes the meat, no TC.
                let pit = rng.f32() < 0.5;
                for &(p, tc) in &tcs {
                    w.player_mut(p).resources = aoe_core::Resources::default();
                    let drop = if pit { place_pit(w, p, tc, rng) } else { None }.unwrap_or(tc);
                    // `HuntEasy`: a herd with room behind it for the villagers.
                    let behind = (self == Lesson::HuntEasy).then_some((drop, want));
                    let herd = place_herd(w, p, tc, kind, size, behind, rng);
                    match (herd, behind) {
                        (Some(c), Some(_)) => stand_behind(w, p, c, drop, want),
                        _ => {
                            let vils = w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).count();
                            add_villagers(w, p, tc, want.saturating_sub(vils));
                        }
                    }
                }
                if pit {
                    w.retain_entities(|e| e.kind != UnitKind::TownCenter);
                }
            }
            Lesson::AgeEasy => {
                for &(p, _) in &tcs {
                    w.player_mut(p).resources = aoe_core::Resources { food: 500.0, wood: 250.0, gold: 0.0, stone: 0.0 };
                }
            }
            Lesson::Farm | Lesson::FarmAge | Lesson::FarmFull => {
                w.retain_entities(|e| !e.owner.is_gaia());
                for &(p, tc) in &tcs {
                    let vils = w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).count();
                    add_villagers(w, p, tc, BERRY_VILS.saturating_sub(vils));
                    let [farm, market, granary, pit] = [UnitKind::Farm, UnitKind::Market, UnitKind::Granary, UnitKind::StoragePit].map(|k| w.unit_cost(p, k).wood);
                    let farms = FARMS as f32 * farm;
                    let (food, wood) = match self {
                        Lesson::Farm => {
                            reach_tool_age(w, p);
                            place_building(w, p, UnitKind::Market, tc, (6.0, 10.0), rng);
                            (0.0, farms)
                        }
                        Lesson::FarmAge => {
                            place_building(w, p, UnitKind::Granary, tc, (5.0, 9.0), rng);
                            place_building(w, p, UnitKind::StoragePit, tc, (5.0, 9.0), rng);
                            (AGE_FOOD, market + farms)
                        }
                        _ => (AGE_FOOD, granary + pit + market + farms),
                    };
                    w.player_mut(p).resources = aoe_core::Resources { food, wood, gold: 0.0, stone: 0.0 };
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
    /// `HuntEasy`, `Herd`: the herd's animals (id, distance from the meat's drop at the start,
    /// last known distance; id 0 = none), for the shaping in [`Lesson::shaping`] and the
    /// score of `Herd`.
    pub herd_d: [(u32, f32, f32); HERD_MAX],
    /// `Granary`: the frame the Granary was finished and the food gathered by then.
    /// `Scout`: the first frame and the tiles explored then.
    /// `Hunt`: the frame the first gazelle died and the food gathered by then.
    /// `Economy`: the first frame and [`economy_value`] then.
    pub start: Option<(u64, f32)>,
    /// `Granary`: the food gathered in the window after it (0 with no Granary placed in time).
    pub end: Option<f32>,
    /// `Hunt`: gazelles of the side's herd at the start.
    pub herd: usize,
    /// `Herd`: how near the villagers are to the spot behind the herd (0–1, the mean; see
    /// [`herd_guide`]).
    pub guide: f32,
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

/// Where `p`'s meat goes: the TC, or the Storage Pit that stands instead of it.
pub fn home(w: &World, p: PlayerId) -> Option<Vec2> {
    own_tc(w, p).or_else(|| w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::StoragePit && !e.is_dying()).map(|e| e.pos))
}

/// `Hunt`: food a minute since the first death `(frame, food then)`; at least a minute counted.
fn hunt_rate(w: &World, p: PlayerId, (t0, f0): (u64, f32)) -> f32 {
    let min = ((w.tick - t0) as f32 / (60.0 * 30.0)).max(1.0);
    (w.player(p).stats.gathered.food - f0) / min
}

fn track_hunt(w: &World, p: PlayerId, kind: UnitKind, push: bool, t: &mut Track) {
    if t.end.is_some() {
        return;
    }
    let Some(tc) = home(w, p) else { return };
    let herd = || w.entities.iter().filter(|e| e.kind == kind && e.pos.distance(tc) < HERD_NEAR);
    let alive = herd().filter(|e| !e.is_dying() && !e.is_carcass).count();
    if w.tick == 0 || t.herd == 0 {
        t.herd = t.herd.max(alive);
    }
    // Where each animal is (dead ones where they fell, until the carcass is gone).
    if t.herd_d[0].0 == 0 {
        for (slot, e) in t.herd_d.iter_mut().zip(herd()) {
            let d = e.pos.distance(tc);
            *slot = (e.id.0, d, d);
        }
    } else {
        for slot in t.herd_d.iter_mut().filter(|s| s.0 != 0) {
            if let Some(e) = w.entity(aoe_core::EntityId(slot.0)) {
                slot.2 = e.pos.distance(tc);
            }
        }
    }
    if push {
        t.guide = herd_guide(w, p, tc, t);
        // `Herd`: over once every gazelle is home.
        if t.herd_d.iter().filter(|s| s.0 != 0).all(|s| s.2 <= HERD_HOME) && t.herd_d[0].0 != 0 {
            t.end = Some(herd_pull(t));
        }
        return;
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

/// Hunting lessons, from the DAT's random-map lines (Hilly): the herd's middle is this many
/// tiles from the TC (the player's gazelle line; elephants have no line per player and take
/// the same), and its animals within `HERD_AREA` tiles of it.
pub const HERD_RANGE: (f32, f32) = (10.0, 24.0);
pub const HERD_AREA: f32 = 3.0;
/// The most animals in a herd (gazelles 6+2).
pub const HERD_MAX: usize = 8;
/// `HuntEasy`: shaping weight of the herd brought home (all of it from where it stood to the
/// drop: this much).
pub const HERD_PULL: f32 = 0.5;
/// `Herd`: the gazelles pushed, and how near the drop (tiles) a gazelle counts as home.
pub const HERD_PUSHED: usize = 5;
pub const HERD_HOME: f32 = 5.0;

/// `Herd`: how much of the way home the herd came, the mean over its gazelles of
/// `(start − now) / (start − HERD_HOME)`, each between −1 and 1.
pub fn herd_pull(t: &Track) -> f32 {
    let pulls: Vec<f32> =
        t.herd_d.iter().filter(|s| s.0 != 0).map(|s| ((s.1 - s.2) / (s.1 - HERD_HOME).max(1.0)).clamp(-1.0, 1.0)).collect();
    if pulls.is_empty() { 0.0 } else { pulls.iter().sum::<f32>() / pulls.len() as f32 }
}

/// `Herd`: weight of the shaping that draws the villagers behind the herd; the spot is this
/// many tiles past the herd's middle on its far side from the drop (a gazelle runs from a
/// unit within 3 tiles), and the pull reaches this far.
pub const HERD_GUIDE: f32 = 0.3;
pub const GUIDE_BEHIND: f32 = 4.0;
pub const GUIDE_REACH: f32 = 30.0;

/// `Herd`: per villager `1 − distance to the spot behind the herd / GUIDE_REACH` (at least 0),
/// the mean. The spot moves with the herd, so it stays behind it on the way home.
fn herd_guide(w: &World, p: PlayerId, home: Vec2, t: &Track) -> f32 {
    let live: Vec<Vec2> = t.herd_d.iter().filter(|s| s.0 != 0).filter_map(|s| w.entity(aoe_core::EntityId(s.0))).map(|e| e.pos).collect();
    if live.is_empty() {
        return 0.0;
    }
    let mid = live.iter().copied().sum::<Vec2>() / live.len() as f32;
    let spot = mid + (mid - home).normalize_or_zero() * GUIDE_BEHIND;
    let near: Vec<f32> = w
        .entities
        .iter()
        .filter(|e| e.owner == p && e.kind == UnitKind::Villager && !e.is_dying())
        .map(|e| (1.0 - e.pos.distance(spot) / GUIDE_REACH).max(0.0))
        .collect();
    if near.is_empty() { 0.0 } else { near.iter().sum::<f32>() / near.len() as f32 }
}

/// The ground seen for good around the herd (tiles past its area).
pub const HERD_SEEN: i32 = 4;

/// How many in a herd: the DAT's 6±2 gazelles, 2±1 elephants.
fn herd_size(kind: UnitKind, rng: &mut Rng) -> usize {
    if kind == UnitKind::Elephant { 1 + rng.below(3) } else { 4 + rng.below(5) }
}

/// Hunting lessons: a herd of `kind` for `p` as the map generator makes it, the ground
/// around it seen for good (the herd is known from the start).
/// `behind`: the drop and a number of villagers that must find room on the herd's far side.
/// `size`: so many animals instead of the generator's number.
fn place_herd(w: &mut World, p: PlayerId, tc: Vec2, kind: UnitKind, size: Option<usize>, behind: Option<(Vec2, usize)>, rng: &mut Rng) -> Option<Vec2> {
    let n = size.unwrap_or_else(|| herd_size(kind, rng));
    for _ in 0..500 {
        let a = rng.range(0.0, std::f32::consts::TAU);
        let c = tc + Vec2::new(a.cos(), a.sin()) * rng.range(HERD_RANGE.0, HERD_RANGE.1);
        let mut spots: Vec<Vec2> = Vec::new();
        for _ in 0..n * 20 {
            if spots.len() == n {
                break;
            }
            let (b, r) = (rng.range(0.0, std::f32::consts::TAU), rng.range(0.3, HERD_AREA));
            let s = c + Vec2::new(b.cos(), b.sin()) * r;
            // On the map (a cast to `i32` would take -0.5 for tile 0).
            let inside = s.x >= 1.0 && s.y >= 1.0 && s.x < w.map.width as f32 - 1.0 && s.y < w.map.height as f32 - 1.0;
            let free = w.entities.iter().all(|e| e.pos.distance(s) > 1.2);
            if inside && free && w.map.is_walkable(s.x as i32, s.y as i32) && spots.iter().all(|o| o.distance(s) > 0.9) {
                spots.push(s);
            }
        }
        if spots.len() < n || behind.is_some_and(|(d, k)| behind_spots(w, c, d, k).len() < k) {
            continue;
        }
        let (x, y, r) = (c.x as i32, c.y as i32, HERD_AREA as i32 + HERD_SEEN);
        w.add_static_sight(aoe_core::fog::SightArea::Rect { player: p.0, x1: x - r, y1: y - r, x2: x + r, y2: y + r });
        for s in spots {
            w.spawn_entity(PlayerId::GAIA, kind, s, 0, 1.0, (s.x as i32, s.y as i32));
        }
        return Some(c);
    }
    None
}

/// `HuntEasy`: how far behind the herd's middle (tiles) the villagers stand.
pub const BEHIND: f32 = HERD_AREA + 2.5;

/// `HuntEasy`: `p`'s `n` villagers stand on the far side of the herd at `herd` from `drop`,
/// in a row across the line from the drop through the herd (the start's villagers go; none
/// is made and removed again, so a replay makes the same ones).
fn stand_behind(w: &mut World, p: PlayerId, herd: Vec2, drop: Vec2, n: usize) {
    let vils: Vec<aoe_core::EntityId> = w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).map(|e| e.id).collect();
    let spots = behind_spots(w, herd, drop, n);
    if spots.len() < n {
        // No room behind this herd (`place_herd` checked): the villagers stay home.
        return;
    }
    w.retain_entities(|e| !vils.contains(&e.id));
    for s in spots {
        w.spawn_entity(p, UnitKind::Villager, s, 0, 1.0, (s.x as i32, s.y as i32));
    }
}

/// Up to `n` free tiles on the far side of `herd` from `drop`, in rows across the line.
fn behind_spots(w: &World, herd: Vec2, drop: Vec2, n: usize) -> Vec<Vec2> {
    let dir = (herd - drop).normalize_or_zero();
    let side = Vec2::new(-dir.y, dir.x);
    let mut spots: Vec<Vec2> = Vec::new();
    'find: for back in [0.0, 1.0, 2.0, 3.0, 4.0] {
        for k in 0..12 {
            if spots.len() == n {
                break 'find;
            }
            let off = if k % 2 == 0 { k as f32 / 2.0 } else { -((k + 1) as f32 / 2.0) } * 1.2;
            let s = herd + dir * (BEHIND + back) + side * off;
            let inside = s.x >= 1.0 && s.y >= 1.0 && s.x < w.map.width as f32 - 1.0 && s.y < w.map.height as f32 - 1.0;
            let s = Vec2::new(s.x.floor() + 0.5, s.y.floor() + 0.5);
            if inside && w.map.is_walkable(s.x as i32, s.y as i32) && w.entities.iter().all(|e| e.pos.distance(s) > 1.0) && spots.iter().all(|o| o.distance(s) > 1.0) {
                spots.push(s);
            }
        }
    }
    spots
}

/// `Hunt`: a finished Storage Pit of `p` 5–8 tiles from `tc`.
fn place_pit(w: &mut World, p: PlayerId, tc: Vec2, rng: &mut Rng) -> Option<Vec2> {
    place_building(w, p, UnitKind::StoragePit, tc, (5.0, 8.0), rng)
}

/// A finished `kind` of `p` at a distance in `dist` (tiles) from `tc`, with a free ring
/// around it.
fn place_building(w: &mut World, p: PlayerId, kind: UnitKind, tc: Vec2, dist: (f32, f32), rng: &mut Rng) -> Option<Vec2> {
    let (fw, fh) = kind.footprint();
    for _ in 0..500 {
        let a = rng.range(0.0, std::f32::consts::TAU);
        let c = tc + Vec2::new(a.cos(), a.sin()) * rng.range(dist.0, dist.1);
        let tl = (c.x as i32 - fw / 2, c.y as i32 - fh / 2);
        let free = (tl.1 - 1..=tl.1 + fh).all(|y| (tl.0 - 1..=tl.0 + fw).all(|x| w.map.is_walkable(x, y)));
        if !free || w.check_build_placement(p, kind, tl) != 0 {
            continue;
        }
        let pos = Vec2::new(tl.0 as f32 + fw as f32 * 0.5, tl.1 as f32 + fh as f32 * 0.5);
        w.spawn_entity(p, kind, pos, 0, 1.0, tl);
        return Some(pos);
    }
    None
}

/// Farming lessons: farms the wood pays for (one per villager).
pub const FARMS: usize = 5;
/// The Tool Age's food.
pub const AGE_FOOD: f32 = 500.0;

/// `p` is in the Tool Age (the age tech done, as if researched).
fn reach_tool_age(w: &mut World, p: PlayerId) {
    if let Some(t) = w.age_tech_id(p, aoe_core::Age::Tool) {
        w.do_tech(p, t);
    }
    let pl = w.player_mut(p);
    pl.age = pl.age.max(aoe_core::Age::Tool);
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
    /// Games currently in flight per lesson (keeps active envs balanced across lessons).
    pub running: [usize; N_LESSONS],
}

impl Curriculum {
    pub fn new(on: [bool; N_LESSONS], full_share: f32) -> Self {
        Curriculum { on, full_share, avg: [0.0; N_LESSONS], games: [0; N_LESSONS], running: [0; N_LESSONS] }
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

    /// Picks the lesson with the largest deficit relative to [`Self::probs`] among active
    /// envs and increments [`Self::running`].
    pub fn start_game(&mut self, rng: &mut Rng) -> Lesson {
        let p = self.probs();
        let total = (self.running.iter().sum::<usize>() + 1) as f32;
        let chosen = (0..N_LESSONS)
            .filter(|&i| self.on[i] && p[i] > 0.0)
            .max_by(|&a, &b| {
                let da = p[a] * total - self.running[a] as f32 + rng.range(0.0, 1e-3);
                let db = p[b] * total - self.running[b] as f32 + rng.range(0.0, 1e-3);
                da.total_cmp(&db)
            })
            .unwrap_or_else(|| LESSONS.iter().rev().find(|l| self.on[l.index()]).map_or(Lesson::Full.index(), |l| l.index()));
        self.running[chosen] += 1;
        LESSONS[chosen]
    }

    pub fn finish_game(&mut self, l: Lesson) {
        let i = l.index();
        self.running[i] = self.running[i].saturating_sub(1);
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
    fn the_herd_lesson_scores_the_gazelles_brought_home() {
        for seed in 1..=8 {
            let mut w = crate::envs::fight::start(seed, None);
            Lesson::Herd.setup(&mut w, &mut Rng::new(seed.wrapping_mul(0x2545_F491_4F6C_DD1D)));
            assert!(!Lesson::Herd.allows_gather(UnitKind::Gazelle), "the gazelles are pushed, not clicked");
            let p = PlayerId(1);
            let tc = home(&w, p).unwrap();
            let herd: Vec<_> = w.entities.iter().filter(|e| e.kind == UnitKind::Gazelle && e.pos.distance(tc) < HERD_NEAR).map(|e| e.id).collect();
            assert_eq!(herd.len(), HERD_PUSHED, "map {seed}");
            assert_eq!(w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).count(), 5);
            let mut t = Track::default();
            Lesson::Herd.track(&w, p, &mut t);
            assert_eq!(Lesson::Herd.score(&w, p, &t), Some(0.0));
            // Villagers walked behind the herd: the guide goes up, the score does not.
            let mid = herd.iter().map(|&id| w.entity(id).unwrap().pos).sum::<Vec2>() / herd.len() as f32;
            let g0 = Lesson::Herd.shaping(&t);
            let spot = mid + (mid - tc).normalize() * GUIDE_BEHIND;
            let v = w.entities.iter().position(|e| e.owner == p && e.kind == UnitKind::Villager).unwrap();
            w.entities[v].pos = spot;
            Lesson::Herd.track(&w, p, &mut t);
            assert!(Lesson::Herd.shaping(&t) > g0, "map {seed}: behind the herd pays on the way");
            assert_eq!(Lesson::Herd.score(&w, p, &t), Some(0.0));
            // One home: a fifth of the way; all home: 1 and over.
            let i = w.entity_index(herd[0]).unwrap();
            w.entities[i].pos = tc + Vec2::new(3.0, 0.0);
            Lesson::Herd.track(&w, p, &mut t);
            let one = Lesson::Herd.score(&w, p, &t).unwrap();
            assert!((one - 0.2).abs() < 1e-3, "map {seed}: {one}");
            assert!(!Lesson::Herd.finished(&w, [t].iter()));
            for &id in &herd {
                let i = w.entity_index(id).unwrap();
                w.entities[i].pos = tc + Vec2::new(0.0, 3.0);
            }
            Lesson::Herd.track(&w, p, &mut t);
            assert_eq!(Lesson::Herd.score(&w, p, &t), Some(1.0));
            assert!(Lesson::Herd.finished(&w, [t].iter()));
        }
    }

    #[test]
    fn hunting_lessons_have_a_herd_in_sight_and_time_the_hunt() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
        let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
        for lesson in [Lesson::Hunt, Lesson::HuntEasy, Lesson::Elephant] {
            let (kind, vils) = lesson.prey().unwrap();
            let sizes = if kind == UnitKind::Elephant { 1..=3 } else { 4..=8 };
            let mut pits = 0;
            for seed in 1..=8 {
                let mut w = crate::envs::fight::start(seed, dat.as_ref());
                lesson.setup(&mut w, &mut Rng::new(seed.wrapping_mul(0x2545_F491_4F6C_DD1D)));
                assert!(w.entities.iter().all(|e| !matches!(e.kind, UnitKind::Lion) && (e.kind != UnitKind::Gazelle && e.kind != UnitKind::Elephant || e.kind == kind)), "{lesson:?}: no lion, only the lesson's herd");
                assert!(w.entities.iter().any(|e| e.kind == UnitKind::Tree), "{lesson:?}: the generator's trees stay");
                for k in [UnitKind::Tree, UnitKind::BerryBush, UnitKind::GoldMine, UnitKind::StoneMine] {
                    assert!(!lesson.allows_gather(k), "{lesson:?}: {k:?} is only in the way");
                }
                assert!(lesson.allows_gather(kind));
                let p = PlayerId(1);
                let tc = home(&w, p).unwrap();
                let herd: Vec<_> = w.entities.iter().filter(|e| e.kind == kind && e.pos.distance(tc) < HERD_NEAR).map(|e| e.id).collect();
                assert!(sizes.contains(&herd.len()), "{lesson:?} map {seed}: {} in the herd", herd.len());
                let d = herd.iter().map(|&id| w.entity(id).unwrap().pos.distance(tc)).fold(f32::MAX, f32::min);
                assert!(d >= HERD_RANGE.0 - HERD_AREA - 8.0, "{lesson:?} map {seed}: the herd {d:.1} tiles away");
                assert_eq!(w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).count(), vils);
                // The meat goes to the TC or to a Storage Pit, never both.
                let pit = w.entities.iter().any(|e| e.owner == p && e.kind == UnitKind::StoragePit && e.is_completed());
                assert_ne!(pit, own_tc(&w, p).is_some(), "{lesson:?} map {seed}: a TC or a Storage Pit");
                pits += pit as usize;
                if lesson == Lesson::HuntEasy {
                    // The villagers stand on the herd's far side from the drop.
                    let mid = herd.iter().map(|&id| w.entity(id).unwrap().pos).sum::<Vec2>() / herd.len() as f32;
                    let vils: Vec<Vec2> = w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).map(|e| e.pos).collect();
                    let behind = vils.iter().filter(|v| v.distance(tc) > mid.distance(tc)).count();
                    assert_eq!(behind, vils.len(), "map {seed}: all villagers behind the herd");
                }
                if dat.is_some() {
                    let belief = crate::envs::hunt::as_player(p, || {
                        let mut b = crate::skills::Belief::new(&w, p);
                        b.update(&w);
                        b
                    });
                    assert_eq!(belief.live_wildlife(kind).count(), herd.len(), "{lesson:?} map {seed}: the herd is in sight");
                }
                // The clock starts at the first death.
                let mut t = Track::default();
                lesson.track(&w, p, &mut t);
                assert!(t.start.is_none());
                let i = w.entity_index(herd[0]).unwrap();
                w.entities[i].state = aoe_core::EntityState::Dying;
                lesson.track(&w, p, &mut t);
                assert!(t.start.is_some(), "{lesson:?} map {seed}: a death starts the clock");
                if lesson == Lesson::HuntEasy {
                    // An animal brought to the drop: the shaping goes up, the score does not.
                    assert_eq!(lesson.shaping(&t), 0.0);
                    let before = lesson.score(&w, p, &t);
                    let j = w.entity_index(herd[1]).unwrap();
                    w.entities[j].pos = tc + Vec2::new(1.0, 1.0);
                    lesson.track(&w, p, &mut t);
                    assert!(lesson.shaping(&t) > 0.0, "map {seed}: nearer the drop pays on the way");
                    assert_eq!(lesson.score(&w, p, &t), before);
                }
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
    fn farming_lessons_start_where_the_farms_are_one_step_away() {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
        let Some(dat) = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap()) else { return };
        let p = PlayerId(1);
        for seed in 1..=4 {
            // Step 1: farms can be built at once, and the farmers bring food in.
            let mut w = crate::envs::fight::start(seed, Some(&dat));
            Lesson::Farm.setup(&mut w, &mut Rng::new(seed));
            assert!(w.entities.iter().all(|e| !e.owner.is_gaia()), "nothing of Gaia's");
            assert!(w.player(p).age >= aoe_core::Age::Tool);
            assert!(own_building(&w, p, UnitKind::Market, true), "map {seed}: a Market stands");
            assert_eq!(w.can_build(p, UnitKind::Farm), Ok(()), "map {seed}: farms open");
            assert_eq!(w.player(p).resources.wood, FARMS as f32 * w.unit_cost(p, UnitKind::Farm).wood);

            // Step 2: the Tool Age is open at the TC, the Market not yet.
            let mut w = crate::envs::fight::start(seed, Some(&dat));
            Lesson::FarmAge.setup(&mut w, &mut Rng::new(seed));
            assert_eq!(w.player(p).age, aoe_core::Age::Stone);
            assert!(w.can_build(p, UnitKind::Market).is_err());
            let tc = w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).unwrap().id;
            assert_eq!(w.research_blocker(p, tc, 101), None, "map {seed}: the Tool Age is open");
            assert_eq!(w.player(p).resources.food, AGE_FOOD);

            // Step 3: nothing stands but the TC; the age needs two buildings first.
            let mut w = crate::envs::fight::start(seed, Some(&dat));
            Lesson::FarmFull.setup(&mut w, &mut Rng::new(seed));
            assert!(!own_building(&w, p, UnitKind::Granary, false) && !own_building(&w, p, UnitKind::StoragePit, false));
            assert!(w.research_blocker(p, tc, 101).is_some());
        }
        // Farmers on finished farms bring food in, and the lesson scores it.
        let mut w = crate::envs::fight::start(1, Some(&dat));
        Lesson::Farm.setup(&mut w, &mut Rng::new(1));
        let tc = own_tc(&w, p).unwrap();
        let vils: Vec<_> = w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).map(|e| e.id).collect();
        let mut farms = Vec::new();
        for _ in 0..FARMS {
            let before: Vec<_> = w.entities.iter().map(|e| e.id).collect();
            place_building(&mut w, p, UnitKind::Farm, tc, (3.0, 6.0), &mut Rng::new(farms.len() as u64 + 9));
            farms.extend(w.entities.iter().filter(|e| e.kind == UnitKind::Farm && !before.contains(&e.id)).map(|e| e.id));
        }
        assert_eq!(farms.len(), FARMS);
        let cmds: Vec<_> = vils.iter().zip(&farms).map(|(&v, &f)| (p, aoe_core::Command::Gather { units: vec![v], target: f })).collect();
        w.step(&cmds);
        for _ in 0..3 * 60 * 30 {
            w.step(&[]);
        }
        let score = Lesson::Farm.score(&w, p, &Track::default()).unwrap();
        println!("food from 5 farms in 3 min: {:.0} (score {score:.2} over the 6-minute lesson)", w.player(p).stats.gathered.food);
        assert!(w.player(p).stats.gathered.food > 50.0);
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

    #[test]
    fn curriculum_start_finish_balances_running_envs() {
        let mut on = [false; N_LESSONS];
        on[Lesson::Berries.index()] = true;
        on[Lesson::Hunt.index()] = true;
        let mut c = Curriculum::new(on, 0.0);
        let mut rng = Rng::new(42);
        for _ in 0..8 {
            c.start_game(&mut rng);
        }
        assert_eq!(c.running[Lesson::Berries.index()], 4);
        assert_eq!(c.running[Lesson::Hunt.index()], 4);
        c.finish_game(Lesson::Berries);
        c.finish_game(Lesson::Berries);
        assert_eq!(c.running[Lesson::Berries.index()], 2);
        let next = c.start_game(&mut rng);
        assert_eq!(next, Lesson::Berries);
        assert_eq!(c.running[Lesson::Berries.index()], 3);
    }
}
