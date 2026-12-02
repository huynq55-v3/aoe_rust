//! `LênĐời2`, scripted and RL teacher/executor (`docs/HIERARCHY_DRAFT.md`).
//!
//! Reads only [`Belief`] (never raw enemy or fogged world state), emits every command
//! through [`Ctx::emit`] (`World::check_command` gate), and implements [`Skill`] with
//! graceful cargo-draining cancellation.
//!
//! Spatial RL (option B):
//! - Unified `berries: Vec<Harvest>` (no hardcoded `berries2`).
//! - Decoupled `wood: Option<Harvest>` (`build = false`; drops at TC or any Storage Pit).
//! - Factored spatial actions `(verb, cell)` on a `16×16` coarse grid (`GRID`), letting RL
//!   choose where and when to build Storage Pits (`BuildBS`) and Granaries (`BuildBG`).

use super::build::{Build, has_spot_for_building};
use super::elephant::{ElephantHunt, Way};
use super::gazelle::{GazelleHunt, HuntWay, herd};
use super::harvest::Harvest;
use super::scout::Scout;
use super::{Belief, Ctx, Skill, Status, drain_cargo};
use aoe_core::{Age, Command, EntityId, FogState, ResourceType, UnitKind, World};
use glam::Vec2;

/// Game farther than this from every meat drop gets a pit of its own in the script.
const FAR: f32 = 20.0;

/// Distance within which an own Granary (or TC) serves a berry cluster.
const BERRY_SERVE_DIST: f32 = 10.0;

/// Woodcutters while going up (Tool Age needs little wood).
const WOOD_N: usize = 4;

/// Villagers on one elephant at most.
/// The lurer and 5 butchers (the user).
const ELEPHANT_MAX: usize = 6;

/// Coarse map grid size (`16×16`) for spatial RL observations and building placement.
pub const GRID: usize = 16;
pub const GRID_CELLS: usize = GRID * GRID;
pub const GRID_C: usize = 10;
pub const GRID_OBS: usize = GRID_C * GRID_CELLS;

/// Scalar observation count appended before the `GRID_C × GRID × GRID` spatial map.
pub const SCALAR_OBS: usize = 42;

pub const N_VERBS: usize = 8;
pub const MASK_LEN: usize = N_VERBS + 2 * GRID_CELLS;

pub const MAX_PITS: usize = 3;
pub const MAX_GRANARIES: usize = 3;
const MIN_BS_SEP: f32 = 5.0;
const MIN_BG_SEP: f32 = 5.0;

/// Decision verb chosen by RL or the script (`envs::age_up`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Verb {
    /// Stays free (or skips building on a build-check step).
    Wait = 0,
    Wood = 1,
    /// Gather from an open/served berry cluster (all clusters share one unified verb).
    Berries = 2,
    /// Join an existing gazelle hunt / start a new herd by a meat drop / butcher elephant meat.
    Gazelle = 3,
    /// Scout unexplored terrain for food and resources.
    Scout = 4,
    /// Build a Storage Pit in spatial grid cell `cell`.
    BuildBS = 5,
    /// Build a Granary in spatial grid cell `cell`.
    BuildBG = 6,
    /// Re-ask after a drop-off: keep the current job.
    Keep = 7,
}

impl Verb {
    pub const ALL: [Verb; N_VERBS] = [
        Verb::Wait,
        Verb::Wood,
        Verb::Berries,
        Verb::Gazelle,
        Verb::Scout,
        Verb::BuildBS,
        Verb::BuildBG,
        Verb::Keep,
    ];

    pub const NAMES: [&'static str; N_VERBS] = [
        "wait",
        "wood",
        "berries",
        "gazelle",
        "scout",
        "build_bs",
        "build_bg",
        "keep",
    ];

    #[inline]
    pub fn is_spatial(self) -> bool {
        matches!(self, Verb::BuildBS | Verb::BuildBG)
    }

    #[inline]
    pub fn from_index(i: usize) -> Self {
        Self::ALL[i]
    }
}

/// Factored action: a high-level verb plus a `GRID×GRID` target cell (when `BuildBS`/`BuildBG`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpatialAction {
    pub verb: usize,
    pub cell: usize,
}

/// World-space center of coarse grid `cell` on a map of size `(mw, mh)`.
#[inline]
pub fn cell_center(mw: usize, mh: usize, cell: usize) -> Vec2 {
    let gx = cell % GRID;
    let gy = cell / GRID;
    Vec2::new(
        (gx as f32 + 0.5) * mw as f32 / GRID as f32,
        (gy as f32 + 0.5) * mh as f32 / GRID as f32,
    )
}

/// Maps world coordinates `p` on an `(mw, mh)` map to a coarse cell index `0..GRID_CELLS`.
#[inline]
pub fn world_to_cell(mw: usize, mh: usize, p: Vec2) -> usize {
    let gx = ((p.x / mw.max(1) as f32) * GRID as f32).floor().clamp(0.0, (GRID - 1) as f32) as usize;
    let gy = ((p.y / mh.max(1) as f32) * GRID as f32).floor().clamp(0.0, (GRID - 1) as f32) as usize;
    gy * GRID + gx
}

/// Search radius in tiles matching one coarse grid cell.
#[inline]
pub fn cell_reach(mw: usize, mh: usize) -> i32 {
    (((mw.max(mh) as f32 / GRID as f32) * 0.5).ceil() as i32 + 1).max(3)
}

#[derive(Clone)]
struct BerryCluster {
    anchor: EntityId,
    bushes: Vec<EntityId>,
    centroid: Vec2,
    served: bool,
}

pub struct AgeUp {
    /// Set while a busy villager is re-asked after a drop-off: its job (`"wood"` / `"berries"`).
    pub ask_job: Option<&'static str>,
    pub target_vils: usize,
    pub hunt_way: HuntWay,
    tc: EntityId,
    home: Vec2,
    /// Active berry harvest groups (`build = false`; unified across any cluster).
    berries: Vec<Harvest>,
    /// Active Storage Pit / Granary placed by RL or script decision.
    bs_build: Option<Build>,
    bg_build: Option<Build>,
    /// After Tool Age: the Bronze Age buildings (if enabled).
    bronze: Option<Build>,
    /// Tick Tool Age was reached; tick the Bronze buildings were done.
    pub tool_at: Option<u64>,
    pub bronze_at: Option<u64>,
    /// Go on after Tool Age to the Bronze Age buildings.
    pub bronze_prep: bool,
    wood: Option<Harvest>,
    elephant: Option<ElephantHunt>,
    /// One per herd being hunted.
    gazelles: Vec<GazelleHunt>,
    /// Gazelles of every herd ever given to a hunt.
    hunted_gz: Vec<EntityId>,
    house: Option<Build>,
    /// Script-only (`!external`) Tool Age building fallback if < 2 qualifying buildings.
    extra: Option<Build>,
    scout: Option<Scout>,
    /// Scouting for food (no bushes or elephants known).
    food_scout: Option<Scout>,
    /// While no bush is known: every free villager looks for one, each in its own sector.
    bush_scouts: Vec<Scout>,
    /// A bush was ever known (the bush search is for the start only).
    bush_found: bool,
    /// Gazelles ever seen (where first seen), and whether an elephant was seen.
    seen_gz: Vec<(EntityId, Vec2)>,
    seen_elephant: bool,
    /// The scout found nothing left unexplored.
    explored_all: bool,
    pub clicked_at: Option<u64>,
    pub log: Vec<String>,
    /// The opening: 0 not yet, 1 scouting for game, 2 done.
    opening: u8,
    /// Commands queued from `apply_action` (flushed through `Ctx::emit` on the next `step`).
    join_cmds: Vec<Command>,
    open_scout: Option<Scout>,
    /// Free villagers / build decisions are left to the caller (`free`, then `apply_action`).
    pub external: bool,
    /// The free villagers of the last tick (with `external`).
    pub free: Vec<EntityId>,
    /// With this chance a free villager gets a random allowed verb (`AGE_RANDOM`).
    pub random: f32,
    rng: crate::rng::Rng,
    cancelling: bool,
    drain_ticks: u32,
}

impl AgeUp {
    pub fn new(belief: &Belief, target_vils: usize) -> Self {
        let tc = belief
            .own_buildings()
            .find(|e| e.kind == UnitKind::TownCenter)
            .expect("TownCenter required in initial Belief");
        Self {
            target_vils,
            hunt_way: HuntWay::Push,
            tc: tc.id,
            home: tc.pos,
            berries: Vec::new(),
            bs_build: None,
            bg_build: None,
            bronze: None,
            tool_at: None,
            ask_job: None,
            bronze_at: None,
            bronze_prep: false,
            wood: None,
            elephant: None,
            gazelles: Vec::new(),
            hunted_gz: Vec::new(),
            house: None,
            extra: None,
            scout: None,
            food_scout: None,
            bush_scouts: Vec::new(),
            bush_found: false,
            seen_gz: Vec::new(),
            seen_elephant: false,
            explored_all: false,
            clicked_at: None,
            log: Vec::new(),
            opening: 0,
            join_cmds: Vec::new(),
            open_scout: None,
            external: false,
            free: Vec::new(),
            random: 0.0,
            rng: crate::rng::Rng::new(0),
            cancelling: false,
            drain_ticks: 0,
        }
    }

    /// The elephant hunt under way, if any.
    pub fn elephant_hunt(&self) -> Option<&ElephantHunt> {
        self.elephant.as_ref()
    }

    /// What a villager is doing, for replays and the live stream.
    pub fn job_of(&self, v: EntityId) -> &'static str {
        if self.berries.iter().any(|h| h.units().contains(&v)) {
            "berries"
        } else if self.wood.as_ref().is_some_and(|h| h.units().contains(&v)) {
            "wood"
        } else if self.elephant.as_ref().is_some_and(|e| e.units().contains(&v)) {
            "elephant"
        } else if [&self.house, &self.bs_build, &self.bg_build, &self.extra, &self.bronze]
            .into_iter()
            .flatten()
            .any(|b| b.vils.contains(&v))
        {
            "build"
        } else if self.gazelles.iter().any(|g| g.hunters().contains(&v)) {
            "gazelle"
        } else if self.scout.as_ref().is_some_and(|s| s.unit == v)
            || self.food_scout.as_ref().is_some_and(|s| s.unit == v)
            || self.bush_scouts.iter().any(|s| s.unit == v)
            || self.open_scout.as_ref().is_some_and(|s| s.unit == v)
        {
            "scout"
        } else {
            "free"
        }
    }

    fn villagers(belief: &Belief) -> Vec<EntityId> {
        belief.own_villagers().map(|e| e.id).collect()
    }

    fn busy(&self) -> Vec<EntityId> {
        let mut b = Vec::new();
        for h in &self.berries {
            b.extend(h.units());
        }
        for bd in [&self.bs_build, &self.bg_build, &self.house, &self.extra, &self.bronze]
            .into_iter()
            .flatten()
        {
            b.extend(&bd.vils);
        }
        if let Some(h) = &self.wood {
            b.extend(h.units());
        }
        if let Some(e) = &self.elephant {
            b.extend(e.units());
        }
        for g in &self.gazelles {
            b.extend(g.hunters());
        }
        if let Some(s) = &self.scout {
            b.push(s.unit);
        }
        for s in &self.bush_scouts {
            b.push(s.unit);
        }
        if let Some(s) = &self.food_scout {
            b.push(s.unit);
        }
        if let Some(s) = &self.open_scout {
            b.push(s.unit);
        }
        b
    }

    /// Wood and berry gatherers (the villagers re-asked after a drop-off).
    pub fn gatherers(&self) -> Vec<EntityId> {
        let mut out: Vec<EntityId> = self.wood.iter().filter(|h| !h.is_cancelling()).flat_map(|h| h.vils.iter().copied()).collect();
        for h in self.berries.iter().filter(|h| !h.is_cancelling()) {
            out.extend(h.vils.iter().copied());
        }
        out
    }

    /// Takes `v` out of its wood/berry group (it just dropped off, so it carries nothing).
    pub fn release_gatherer(&mut self, v: EntityId) {
        self.remove_from_harvests(v);
    }

    /// Mask for re-asking gatherer `v` (job `job`): keep it, or move it to another gather job
    /// or a build; its own job, Wait and Scout are off.
    pub fn reask_mask(&self, w: &World, belief: &Belief, job: &str) -> [bool; MASK_LEN] {
        let mut m = self.full_mask(w, belief, false);
        m[Verb::Wait as usize] = false;
        m[Verb::Scout as usize] = false;
        match job {
            "wood" => m[Verb::Wood as usize] = false,
            "berries" => m[Verb::Berries as usize] = false,
            _ => {}
        }
        m[Verb::Keep as usize] = true;
        m
    }

    fn remove_from_harvests(&mut self, v: EntityId) {
        if let Some(h) = self.wood.as_mut() {
            h.remove(v);
        }
        for h in &mut self.berries {
            h.remove(v);
        }
    }

    /// A gazelle hunt with a free place.
    fn hunt_room(&self, belief: &Belief) -> Option<usize> {
        self.gazelles
            .iter()
            .position(|g| g.hunters().len() < crate::envs::hunt_group::SLOTS && g.has_prey(belief))
    }

    fn hunt_room_any(&self, belief: &Belief) -> Option<usize> {
        self.hunt_room(belief)
    }

    /// A known live gazelle herd within `FAR` of a meat drop (TC or Storage Pit).
    fn herd_any(&self, belief: &Belief) -> Option<EntityId> {
        let drops = self.meat_drops(belief);
        belief
            .live_wildlife(UnitKind::Gazelle)
            .filter(|e| !self.hunted_gz.contains(&e.id))
            .map(|e| (e.id, Self::min_drop_dist(&drops, e.pos)))
            .filter(|&(_, d)| d <= FAR)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|e| e.0)
    }

    /// True if there is a live elephant carcass being eaten or about to be, with < 5 hunters.
    fn elephant_meat(&self, belief: &Belief) -> bool {
        self.elephant
            .as_ref()
            .filter(|h| h.units().len() < ELEPHANT_MAX)
            .and_then(|h| belief.wildlife_by_id(h.el))
            .is_some_and(|e| (e.is_carcass || e.hp <= 0.0) && e.resource_left > 0.0)
    }

    /// The opening's game: the known live gazelle or elephant nearest the TC.
    fn open_game(&self, belief: &Belief) -> Option<EntityId> {
        belief
            .live_wildlife(UnitKind::Gazelle)
            .chain(belief.live_wildlife(UnitKind::Elephant))
            .filter(|e| !self.hunted_gz.contains(&e.id))
            .min_by(|a, b| a.pos.distance(self.home).total_cmp(&b.pos.distance(self.home)))
            .map(|e| e.id)
    }

    /// Picks a villager preferring empty-handed (`carry_amount <= 0.0`) first.
    fn pick_empty_first<'a>(&self, belief: &Belief, cands: impl IntoIterator<Item = EntityId>) -> Option<EntityId> {
        cands
            .into_iter()
            .min_by_key(|&v| belief.own_entity(v).is_some_and(|u| u.carry_amount > 0.0) as u8)
    }

    /// The 5th villager `v` goes for game `g` (to the TC).
    fn open_hunt(&mut self, w: &World, belief: &Belief, v: EntityId, g: EntityId) -> bool {
        let Some(e) = belief.wildlife_by_id(g) else { return false };
        if e.kind == UnitKind::Gazelle {
            let gap = 2.0 * w.stats_for(aoe_core::PlayerId::GAIA).get(UnitKind::Gazelle).los;
            let h = herd(belief, g, gap);
            self.hunted_gz.extend(h.iter().copied());
            self.gazelles.push(GazelleHunt::new(w, belief, &[v], h, self.hunt_way));
            self.note(belief, format!("opening: gazelles to the TC by {v:?}"));
            return true;
        }
        // Only the lurer leaves now; butchers are recruited one by one at matching distance
        // (`recruit_elephant_waiters`), so the woodcutters keep cutting meanwhile.
        let Some(h) = ElephantHunt::new(w, belief, g, &[v], Way::Lure) else {
            return false;
        };
        self.free.retain(|&u| u != v);
        self.elephant = Some(h);
        self.note(belief, format!("opening: elephant lure to the TC by {v:?}"));
        true
    }

    /// Wood still needed for the plan, less the stock (1 Granary + 1 Storage Pit + Houses).
    fn wood_needed(&self, w: &World, belief: &Belief) -> f32 {
        let st = w.stats_for(belief.player);
        let has_granary = belief.own_buildings().any(|e| e.kind == UnitKind::Granary) || self.bg_build.is_some();
        let has_pit = belief.own_buildings().any(|e| e.kind == UnitKind::StoragePit) || self.bs_build.is_some();
        let mut need = 0.0;
        if !has_granary {
            need += st.cost(UnitKind::Granary).wood;
        }
        if !has_pit {
            need += st.cost(UnitKind::StoragePit).wood;
        }
        let cap = belief.pop_cap as usize;
        let house_room = UnitKind::House.pop_bonus() as usize;
        let houses = self.target_vils.saturating_sub(cap).div_ceil(house_room.max(1));
        need += houses as f32 * st.cost(UnitKind::House).wood;
        if self.bronze_prep && self.clicked_at.is_some() {
            for k in self.bronze_plan(belief) {
                need += st.cost(k).wood;
            }
        }
        need - belief.resources_stock.wood
    }

    fn total_berry_vils(&self) -> usize {
        self.berries
            .iter()
            .filter(|h| !h.is_cancelling())
            .map(|h| h.vils.len())
            .sum()
    }

    fn food_group(&self) -> usize {
        self.total_berry_vils()
            + self.gazelles.iter().map(|g| g.hunters().len()).sum::<usize>()
            + self.elephant.as_ref().map_or(0, |e| e.units().len())
    }

    /// All berry-serving drop positions (completed/under-construction Granaries, pending `bg_build`, and TC).
    fn berry_drop_positions(&self, belief: &Belief) -> Vec<Vec2> {
        let mut drops: Vec<Vec2> = belief
            .own_buildings()
            .filter(|e| matches!(e.kind, UnitKind::Granary | UnitKind::TownCenter))
            .map(|e| e.pos)
            .collect();
        if let Some(bg) = &self.bg_build {
            let p = bg
                .tile
                .map_or(bg.near, |tl| Vec2::new(tl.0 as f32 + 1.5, tl.1 as f32 + 1.5));
            drops.push(p);
        }
        drops
    }

    /// Connected berry clusters known in `belief`, sorted nearest to home.
    fn berry_clusters(&self, belief: &Belief) -> Vec<BerryCluster> {
        let bushes: Vec<(EntityId, Vec2)> = belief
            .live_resources(UnitKind::BerryBush)
            .map(|e| (e.id, e.pos))
            .collect();
        if bushes.is_empty() {
            return Vec::new();
        }
        let drops = self.berry_drop_positions(belief);
        let mut seen = vec![false; bushes.len()];
        let mut out = Vec::new();
        for i in 0..bushes.len() {
            if seen[i] {
                continue;
            }
            seen[i] = true;
            let mut stack = vec![i];
            let mut comp = Vec::new();
            while let Some(u) = stack.pop() {
                comp.push(bushes[u]);
                for v in 0..bushes.len() {
                    if !seen[v] && bushes[u].1.distance(bushes[v].1) <= 3.2 {
                        seen[v] = true;
                        stack.push(v);
                    }
                }
            }
            let sum: Vec2 = comp.iter().map(|&(_, p)| p).sum();
            let centroid = sum / comp.len() as f32;
            let anchor = comp
                .iter()
                .min_by(|a, b| a.1.distance(self.home).total_cmp(&b.1.distance(self.home)))
                .unwrap()
                .0;
            let served = drops.iter().any(|&d| {
                d.distance(centroid) <= BERRY_SERVE_DIST
                    || comp.iter().any(|&(_, p)| d.distance(p) <= BERRY_SERVE_DIST)
            });
            let ids = comp.into_iter().map(|(id, _)| id).collect();
            out.push(BerryCluster {
                anchor,
                bushes: ids,
                centroid,
                served,
            });
        }
        out.sort_by(|a, b| a.centroid.distance(self.home).total_cmp(&b.centroid.distance(self.home)));
        out
    }

    fn group_bushes_left(h: &Harvest, belief: &Belief) -> usize {
        h.sources
            .iter()
            .filter(|&&b| belief.resource(b).is_some_and(|b| b.is_live_resource()))
            .count()
    }

    fn group_eff_bushes(h: &Harvest, belief: &Belief) -> usize {
        let left = Self::group_bushes_left(h, belief);
        if h.vils.is_empty() {
            return left;
        }
        // Fog-honest prior while initial gatherers are still walking up to an edge bush.
        let arrived = h.vils.iter().any(|&v| {
            belief.own_entity(v).is_some_and(|u| {
                u.carry_amount > 0.0
                    || h.sources
                        .first()
                        .and_then(|&s| belief.resource(s))
                        .is_some_and(|s| u.pos.distance(s.pos) <= 5.0)
            })
        });
        if arrived { left } else { left.max(6) }
    }

    fn cluster_active(&self, c: &BerryCluster) -> bool {
        self.berries
            .iter()
            .filter(|h| !h.is_cancelling())
            .any(|h| h.sources.iter().any(|id| c.bushes.contains(id)))
    }

    fn group_for_berries(&self, belief: &Belief, v: EntityId) -> Option<usize> {
        let vpos = belief.own_entity(v).map_or(self.home, |u| u.pos);
        self.berries
            .iter()
            .enumerate()
            .filter(|(_, h)| !h.is_cancelling())
            .filter(|(_, h)| h.vils.len() < Self::berry_cap(Self::group_eff_bushes(h, belief)))
            .min_by(|(_, a), (_, b)| {
                let da = a.sources.first().and_then(|&s| belief.resource(s)).map_or(self.home, |s| s.pos).distance(vpos);
                let db = b.sources.first().and_then(|&s| belief.resource(s)).map_or(self.home, |s| s.pos).distance(vpos);
                da.total_cmp(&db)
            })
            .map(|(i, _)| i)
    }

    fn unstarted_berry_cluster(&self, belief: &Belief) -> Option<(EntityId, bool)> {
        let clusters = self.berry_clusters(belief);
        if let Some(c) = clusters.iter().find(|c| c.served && !self.cluster_active(c)) {
            return Some((c.anchor, true));
        }
        let any_served_live = clusters.iter().any(|c| c.served);
        let no_active_berries = self.berries.iter().all(|h| h.is_cancelling());
        if !any_served_live && no_active_berries {
            if let Some(c) = clusters.iter().find(|c| !self.cluster_active(c)) {
                return Some((c.anchor, false));
            }
        }
        None
    }

    fn berry_room(&self, belief: &Belief) -> bool {
        self.berries
            .iter()
            .any(|h| !h.is_cancelling() && h.vils.len() < Self::berry_cap(Self::group_eff_bushes(h, belief)))
            || self.unstarted_berry_cluster(belief).is_some()
    }

    fn total_bushes_left(&self, belief: &Belief) -> usize {
        self.berries
            .iter()
            .filter(|h| !h.is_cancelling())
            .map(|h| Self::group_bushes_left(h, belief))
            .sum()
    }

    /// A known live gazelle whose herd no one hunts yet, within `FAR` of any meat drop.
    fn known_herd(&self, belief: &Belief) -> Option<EntityId> {
        let drops = self.meat_drops(belief);
        let hunted = &self.hunted_gz;
        belief
            .live_wildlife(UnitKind::Gazelle)
            .filter(|e| !hunted.contains(&e.id))
            .map(|e| (e.id, Self::min_drop_dist(&drops, e.pos)))
            .filter(|&(_, d)| d <= FAR)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|e| e.0)
    }

    /// Nearest known live elephant to any meat drop (TC or Storage Pit).
    fn elephant_to_hunt(&self, belief: &Belief) -> Option<EntityId> {
        let drops = self.meat_drops(belief);
        belief
            .live_wildlife(UnitKind::Elephant)
            .map(|e| (e.id, Self::min_drop_dist(&drops, e.pos)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|e| e.0)
    }

    /// Max foragers on a cluster: up to 2 per live bush, capped at 8 (min `left`).
    fn berry_cap(left: usize) -> usize {
        (left * 2).min(8).max(left)
    }

    /// Somewhere food takes another villager.
    fn food_room(&self, belief: &Belief) -> bool {
        self.berry_room(belief)
            || self.hunt_room(belief).is_some()
            || self.known_herd(belief).is_some()
            || self.elephant_meat(belief)
    }

    /// Nearest known bush to home.
    fn known_bush(&self, belief: &Belief) -> Option<EntityId> {
        belief
            .live_resources(UnitKind::BerryBush)
            .min_by(|a, b| a.pos.distance(self.home).total_cmp(&b.pos.distance(self.home)))
            .map(|e| e.id)
    }

    /// Completed own buildings that accept hunted meat (TC, Storage Pits).
    fn meat_drops(&self, belief: &Belief) -> Vec<Vec2> {
        let mut drops: Vec<Vec2> = belief
            .own_buildings()
            .filter(|e| e.is_completed && e.kind.accepts_dropoff(ResourceType::Food, true))
            .map(|e| e.pos)
            .collect();
        if drops.is_empty() {
            drops.push(self.home);
        }
        drops
    }

    fn min_drop_dist(drops: &[Vec2], p: Vec2) -> f32 {
        drops.iter().map(|q| q.distance(p)).fold(f32::INFINITY, f32::min)
    }

    fn drop_dist(&self, belief: &Belief, p: Vec2) -> f32 {
        Self::min_drop_dist(&self.meat_drops(belief), p)
    }

    /// Known live game farther than `FAR` from every meat drop (including pending BS).
    fn far_game(&self, belief: &Belief) -> Option<Vec2> {
        let mut drops = self.meat_drops(belief);
        for e in belief.own_buildings().filter(|e| e.kind == UnitKind::StoragePit) {
            drops.push(e.pos);
        }
        if let Some(b) = &self.bs_build {
            drops.push(b.tile.map_or(b.near, |tl| Vec2::new(tl.0 as f32 + 1.5, tl.1 as f32 + 1.5)));
        }
        belief
            .live_wildlife(UnitKind::Elephant)
            .chain(
                belief
                    .live_wildlife(UnitKind::Gazelle)
                    .filter(|e| !self.hunted_gz.contains(&e.id)),
            )
            .filter(|e| Self::min_drop_dist(&drops, e.pos) > FAR)
            .min_by(|a, b| a.pos.distance(self.home).total_cmp(&b.pos.distance(self.home)))
            .map(|e| e.pos)
    }

    fn known_elephant(&self, belief: &Belief) -> Option<EntityId> {
        belief
            .live_wildlife(UnitKind::Elephant)
            .min_by(|a, b| a.pos.distance(self.home).total_cmp(&b.pos.distance(self.home)))
            .map(|e| e.id)
    }

    fn wood_anchor(&self, w: &World, belief: &Belief) -> Option<EntityId> {
        self.nearest_tree(w, belief)
    }

    /// Script target for the first Storage Pit: near home trees by nearby game (keeping the
    /// selected tree within `16` tiles of home), else the tree nearest a wood drop site.
    fn pit_tree_near_home(&self, w: &World, belief: &Belief) -> Option<EntityId> {
        let game = belief
            .live_wildlife(UnitKind::Gazelle)
            .chain(belief.live_wildlife(UnitKind::Elephant))
            .filter(|e| e.pos.distance(self.home) <= FAR)
            .min_by(|a, b| a.pos.distance(self.home).total_cmp(&b.pos.distance(self.home)))
            .map(|e| e.pos);
        match game {
            Some(g) => self
                .tree_near(w, belief, g)
                .filter(|&t| belief.tree(t).is_some_and(|e| e.pos.distance(self.home) <= 16.0))
                .or_else(|| self.nearest_tree(w, belief)),
            None => self.nearest_tree(w, belief),
        }
    }

    /// The known tree (with a walkable neighbour) nearest `g`.
    fn tree_near(&self, w: &World, belief: &Belief, g: Vec2) -> Option<EntityId> {
        belief
            .live_trees()
            .filter(|e| {
                let (x, y) = (e.pos.x.floor() as i32, e.pos.y.floor() as i32);
                (-1..=1).any(|dy| (-1..=1).any(|dx| (dx, dy) != (0, 0) && w.map.is_walkable(x + dx, y + dy)))
            })
            .min_by(|a, b| a.pos.distance(g).total_cmp(&b.pos.distance(g)))
            .map(|e| e.id)
    }

    fn bronze_plan(&self, belief: &Belief) -> Vec<UnitKind> {
        let has = |k: UnitKind| {
            belief.own_buildings().any(|e| e.kind == k)
                || self.bronze.as_ref().is_some_and(|b| b.kind == k)
        };
        let mut plan = Vec::new();
        if !has(UnitKind::Market) {
            plan.push(UnitKind::Market);
        }
        if !has(UnitKind::Stable) && !has(UnitKind::ArcheryRange) {
            if !has(UnitKind::Barracks) {
                plan.push(UnitKind::Barracks);
            }
            plan.push(UnitKind::Stable);
        }
        plan
    }

    fn bronze_done(&self, belief: &Belief) -> bool {
        belief
            .own_buildings()
            .filter(|e| matches!(e.kind, UnitKind::Market | UnitKind::ArcheryRange | UnitKind::Stable) && e.is_completed)
            .count()
            >= 2
    }

    /// Herds among the gazelles ever seen (gaps of at most twice a gazelle's sight).
    fn herds_seen(&self, w: &World) -> usize {
        let gap = 2.0 * w.stats_for(aoe_core::PlayerId::GAIA).get(UnitKind::Gazelle).los;
        let n = self.seen_gz.len();
        let mut h = vec![usize::MAX; n];
        let mut count = 0;
        for i in 0..n {
            if h[i] != usize::MAX {
                continue;
            }
            h[i] = count;
            let mut stack = vec![i];
            while let Some(a) = stack.pop() {
                for b in 0..n {
                    if h[b] == usize::MAX && self.seen_gz[a].1.distance(self.seen_gz[b].1) <= gap {
                        h[b] = count;
                        stack.push(b);
                    }
                }
            }
            count += 1;
        }
        count
    }

    /// Known tree (with a walkable neighbour) nearest any wood drop site.
    fn nearest_tree(&self, w: &World, belief: &Belief) -> Option<EntityId> {
        let drops: Vec<Vec2> = belief
            .own_buildings()
            .filter(|e| e.kind.accepts_dropoff(ResourceType::Wood, false))
            .map(|e| e.pos)
            .collect();
        let d = |p: Vec2| {
            if drops.is_empty() {
                p.distance(self.home)
            } else {
                drops.iter().map(|q| q.distance(p)).fold(f32::INFINITY, f32::min)
            }
        };
        belief
            .live_trees()
            .filter(|e| {
                let (x, y) = (e.pos.x.floor() as i32, e.pos.y.floor() as i32);
                (-1..=1).any(|dy| (-1..=1).any(|dx| (dx, dy) != (0, 0) && w.map.is_walkable(x + dx, y + dy)))
            })
            .min_by(|a, b| d(a.pos).total_cmp(&d(b.pos)))
            .map(|e| e.id)
    }

    /// Seeds the random verb choice (`random`).
    pub fn seed(&mut self, s: u64) {
        self.rng = crate::rng::Rng::new(s);
    }

    /// Wood still needed for the plan, public (for scripts / observations).
    pub fn wood_still_needed(&self, w: &World, belief: &Belief) -> f32 {
        self.wood_needed(w, belief)
    }

    fn has_builder_candidate(&self, belief: &Belief, has_free: bool) -> bool {
        if has_free {
            return true;
        }
        self.wood
            .as_ref()
            .filter(|h| !h.is_cancelling())
            .into_iter()
            .chain(self.berries.iter().filter(|h| !h.is_cancelling()))
            .flat_map(|h| h.vils.iter().copied())
            .any(|v| belief.own_entity(v).is_some_and(|e| e.is_alive()))
    }

    fn pick_builder(&self, belief: &Belief, target: Vec2, v_free: Option<EntityId>) -> Option<EntityId> {
        if let Some(v) = v_free
            && belief.own_entity(v).is_some_and(|e| e.is_alive())
        {
            return Some(v);
        }
        let mut cands: Vec<EntityId> = self.free.clone();
        if let Some(wd) = self.wood.as_ref().filter(|h| !h.is_cancelling()) {
            cands.extend(wd.vils.iter().copied());
        }
        for bh in self.berries.iter().filter(|h| !h.is_cancelling()) {
            cands.extend(bh.vils.iter().copied());
        }
        cands.sort();
        cands.dedup();
        cands.into_iter().min_by(|&a, &b| {
            let score = |v: EntityId| {
                belief.own_entity(v).filter(|u| u.is_alive()).map_or(f32::INFINITY, |u| {
                    u.pos.distance(target) + if u.carry_amount > 0.0 { 2.0 } else { 0.0 }
                })
            };
            score(a).total_cmp(&score(b))
        })
    }

    /// Wood reserved for already-queued `Build` skills whose foundation is not placed yet (`tile.is_none()`).
    pub fn unpaid_build_wood(&self, w: &World, belief: &Belief) -> f32 {
        [&self.house, &self.bs_build, &self.bg_build, &self.extra, &self.bronze]
            .into_iter()
            .flatten()
            .filter(|b| b.tile.is_none())
            .map(|b| w.unit_cost(belief.player, b.kind).wood)
            .sum()
    }

    /// Stock wood minus pending unplaced building reservations.
    pub fn available_wood(&self, w: &World, belief: &Belief) -> f32 {
        (belief.resources_stock.wood - self.unpaid_build_wood(w, belief)).max(0.0)
    }

    /// Valid coarse-grid cells `[0..GRID_CELLS]` where `kind` (`StoragePit` or `Granary`) can be built.
    pub fn cell_build_mask(&self, w: &World, belief: &Belief, kind: UnitKind) -> [bool; GRID_CELLS] {
        let mut mask = [false; GRID_CELLS];
        match kind {
            UnitKind::StoragePit => {
                if self.bs_build.is_some()
                    || belief.own_buildings().filter(|e| e.kind == UnitKind::StoragePit).count() >= MAX_PITS
                {
                    return mask;
                }
            }
            UnitKind::Granary => {
                if self.bg_build.is_some()
                    || belief.own_buildings().filter(|e| e.kind == UnitKind::Granary).count() >= MAX_GRANARIES
                {
                    return mask;
                }
            }
            _ => return mask,
        }
        let cost = w.unit_cost(belief.player, kind);
        if !belief.resources_stock.can_afford(cost) || self.available_wood(w, belief) < cost.wood {
            return mask;
        }
        let excl: Vec<Vec2> = match kind {
            UnitKind::StoragePit => belief
                .own_buildings()
                .filter(|e| matches!(e.kind, UnitKind::TownCenter | UnitKind::StoragePit))
                .map(|e| e.pos)
                .collect(),
            UnitKind::Granary => belief
                .own_buildings()
                .filter(|e| e.kind == UnitKind::Granary)
                .map(|e| e.pos)
                .collect(),
            _ => Vec::new(),
        };
        let min_sep = if kind == UnitKind::StoragePit { MIN_BS_SEP } else { MIN_BG_SEP };
        let (mw, mh) = (belief.width, belief.height);
        let reach = cell_reach(mw, mh);
        for gy in 0..GRID {
            let y0 = (gy * mh) / GRID;
            let y1 = ((gy + 1) * mh) / GRID;
            for gx in 0..GRID {
                let x0 = (gx * mw) / GRID;
                let x1 = ((gx + 1) * mw) / GRID;
                let any_exp = (y0..y1).any(|y| {
                    let row = y * mw;
                    (x0..x1).any(|x| belief.fog[row + x] != FogState::Unexplored)
                });
                if !any_exp {
                    continue;
                }
                let c = gy * GRID + gx;
                let center = cell_center(mw, mh, c);
                if excl.iter().any(|&p| p.distance(center) <= min_sep) {
                    continue;
                }
                if has_spot_for_building(w, belief, kind, center, reach) {
                    mask[c] = true;
                }
            }
        }
        mask
    }

    /// Fast O(1) check for the 5 non-build verbs `[Wait, Wood, Berries, Gazelle, Scout]`.
    fn gather_options(&self, w: &World, belief: &Belief) -> [bool; 5] {
        let mut out = [false; 5];
        let wood_active = self.wood.as_ref().is_some_and(|h| !h.is_cancelling());
        let can_wood = wood_active || (self.wood.is_none() && self.nearest_tree(w, belief).is_some());
        let wood_n = if wood_active {
            self.wood.as_ref().map_or(0, |h| h.vils.len())
        } else {
            0
        };
        let can_berries = self.berry_room(belief);
        let can_gazelle = self.hunt_room_any(belief).is_some()
            || self.herd_any(belief).is_some()
            || self.elephant_meat(belief);
        let food = can_berries || can_gazelle;
        out[Verb::Berries as usize] = can_berries;
        out[Verb::Gazelle as usize] = can_gazelle;
        out[Verb::Wood as usize] = can_wood && (wood_n < WOOD_N || !food);
        out[Verb::Scout as usize] = !self.explored_all
            && self.food_scout.is_none()
            && (self.scout.is_none() || (!food && wood_n >= WOOD_N + 1));
        out[Verb::Wait as usize] = !out[1..5].iter().any(|&b| b);
        out
    }

    fn script_wants_build(&self, w: &World, belief: &Belief, has_free: bool) -> (bool, bool) {
        if !self.has_builder_candidate(belief, has_free) {
            return (false, false);
        }
        let extra_bg = self.extra.as_ref().is_some_and(|b| b.kind == UnitKind::Granary);
        let extra_bs = self.extra.as_ref().is_some_and(|b| b.kind == UnitKind::StoragePit);
        let bg_done_or_queued = belief.own_buildings().filter(|e| e.kind == UnitKind::Granary).count();
        let has_granary = bg_done_or_queued > 0 || self.bg_build.is_some() || extra_bg;
        let avail = self.available_wood(w, belief);
        let want_bg = !has_granary
            && bg_done_or_queued < MAX_GRANARIES
            && (self.known_bush(belief).is_some() || self.explored_all)
            && avail >= w.unit_cost(belief.player, UnitKind::Granary).wood;

        let bs_existing = belief.own_buildings().filter(|e| e.kind == UnitKind::StoragePit).count();
        let pits = bs_existing + usize::from(self.bs_build.is_some() || extra_bs);
        let want_bs = if bs_existing < MAX_PITS
            && self.bs_build.is_none()
            && ((pits == 0) || (pits == 1 && self.far_game(belief).is_some()))
        {
            let granary_wood = if has_granary { 0.0 } else { w.unit_cost(belief.player, UnitKind::Granary).wood };
            let pit_wood = w.unit_cost(belief.player, UnitKind::StoragePit).wood;
            let st_table = w.stats_for(belief.player);
            let queued = belief.own_entity(self.tc).map_or(0, |t| t.train_queue_len);
            let room = belief.pop_cap.saturating_sub(belief.pop) as usize;
            let lead = (st_table.get(UnitKind::House).build_time_sec / st_table.get(UnitKind::Villager).train_time_sec.max(1.0)).ceil() as usize + 1;
            let n_vils = belief.own_villagers().count();
            let house_reserve = if self.house.is_none() && room <= lead.max(queued) + 1 && (n_vils + queued) < self.target_vils {
                w.unit_cost(belief.player, UnitKind::House).wood
            } else {
                0.0
            };
            avail >= pit_wood + granary_wood + house_reserve
        } else {
            false
        };
        (want_bs, want_bg)
    }

    /// Full flattened action mask: `[verb_mask (N_VERBS), bs_cells (256), bg_cells (256)]`.
    pub fn full_mask(&self, w: &World, belief: &Belief, build_only: bool) -> [bool; MASK_LEN] {
        let mut out = [false; MASK_LEN];
        let bs_mask = self.cell_build_mask(w, belief, UnitKind::StoragePit);
        let bg_mask = self.cell_build_mask(w, belief, UnitKind::Granary);
        let can_bs = bs_mask.iter().any(|&b| b) && self.has_builder_candidate(belief, !build_only);
        let can_bg = bg_mask.iter().any(|&b| b) && self.has_builder_candidate(belief, !build_only);
        if build_only {
            out[Verb::Wait as usize] = true;
            out[Verb::BuildBS as usize] = can_bs;
            out[Verb::BuildBG as usize] = can_bg;
        } else {
            let g = self.gather_options(w, belief);
            out[..5].copy_from_slice(&g);
            out[Verb::BuildBS as usize] = can_bs;
            out[Verb::BuildBG as usize] = can_bg;
            out[Verb::Wait as usize] = !out[1..N_VERBS].iter().any(|&b| b);
        }
        out[N_VERBS..N_VERBS + GRID_CELLS].copy_from_slice(&bs_mask);
        out[N_VERBS + GRID_CELLS..MASK_LEN].copy_from_slice(&bg_mask);
        out
    }

    fn nearest_valid_cell(mw: usize, mh: usize, cell_mask: &[bool], target: Vec2) -> Option<usize> {
        cell_mask
            .iter()
            .enumerate()
            .filter(|(_, ok)| **ok)
            .map(|(c, _)| (c, cell_center(mw, mh, c).distance(target)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(c, _)| c)
    }

    /// Script's choice for the 5 non-build verbs on a free villager `v`.
    fn script_gather_verb(&self, w: &World, belief: &Belief, v: EntityId, need_wood: bool, opts: &[bool]) -> (Verb, &'static str) {
        let v_healthy = belief.own_entity(v).is_some_and(|u| u.hp > 18.0);
        let wood_active = self.wood.as_ref().is_some_and(|h| !h.is_cancelling());
        let can_wood = wood_active || (self.wood.is_none() && self.nearest_tree(w, belief).is_some());
        let wood_n = if wood_active {
            self.wood.as_ref().map_or(0, |h| h.vils.len())
        } else {
            0
        };
        let room_berries = self
            .berries
            .iter()
            .any(|h| !h.is_cancelling() && h.vils.len() < Self::group_eff_bushes(h, belief));
        let new_berries = self.unstarted_berry_cluster(belief).is_some();
        let berries_first = room_berries || new_berries || (self.berries.is_empty() && !self.explored_all);
        if !berries_first && need_wood && can_wood && wood_n < WOOD_N && opts[Verb::Wood as usize] {
            return (Verb::Wood, "");
        }
        if !room_berries && !new_berries && (self.hunt_room(belief).is_some() || self.known_herd(belief).is_some()) {
            return (Verb::Gazelle, "");
        }
        if room_berries && opts[Verb::Berries as usize] {
            return (Verb::Berries, "");
        }
        if new_berries && opts[Verb::Berries as usize] {
            return (Verb::Berries, "");
        }
        if opts[Verb::Gazelle as usize] {
            return (Verb::Gazelle, "");
        }
        if opts[Verb::Berries as usize] {
            return (Verb::Berries, "");
        }
        if opts[Verb::Scout as usize] && v_healthy && !self.food_room(belief) && self.elephant_to_hunt(belief).is_none() {
            return (Verb::Scout, "");
        }
        if can_wood && !berries_first && wood_n < WOOD_N && opts[Verb::Wood as usize] {
            return (Verb::Wood, " (no food place)");
        }
        if opts[Verb::Wood as usize] && !berries_first {
            return (Verb::Wood, " (no food place, past 4)");
        }
        if opts[Verb::Scout as usize] && v_healthy && self.elephant_to_hunt(belief).is_none() {
            return (Verb::Scout, "");
        }
        if opts[Verb::Wood as usize] {
            return (Verb::Wood, " (fallback)");
        }
        if opts[Verb::Scout as usize] && v_healthy {
            return (Verb::Scout, "");
        }
        (Verb::Wait, "")
    }

    /// Teacher/script decision matching [`full_mask`]: chooses BS/BG when planned (Granary #1 by
    /// home bushes, Storage Pit #1 by home wood/game, optional Pit #2 by far game — never auto BG #2).
    pub fn script_action(&self, w: &World, belief: &Belief, v_opt: Option<EntityId>, mask: &[bool]) -> SpatialAction {
        let (mw, mh) = (belief.width, belief.height);
        let extra_bg = self.extra.as_ref().is_some_and(|b| b.kind == UnitKind::Granary);
        let extra_bs = self.extra.as_ref().is_some_and(|b| b.kind == UnitKind::StoragePit);
        let has_granary = belief.own_buildings().any(|e| e.kind == UnitKind::Granary) || self.bg_build.is_some() || extra_bg;
        if !has_granary && mask[Verb::BuildBG as usize] {
            let target = self
                .known_bush(belief)
                .and_then(|b| belief.resource(b))
                .map(|b| b.pos)
                .or_else(|| self.explored_all.then_some(self.home));
            if let Some(pos) = target
                && let Some(cell) = Self::nearest_valid_cell(mw, mh, &mask[N_VERBS + GRID_CELLS..MASK_LEN], pos)
            {
                return SpatialAction { verb: Verb::BuildBG as usize, cell };
            }
        }
        let pits = belief.own_buildings().filter(|e| e.kind == UnitKind::StoragePit).count()
            + usize::from(self.bs_build.is_some() || extra_bs);
        if mask[Verb::BuildBS as usize] {
            let granary_wood = if has_granary { 0.0 } else { w.unit_cost(belief.player, UnitKind::Granary).wood };
            let pit_wood = w.unit_cost(belief.player, UnitKind::StoragePit).wood;
            let st_table = w.stats_for(belief.player);
            let queued = belief.own_entity(self.tc).map_or(0, |t| t.train_queue_len);
            let room = belief.pop_cap.saturating_sub(belief.pop) as usize;
            let lead = (st_table.get(UnitKind::House).build_time_sec / st_table.get(UnitKind::Villager).train_time_sec.max(1.0)).ceil() as usize + 1;
            let n_vils = belief.own_villagers().count();
            let house_reserve = if self.house.is_none() && room <= lead.max(queued) + 1 && (n_vils + queued) < self.target_vils {
                w.unit_cost(belief.player, UnitKind::House).wood
            } else {
                0.0
            };
            let afford_bs = self.available_wood(w, belief) >= pit_wood + granary_wood + house_reserve;
            if pits == 0 && afford_bs {
                let target = self
                    .pit_tree_near_home(w, belief)
                    .and_then(|t| belief.tree(t))
                    .map_or(self.home, |t| t.pos);
                if let Some(cell) = Self::nearest_valid_cell(mw, mh, &mask[N_VERBS..N_VERBS + GRID_CELLS], target) {
                    return SpatialAction { verb: Verb::BuildBS as usize, cell };
                }
            } else if pits == 1
                && afford_bs
                && let Some(g) = self.far_game(belief)
            {
                let tp = self
                    .tree_near(w, belief, g)
                    .and_then(|t| belief.tree(t))
                    .map_or(g, |t| t.pos);
                let target = (tp + g) * 0.5;
                if let Some(cell) = Self::nearest_valid_cell(mw, mh, &mask[N_VERBS..N_VERBS + GRID_CELLS], target) {
                    return SpatialAction { verb: Verb::BuildBS as usize, cell };
                }
            }
        }
        if let Some(v) = v_opt {
            let need_wood = self.wood_needed(w, belief) > 0.0;
            let (verb, _) = self.script_gather_verb(w, belief, v, need_wood, &mask[..N_VERBS]);
            return SpatialAction { verb: verb as usize, cell: 0 };
        }
        SpatialAction { verb: Verb::Wait as usize, cell: 0 }
    }

    /// Executes `act` (for free villager `v`, or stealing a builder when `v` is `None` on a build verb).
    pub fn apply_action(&mut self, w: &World, belief: &Belief, v: Option<EntityId>, act: SpatialAction, why: &str) {
        let verb = Verb::from_index(act.verb);
        match verb {
            Verb::Wait | Verb::Keep => {}
            Verb::Wood => {
                let Some(v) = v else { return };
                match self.wood.as_mut() {
                    Some(h) if !h.is_cancelling() => h.add(v),
                    None => {
                        if let Some(t) = self.wood_anchor(w, belief) {
                            self.wood = Some(Harvest::new(belief, &[v], t, false, None));
                            self.note(belief, format!("wood by {v:?}{why}"));
                        }
                    }
                    _ => {}
                }
            }
            Verb::Gazelle => {
                let Some(v) = v else { return };
                if let Some(i) = self
                    .hunt_room(belief)
                    .or(self.known_herd(belief).is_none().then(|| self.hunt_room_any(belief)).flatten())
                {
                    self.gazelles[i].join(belief, v);
                } else if let Some(first) = self.known_herd(belief).or(self.herd_any(belief)) {
                    let gap = 2.0 * w.stats_for(aoe_core::PlayerId::GAIA).get(UnitKind::Gazelle).los;
                    let h = herd(belief, first, gap);
                    self.hunted_gz.extend(h.iter().copied());
                    self.gazelles.push(GazelleHunt::new(w, belief, &[v], h, self.hunt_way));
                    self.note(belief, format!("gazelles by {v:?}"));
                } else if self.elephant_meat(belief)
                    && let Some(h) = self.elephant.as_mut()
                {
                    h.add_waiter_passive(v);
                    let el = h.el;
                    if let Some(o) = belief.wildlife_by_id(el) {
                        if o.visible_now {
                            self.join_cmds.push(Command::Gather { units: vec![v], target: el });
                        } else {
                            self.join_cmds.push(Command::Move { units: vec![v], target: o.pos });
                        }
                    }
                }
            }
            Verb::Berries => {
                let Some(v) = v else { return };
                if let Some(i) = self.group_for_berries(belief, v) {
                    self.berries[i].add(v);
                } else if let Some((b, _served)) = self.unstarted_berry_cluster(belief) {
                    self.berries.push(Harvest::new(belief, &[v], b, false, None));
                    self.note(belief, format!("berries cluster by {v:?}"));
                } else if let Some(b) = self.known_bush(belief) {
                    if let Some(h) = self.berries.first_mut().filter(|h| !h.is_cancelling()) {
                        h.add(v);
                    } else {
                        self.berries.push(Harvest::new(belief, &[v], b, false, None));
                        self.note(belief, format!("berries by {v:?}"));
                    }
                }
            }
            Verb::Scout => {
                let Some(v) = v else { return };
                let mut sc = Scout::new(v, self.home);
                if let Some(main) = &self.scout
                    && let Some(mu) = belief.own_entity(main.unit)
                {
                    sc.set_sector((self.home.y - mu.pos.y).atan2(self.home.x - mu.pos.x), std::f32::consts::FRAC_PI_2);
                }
                self.food_scout = Some(sc);
                self.note(belief, format!("food scout {v:?}"));
            }
            Verb::BuildBS | Verb::BuildBG => {
                let is_bs = verb == Verb::BuildBS;
                let slot = if is_bs { &mut self.bs_build } else { &mut self.bg_build };
                if slot.is_some() {
                    return;
                }
                let kind = if is_bs { UnitKind::StoragePit } else { UnitKind::Granary };
                let target = cell_center(belief.width, belief.height, act.cell);
                let Some(b) = self.pick_builder(belief, target, v) else { return };
                self.free.retain(|&u| u != b);
                self.remove_from_harvests(b);
                let reach = cell_reach(belief.width, belief.height);
                let build = Build::new_at(&[b], kind, target, reach);
                if is_bs {
                    self.bs_build = Some(build);
                    self.note(belief, format!("BS at ({:.0},{:.0}) by {b:?}{why}", target.x, target.y));
                } else {
                    self.bg_build = Some(build);
                    self.note(belief, format!("BG at ({:.0},{:.0}) by {b:?}{why}", target.x, target.y));
                }
            }
        }
    }

    /// Writes `SCALAR_OBS` scalar floats into `out[..SCALAR_OBS]` (all fog-honest via `Belief`).
    pub fn write_scalars(&self, w: &World, belief: &Belief, build_only: bool, out: &mut [f32]) {
        debug_assert_eq!(out.len(), SCALAR_OBS);
        let n = self.target_vils.max(1) as f32;
        let vils = Self::villagers(belief);
        let mut f = Vec::with_capacity(SCALAR_OBS);
        f.push(belief.tick as f32 / aoe_core::types::TICK_RATE / 900.0);
        f.push(belief.resources_stock.food / 500.0);
        f.push(belief.resources_stock.wood / 300.0);
        f.push(vils.len() as f32 / n);
        f.push(n / 30.0);
        f.push(belief.pop_cap.saturating_sub(belief.pop) as f32 / 10.0);
        f.push(belief.own_entity(self.tc).map_or(0, |t| t.train_queue_len) as f32);
        for job in ["berries", "wood", "elephant", "build", "gazelle", "scout", "free"] {
            f.push(vils.iter().filter(|&&v| self.job_of(v) == job).count() as f32 / n);
        }
        let clusters = self.berry_clusters(belief);
        let served_left: usize = clusters.iter().filter(|c| c.served).map(|c| c.bushes.len()).sum();
        let unserved_left: usize = clusters.iter().filter(|c| !c.served).map(|c| c.bushes.len()).sum();
        f.push(served_left as f32 / 8.0);
        f.push(unserved_left as f32 / 8.0);
        f.push(self.berries.iter().filter(|h| !h.is_cancelling()).count() as f32 / 3.0);

        let bg_total = belief.own_buildings().filter(|e| e.kind == UnitKind::Granary).count();
        let bg_done = belief.own_buildings().any(|e| e.kind == UnitKind::Granary && e.is_completed);
        let bs_total = belief.own_buildings().filter(|e| e.kind == UnitKind::StoragePit).count();
        let bs_done = belief.own_buildings().any(|e| e.kind == UnitKind::StoragePit && e.is_completed);
        f.push((bg_total > 0 || self.bg_build.is_some()) as u8 as f32);
        f.push(bg_done as u8 as f32);
        f.push((bs_total > 0 || self.bs_build.is_some()) as u8 as f32);
        f.push(bs_done as u8 as f32);
        f.push(bg_total as f32 / MAX_GRANARIES as f32);
        f.push(bs_total as f32 / MAX_PITS as f32);

        f.push(self.clicked_at.is_some() as u8 as f32);
        let herd_dist = self
            .known_herd(belief)
            .and_then(|g| belief.wildlife_by_id(g))
            .map(|g| self.drop_dist(belief, g.pos))
            .filter(|d| d.is_finite());
        f.push(herd_dist.is_some() as u8 as f32);
        f.push(herd_dist.map_or(1.0, |d| (d / FAR).min(4.0)));
        f.push(
            self.gazelles
                .iter()
                .filter(|g| g.has_prey(belief))
                .map(|g| crate::envs::hunt_group::SLOTS.saturating_sub(g.hunters().len()))
                .sum::<usize>() as f32
                / 4.0,
        );
        let el_dist = self
            .known_elephant(belief)
            .and_then(|e| belief.wildlife_by_id(e))
            .map(|e| self.drop_dist(belief, e.pos))
            .filter(|d| d.is_finite());
        f.push(el_dist.is_some() as u8 as f32);
        f.push(el_dist.map_or(1.0, |d| (d / FAR).min(4.0)));
        f.push(self.explored_all as u8 as f32);
        f.push(self.herds_seen(w) as f32 / 2.0);

        let wn = self.wood_needed(w, belief);
        f.push(wn / 300.0);
        f.push((500.0 - belief.resources_stock.food) / 500.0);
        f.push(self.far_game(belief).is_some() as u8 as f32);
        f.push(belief.gathered.food / 3000.0);
        f.push(belief.gathered.wood / 3000.0);

        let qual_count = [UnitKind::Granary, UnitKind::StoragePit, UnitKind::Barracks]
            .into_iter()
            .filter(|&k| belief.own_buildings().any(|e| e.kind == k && e.is_completed))
            .count();
        f.push(build_only as u8 as f32);
        f.push(self.ask_job.is_some() as u8 as f32);
        f.push((self.ask_job == Some("wood")) as u8 as f32);
        f.push((self.ask_job == Some("berries")) as u8 as f32);
        f.push((belief.resources_stock.wood >= 120.0) as u8 as f32);
        f.push((qual_count >= 2) as u8 as f32);

        debug_assert_eq!(f.len(), SCALAR_OBS);
        out.copy_from_slice(&f);
    }

    /// Writes `GRID_OBS` (`10 × 16 × 16`, CHW) fog-honest spatial channels into `out`.
    pub fn write_grid(&self, belief: &Belief, out: &mut [f32]) {
        debug_assert_eq!(out.len(), GRID_OBS);
        out.fill(0.0);
        let (mw, mh) = (belief.width, belief.height);
        let mut cell_tiles = [0u16; GRID_CELLS];
        for y in 0..mh {
            let gy = (y * GRID / mh.max(1)).min(GRID - 1);
            let row = y * mw;
            for x in 0..mw {
                let gx = (x * GRID / mw.max(1)).min(GRID - 1);
                let c = gy * GRID + gx;
                cell_tiles[c] += 1;
                if belief.fog[row + x] != FogState::Unexplored {
                    out[c] += 1.0;
                }
            }
        }
        for c in 0..GRID_CELLS {
            if cell_tiles[c] > 0 {
                out[c] /= cell_tiles[c] as f32;
            }
        }

        let add = |out: &mut [f32], ch: usize, p: Vec2, w: f32| {
            let c = world_to_cell(mw, mh, p);
            out[ch * GRID_CELLS + c] += w;
        };
        for t in belief.live_trees() {
            add(out, 1, t.pos, 1.0 / 12.0);
        }
        for b in belief.live_resources(UnitKind::BerryBush) {
            add(out, 2, b.pos, 1.0 / 6.0);
        }
        for w in belief.wildlife() {
            let alive_or_meat = w.is_live_wildlife() || ((w.is_carcass || w.hp <= 0.0) && w.resource_left > 0.0);
            if !alive_or_meat {
                continue;
            }
            match w.kind {
                UnitKind::Gazelle => add(out, 3, w.pos, 1.0 / 4.0),
                UnitKind::Elephant => add(out, 4, w.pos, 1.0 / 2.0),
                _ => {}
            }
        }
        for m in belief
            .live_resources(UnitKind::GoldMine)
            .chain(belief.live_resources(UnitKind::StoneMine))
        {
            add(out, 5, m.pos, 1.0 / 4.0);
        }
        add(out, 6, self.home, 1.0);
        for b in belief.own_buildings() {
            match b.kind {
                UnitKind::StoragePit => add(out, 7, b.pos, 1.0),
                UnitKind::Granary => add(out, 8, b.pos, 1.0),
                _ => {}
            }
        }
        if let Some(bs) = &self.bs_build {
            let p = bs.tile.map_or(bs.near, |tl| Vec2::new(tl.0 as f32 + 1.5, tl.1 as f32 + 1.5));
            add(out, 7, p, 1.0);
        }
        if let Some(bg) = &self.bg_build {
            let p = bg.tile.map_or(bg.near, |tl| Vec2::new(tl.0 as f32 + 1.5, tl.1 as f32 + 1.5));
            add(out, 8, p, 1.0);
        }
        for v in belief.own_villagers() {
            add(out, 9, v.pos, 1.0 / 6.0);
        }
        for v in &mut out[GRID_CELLS..] {
            if *v > 1.0 {
                *v = 1.0;
            }
        }
    }

    /// Writes full observation (`SCALAR_OBS + GRID_OBS`) into `out`.
    pub fn write_obs(&self, w: &World, belief: &Belief, build_only: bool, out: &mut [f32]) {
        debug_assert_eq!(out.len(), SCALAR_OBS + GRID_OBS);
        self.write_scalars(w, belief, build_only, &mut out[..SCALAR_OBS]);
        self.write_grid(belief, &mut out[SCALAR_OBS..SCALAR_OBS + GRID_OBS]);
    }

    fn note(&mut self, belief: &Belief, s: String) {
        self.log.push(format!("{:.0}s {s}", belief.tick as f32 / aoe_core::types::TICK_RATE));
    }

    /// Ticks running harvest/hunt/build/scout children that must advance every frame.
    fn tick_harvests(&mut self, ctx: &mut Ctx, belief: &Belief) {
        if let Some(h) = self.wood.as_mut()
            && h.step(ctx, belief) != Status::Running
        {
            self.wood = None;
            self.note(belief, "wood done".into());
        }
        let mut brs = std::mem::take(&mut self.berries);
        let mut any_done = false;
        brs.retain_mut(|h| {
            let keep = h.step(ctx, belief) == Status::Running;
            if !keep {
                any_done = true;
            }
            keep
        });
        self.berries = brs;
        if any_done {
            self.note(belief, "berries done".into());
        }
        if let Some(e) = self.elephant.as_mut()
            && e.step(ctx, belief) != Status::Running
        {
            self.elephant = None;
        }
    }

    fn step_drop_builds(&mut self, ctx: &mut Ctx, belief: &Belief) {
        if let Some(b) = self.bg_build.as_mut() {
            match b.step(ctx, belief) {
                Status::Running => {}
                st => {
                    self.note(belief, format!("BG {st:?}"));
                    self.bg_build = None;
                }
            }
        }
        if let Some(b) = self.bs_build.as_mut() {
            match b.step(ctx, belief) {
                Status::Running => {}
                st => {
                    self.note(belief, format!("BS {st:?}"));
                    self.bs_build = None;
                }
            }
        }
    }

    /// Elephant butchers: the villagers nearest `wait_at` (up to `ELEPHANT_MAX` with the lurer)
    /// keep working, and each leaves its job only once the elephant's remaining way to `wait_at`
    /// is no longer than its own.
    fn recruit_elephant_waiters(&mut self, ctx: &mut Ctx, belief: &Belief) {
        let Some(h) = self.elephant.as_ref() else { return };
        if !h.needs_waiters(belief) {
            return;
        }
        let target = if h.lurer_alive(belief) { ELEPHANT_MAX - 1 } else { ELEPHANT_MAX };
        let need = target.saturating_sub(h.alive_waiter_count(belief));
        if need == 0 {
            return;
        }
        let rem = h.remaining_dist(belief);
        let wait_at = h.wait_at;
        let already = h.units();
        let team = h.team.clone();
        let busy = self.busy();
        let mut cands: Vec<EntityId> = self.free.iter().copied().filter(|v| !busy.contains(v)).collect();
        for hv in self.wood.iter().chain(self.berries.iter()) {
            if hv.is_cancelling() || !hv.gathering() {
                continue;
            }
            cands.extend(hv.vils.iter().copied());
        }
        cands.sort();
        cands.dedup();
        let key = |v: &EntityId| {
            belief.own_entity(*v).filter(|u| u.is_alive()).map_or(f32::INFINITY, |u| {
                u.pos.distance(wait_at) + if u.carry_amount > 0.0 { 1.0 } else { 0.0 }
            })
        };
        cands.retain(|v| !already.contains(v) && key(v).is_finite());
        cands.sort_by(|a, b| key(a).total_cmp(&key(b)));
        // The team picked at the start (still on a gather job); a lost one is replaced by the
        // nearest other.
        let mut team: Vec<EntityId> = team.into_iter().filter(|v| cands.contains(v)).collect();
        for &v in &cands {
            if team.len() >= need {
                break;
            }
            if !team.contains(&v) {
                team.push(v);
            }
        }
        team.truncate(need);
        team.sort_by(|a, b| key(a).total_cmp(&key(b)));
        if let Some(h) = self.elephant.as_mut() {
            h.team = team.clone();
        }
        let cands = team;
        // Each picked butcher should come in ~`BUTCHER_LEAD` tiles before the elephant (the
        // user). On time: the elephant's way left is within its way + LEAD, but not past it.
        // A farther one already due goes now, while the nearer ones keep working until their
        // turn; one that cannot make it any more goes only if too few nearer ones are left.
        let lead = super::elephant::BUTCHER_LEAD;
        let mut go: Vec<EntityId> = cands.iter().copied().filter(|v| rem <= key(v) + lead && key(v) <= rem + 0.5).take(need).collect();
        let later = cands.iter().filter(|v| key(v) + lead < rem).count();
        let short = need.saturating_sub(go.len() + later);
        go.extend(cands.iter().copied().filter(|v| key(v) > rem + 0.5).take(short));
        for v in go {
            self.free.retain(|&u| u != v);
            self.remove_from_harvests(v);
            if let Some(h) = self.elephant.as_mut()
                && h.add_waiter(ctx, belief, v)
            {
                self.note(belief, format!("elephant butcher {v:?} called (elephant {rem:.1} tiles out)"));
            }
        }
    }

    /// Withdraws up to `max_take` excess gatherers: empty-handed immediately, carrying via `release`.
    fn shed_excess(h: &mut Harvest, belief: &Belief, count: usize, ctx: &mut Ctx) {
        let mut empty = Vec::new();
        let mut carrying = Vec::new();
        for &v in &h.vils {
            if let Some(u) = belief.own_entity(v) {
                if u.carry_amount <= 0.0 {
                    empty.push(v);
                } else {
                    carrying.push(v);
                }
            }
        }
        let take_empty: Vec<EntityId> = empty.into_iter().take(count).collect();
        let rem = count.saturating_sub(take_empty.len());
        for &v in &take_empty {
            h.remove(v);
        }
        if !take_empty.is_empty() {
            ctx.emit(Command::Stop { units: take_empty });
        }
        for v in carrying.into_iter().take(rem) {
            h.release(v);
        }
    }

    fn step_cancel(&mut self, ctx: &mut Ctx, belief: &Belief) -> Status {
        let mut brs = std::mem::take(&mut self.berries);
        brs.retain_mut(|h| h.cancel(ctx, belief) == Status::Running);
        self.berries = brs;
        if let Some(mut h) = self.wood.take()
            && h.cancel(ctx, belief) == Status::Running
        {
            self.wood = Some(h);
        }
        if let Some(mut e) = self.elephant.take()
            && e.cancel(ctx, belief) == Status::Running
        {
            self.elephant = Some(e);
        }
        let mut gzs = std::mem::take(&mut self.gazelles);
        gzs.retain_mut(|g| g.cancel(ctx, belief) == Status::Running);
        self.gazelles = gzs;

        for slot in [&mut self.house, &mut self.bs_build, &mut self.bg_build, &mut self.extra, &mut self.bronze] {
            if let Some(mut b) = slot.take()
                && b.cancel(ctx, belief) == Status::Running
            {
                *slot = Some(b);
            }
        }
        for slot in [&mut self.scout, &mut self.food_scout, &mut self.open_scout] {
            if let Some(mut s) = slot.take()
                && s.cancel(ctx, belief) == Status::Running
            {
                *slot = Some(s);
            }
        }
        let mut bs = std::mem::take(&mut self.bush_scouts);
        bs.retain_mut(|s| s.cancel(ctx, belief) == Status::Running);
        self.bush_scouts = bs;

        let free_done = drain_cargo(ctx, belief, &self.free, &mut self.drain_ticks);
        if self.busy().is_empty() && free_done {
            self.free.clear();
            Status::Cancelled
        } else {
            Status::Running
        }
    }
}

impl Skill for AgeUp {
    fn step(&mut self, ctx: &mut Ctx, belief: &Belief) -> Status {
        if self.cancelling {
            return self.step_cancel(ctx, belief);
        }

        for cmd in std::mem::take(&mut self.join_cmds) {
            ctx.emit(cmd);
        }

        // Gazelle hunts run every frame.
        let mut gzs = std::mem::take(&mut self.gazelles);
        for g in &mut gzs {
            g.step(ctx, belief);
        }
        let mut ended = Vec::new();
        gzs.retain(|g| {
            if g.hunters().is_empty() {
                ended.push(format!("gazelle hunt over: {:.0} food, jobs {:?}", g.delivered(), g.ends));
                false
            } else {
                true
            }
        });
        for e in ended {
            self.note(belief, e);
        }
        self.gazelles = gzs;

        if belief.age >= Age::Tool && self.tool_at.is_none() {
            self.tool_at = Some(belief.tick);
            self.note(belief, format!("Tool Age reached, food {:.0}", belief.resources_stock.food));
        }
        if self.tool_at.is_some() && !self.bronze_prep {
            return Status::Done;
        }
        if self.tool_at.is_some() && self.bronze_plan(belief).is_empty() && self.bronze_done(belief) {
            self.bronze_at = Some(belief.tick);
            self.note(belief, format!("Bronze Age buildings done, food {:.0}", belief.resources_stock.food));
            return Status::Done;
        }

        // Click Tool Age and queue villagers on the exact tick the TC becomes free.
        if self.clicked_at.is_none()
            && belief.age == Age::Stone
            && belief.resources_stock.food >= 500.0
            && ctx.world.can_advance_age(belief.player).is_ok()
            && ctx.emit(Command::AdvanceAge { town_center: self.tc })
        {
            self.clicked_at = Some(belief.tick);
            self.note(belief, "Tool Age clicked".into());
        }
        let queued = belief.own_entity(self.tc).map_or(0, |t| t.train_queue_len);
        let room = belief.pop_cap.saturating_sub(belief.pop) as usize;
        let villager_cost = ctx.world.unit_cost(belief.player, UnitKind::Villager);
        if (self.clicked_at.is_none() || belief.age >= Age::Tool)
            && queued == 0
            && room > 0
            && belief.researching_age.is_none()
            && belief.resources_stock.can_afford(villager_cost)
        {
            let n_vils = belief.own_villagers().count();
            if n_vils < self.target_vils {
                ctx.emit(Command::Train {
                    building: self.tc,
                    kind: UnitKind::Villager,
                });
            }
        }

        // Macro scans run at 3 Hz; intermediate frames advance running child skills every tick.
        if belief.tick % 10 != 0 {
            if let Some(h) = self.house.as_mut()
                && h.step(ctx, belief) != Status::Running
            {
                self.house = None;
            }
            self.step_drop_builds(ctx, belief);
            if let Some(s) = self.scout.as_mut() {
                let st = s.step(ctx, belief);
                if st != Status::Running {
                    self.explored_all |= st == Status::Done;
                    self.scout = None;
                }
            }
            if let Some(s) = self.food_scout.as_mut() {
                let st = s.step(ctx, belief);
                if st != Status::Running {
                    self.explored_all |= st == Status::Done;
                    self.food_scout = None;
                }
            }
            if let Some(b) = self.bronze.as_mut() {
                match b.step(ctx, belief) {
                    Status::Running => {}
                    st => {
                        let k = b.kind;
                        self.note(belief, format!("{k:?} {st:?}"));
                        self.bronze = None;
                    }
                }
            }
            if let Some(b) = self.extra.as_mut() {
                let st = b.step(ctx, belief);
                let k = b.kind;
                match st {
                    Status::Running => {}
                    Status::Done | Status::Cancelled => self.extra = None,
                    Status::Failed => {
                        self.extra = None;
                        self.note(belief, format!("{k:?} failed"));
                    }
                }
            }
            if let Some(sc) = self.open_scout.as_mut()
                && sc.step(ctx, belief) != Status::Running
            {
                self.open_scout = None;
                self.opening = 2;
            }
            let mut bs = std::mem::take(&mut self.bush_scouts);
            bs.retain_mut(|s| s.step(ctx, belief) == Status::Running);
            self.bush_scouts = bs;
            self.recruit_elephant_waiters(ctx, belief);
            self.tick_harvests(ctx, belief);
            self.free.retain(|&v| belief.own_entity(v).is_some_and(|e| e.is_alive()));
            return Status::Running;
        }

        let vils = Self::villagers(belief);
        if vils.is_empty() {
            return Status::Failed;
        }
        if belief.tick % (60 * aoe_core::types::TICK_RATE as u64) == 0 {
            let r = belief.resources_stock;
            let (b, wd, el) = (
                self.total_berry_vils(),
                self.wood.as_ref().map_or(0, |h| h.vils.len()),
                self.elephant.is_some(),
            );
            let idle = vils
                .iter()
                .filter(|&&v| {
                    belief
                        .own_entity(v)
                        .is_some_and(|e| matches!(e.state, aoe_core::EntityState::Idle))
                })
                .count();
            self.note(
                belief,
                format!(
                    "[food {:.0} wood {:.0} | vils {} pop {}/{} | berries {b} wood {wd} elephant {el} house {} scout {} | idle {idle}]",
                    r.food,
                    r.wood,
                    vils.len(),
                    belief.pop,
                    belief.pop_cap,
                    self.house.is_some(),
                    self.scout.is_some() || self.food_scout.is_some()
                ),
            );
        }

        // House: started while room left matches what TC trains during a House build (+1).
        let st_table = ctx.world.stats_for(belief.player);
        let lead = (st_table.get(UnitKind::House).build_time_sec / st_table.get(UnitKind::Villager).train_time_sec.max(1.0)).ceil() as usize + 1;
        let house_cost = ctx.world.unit_cost(belief.player, UnitKind::House);
        if self.house.is_none()
            && room <= lead.max(queued)
            && (vils.len() + queued) < self.target_vils
            && belief.resources_stock.can_afford(house_cost)
            && self.available_wood(ctx.world, belief) >= house_cost.wood
        {
            let busy = self.busy();
            let free = self.pick_empty_first(belief, vils.iter().copied().filter(|v| !busy.contains(v)));
            let from_wood = self.wood.as_ref().and_then(|h| self.pick_empty_first(belief, h.vils.iter().copied()));
            let from_food = self
                .pick_empty_first(belief, self.berries.iter().flat_map(|h| h.vils.iter().copied()));
            if let Some(v) = free.or(from_wood).or(from_food) {
                self.free.retain(|&u| u != v);
                self.remove_from_harvests(v);
                self.house = Some(Build::new(&[v], UnitKind::House, self.home, 12));
                self.note(belief, format!("house by {v:?} (room {room}, lead {lead})"));
            }
        }
        if let Some(h) = self.house.as_mut()
            && h.step(ctx, belief) != Status::Running
        {
            self.house = None;
        }

        self.step_drop_builds(ctx, belief);

        // Seen gazelles / elephant, and scout.
        for g in belief.live_wildlife(UnitKind::Gazelle) {
            if !self.seen_gz.iter().any(|&(id, _)| id == g.id) {
                self.seen_gz.push((g.id, g.pos));
            }
        }
        self.seen_elephant |= belief.live_wildlife(UnitKind::Elephant).next().is_some();
        let goal = self.herds_seen(ctx.world) >= 2
            && (belief.live_resources(UnitKind::BerryBush).next().is_some() || !self.berries.is_empty())
            && self.seen_elephant;
        let bush = !self.berries.is_empty() || self.known_bush(belief).is_some();
        if self.scout.is_none() && bush && !goal && !self.explored_all && !vils.is_empty() {
            let busy = self.busy();
            let healthy = |&v: &EntityId| belief.own_entity(v).is_some_and(|u| u.hp > 20.0);
            let wood_ok = self
                .wood
                .as_ref()
                .filter(|h| !h.is_cancelling() && (h.gathering() || h.vils.len() > 1));
            let free = vils
                .iter()
                .copied()
                .filter(|v| !busy.contains(v))
                .find(healthy)
                .or_else(|| wood_ok.and_then(|h| self.pick_empty_first(belief, h.vils.iter().copied().filter(|v| healthy(v)))))
                .or_else(|| vils.iter().copied().find(|v| !busy.contains(v)))
                .or_else(|| wood_ok.and_then(|h| self.pick_empty_first(belief, h.vils.iter().copied())));
            if let Some(v) = free {
                self.free.retain(|&u| u != v);
                if let Some(h) = self.wood.as_mut() {
                    h.remove(v);
                }
                self.scout = Some(Scout::new(v, self.home));
                self.note(belief, format!("scout {v:?}"));
            }
        }

        let food_room = self.food_room(belief);
        if let Some(mut s) = self.scout.take() {
            let st = s.step(ctx, belief);
            let low_hp = !s.is_fighting() && belief.own_entity(s.unit).is_some_and(|u| u.hp <= 18.0);
            if st != Status::Running {
                self.explored_all |= st == Status::Done;
                let what = if st == Status::Done {
                    "nothing left to explore"
                } else if st == Status::Cancelled {
                    if low_hp { "scout retired (low hp)" } else { "two herds and an elephant known" }
                } else {
                    "scout dead"
                };
                self.note(belief, format!("scout over: {what}"));
            } else if goal || low_hp {
                let cst = s.cancel(ctx, belief);
                if cst == Status::Running {
                    self.scout = Some(s);
                } else {
                    let what = if goal { "two herds and an elephant known" } else { "scout retired (low hp)" };
                    self.note(belief, format!("scout over: {what}"));
                }
            } else {
                self.scout = Some(s);
            }
        }
        if let Some(mut s) = self.food_scout.take() {
            let st = s.step(ctx, belief);
            let low_hp = !s.is_fighting() && belief.own_entity(s.unit).is_some_and(|u| u.hp <= 18.0);
            if st != Status::Running {
                self.explored_all |= st == Status::Done;
                if low_hp {
                    self.note(belief, "food scout retired (low hp)".into());
                }
            } else if food_room || low_hp {
                if s.cancel(ctx, belief) == Status::Running {
                    self.food_scout = Some(s);
                } else if low_hp {
                    self.note(belief, "food scout retired (low hp)".into());
                }
            } else {
                self.food_scout = Some(s);
            }
        }

        // Bronze Age buildings (if enabled).
        if self.tool_at.is_some()
            && self.bronze.is_none()
            && let Some(&kind) = self.bronze_plan(belief).first()
            && let bronze_cost = ctx.world.unit_cost(belief.player, kind)
            && belief.resources_stock.can_afford(bronze_cost)
            && self.available_wood(ctx.world, belief) >= bronze_cost.wood
        {
            let busy = self.busy();
            let free = vils.iter().copied().find(|v| !busy.contains(v));
            let home = self.home;
            let from_wood = self.wood.as_ref().and_then(|h| {
                h.vils.iter().copied().min_by(|a, b| {
                    let key = |v: &EntityId| {
                        (
                            belief.own_entity(*v).is_some_and(|u| u.carry_amount > 0.0) as u8,
                            belief.own_entity(*v).map_or(f32::INFINITY, |u| u.pos.distance(home)),
                        )
                    };
                    key(a).0.cmp(&key(b).0).then_with(|| key(a).1.total_cmp(&key(b).1))
                })
            });
            if let Some(v) = free.or(from_wood) {
                self.free.retain(|&u| u != v);
                if let Some(h) = self.wood.as_mut() {
                    h.remove(v);
                }
                self.bronze = Some(Build::new(&[v], kind, self.home, 12));
                self.note(belief, format!("{kind:?} by {v:?}"));
            }
        }
        if let Some(b) = self.bronze.as_mut() {
            match b.step(ctx, belief) {
                Status::Running => {}
                st => {
                    let k = b.kind;
                    self.note(belief, format!("{k:?} {st:?}"));
                    self.bronze = None;
                }
            }
        }

        // Script-only Tool Age building fallback if < 2 planned.
        if !self.external {
            let qual = |k: UnitKind| matches!(k, UnitKind::Granary | UnitKind::StoragePit | UnitKind::Barracks);
            let mut have: Vec<UnitKind> = belief
                .own_buildings()
                .filter(|e| qual(e.kind))
                .map(|e| e.kind)
                .collect();
            if self.bg_build.is_some() {
                have.push(UnitKind::Granary);
            }
            if self.bs_build.is_some() {
                have.push(UnitKind::StoragePit);
            }
            if let Some(b) = &self.extra {
                have.push(b.kind);
            }
            have.dedup();
            if have.len() < 2 && self.extra.is_none() {
                let kind = [UnitKind::StoragePit, UnitKind::Granary, UnitKind::Barracks]
                    .into_iter()
                    .find(|k| !have.contains(k))
                    .unwrap();
                let mut cost = ctx.world.unit_cost(belief.player, kind);
                let granary_paid = belief.own_buildings().any(|e| e.kind == UnitKind::Granary) || self.bg_build.is_some();
                if kind != UnitKind::Granary && !granary_paid {
                    let g = ctx.world.unit_cost(belief.player, UnitKind::Granary);
                    cost.food += g.food;
                    cost.wood += g.wood;
                    cost.stone += g.stone;
                    cost.gold += g.gold;
                }
                let granary_wait = kind == UnitKind::Granary && !self.explored_all && self.known_bush(belief).is_some();
                let pit_wait = kind == UnitKind::StoragePit && !self.explored_all;
                if belief.resources_stock.can_afford(cost)
                    && self.available_wood(ctx.world, belief) >= cost.wood
                    && !granary_wait
                    && !pit_wait
                {
                    let busy = self.busy();
                    let free = vils.iter().copied().find(|v| !busy.contains(v));
                    let from = free
                        .or_else(|| self.wood.as_ref().and_then(|h| self.pick_empty_first(belief, h.vils.iter().copied())))
                        .or_else(|| self.pick_empty_first(belief, self.berries.iter().flat_map(|h| h.vils.iter().copied())));
                    if let Some(v) = from {
                        self.free.retain(|&u| u != v);
                        self.remove_from_harvests(v);
                        let near = if kind == UnitKind::StoragePit {
                            self.pit_tree_near_home(ctx.world, belief)
                                .and_then(|t| belief.tree(t))
                                .map_or(self.home, |t| t.pos)
                        } else {
                            self.home
                        };
                        self.extra = Some(Build::new(&[v], kind, near, 12));
                        self.note(belief, format!("{kind:?} by {v:?}"));
                    }
                }
            }
            if let Some(b) = self.extra.as_mut() {
                let st = b.step(ctx, belief);
                let k = b.kind;
                match st {
                    Status::Running => {}
                    Status::Done | Status::Cancelled => self.extra = None,
                    Status::Failed => {
                        self.extra = None;
                        self.note(belief, format!("{k:?} failed"));
                    }
                }
            }
        }

        // Wood no longer needed: gracefully drop off cargo before releasing.
        let need_wood = self.wood_needed(ctx.world, belief) > 0.0;
        if !need_wood
            && self.food_room(belief)
            && let Some(h) = self.wood.as_mut()
            && h.gathering()
            && !h.is_cancelling()
        {
            if h.cancel(ctx, belief) != Status::Running {
                self.wood = None;
                self.note(belief, "wood done".into());
            }
        }

        // Wood needed but nobody on it: move one empty-handed berry gatherer over.
        if need_wood
            && self.wood.as_ref().is_none_or(|h| h.vils.is_empty() && !h.is_cancelling())
            && self.wood.as_ref().is_none_or(|h| !h.is_cancelling())
            && self.food_group() >= 2
            && belief.tick % aoe_core::types::TICK_RATE as u64 == 0
            && vils.len() > self.total_bushes_left(belief) + 1
            && let Some(t) = self.wood_anchor(ctx.world, belief)
            && let Some(v) = self
                .berries
                .iter()
                .filter(|h| !h.is_cancelling())
                .flat_map(|h| h.vils.iter().copied())
                .find(|&u| belief.own_entity(u).is_some_and(|e| e.carry_amount <= 0.0))
        {
            for h in &mut self.berries {
                h.remove(v);
            }
            match self.wood.as_mut() {
                Some(h) => h.add(v),
                None => self.wood = Some(Harvest::new(belief, &[v], t, false, None)),
            }
            self.note(belief, format!("wood by {v:?} (from food)"));
        }

        // Excess foragers after bush depletion (drop off first if carrying).
        let want_elsewhere = (need_wood && self.wood.as_ref().map_or(0, |h| h.vils.len()) < WOOD_N)
            || self.hunt_room(belief).is_some()
            || self.known_herd(belief).is_some();
        for h in &mut self.berries {
            if h.is_cancelling() || !h.gathering() {
                continue;
            }
            let left = Self::group_bushes_left(h, belief);
            let keep = if want_elsewhere { left } else { Self::berry_cap(left) }.max(1);
            if h.vils.len() > keep {
                let over = h.vils.len() - keep;
                Self::shed_excess(h, belief, over, ctx);
            }
        }

        // Woodcutters past 4 go back to food when food room opens (drop off first if carrying).
        if self
            .wood
            .as_ref()
            .is_some_and(|h| !h.is_cancelling() && h.vils.len() > WOOD_N && h.gathering())
        {
            let m = self.gather_options(ctx.world, belief);
            if m[Verb::Berries as usize] || m[Verb::Gazelle as usize] {
                let over = self.wood.as_ref().unwrap().vils.len() - WOOD_N;
                if let Some(h) = self.wood.as_mut() {
                    Self::shed_excess(h, belief, over.min(2), ctx);
                }
            }
        }

        // Opening: 4 woodcutters, then next free villager goes for nearest game.
        let wood_n = self.wood.as_ref().filter(|h| !h.is_cancelling()).map_or(0, |h| h.vils.len());
        if self.opening == 0
            && wood_n >= WOOD_N
            && let Some(v) = vils.iter().copied().find(|v| !self.busy().contains(v))
        {
            match self.open_game(belief) {
                Some(g) if self.open_hunt(ctx.world, belief, v, g) => self.opening = 2,
                _ => {
                    self.free.retain(|&u| u != v);
                    self.open_scout = Some(Scout::new(v, self.home));
                    self.opening = 1;
                    self.note(belief, format!("opening: {v:?} looks for game"));
                }
            }
        }
        if let Some(mut sc) = self.open_scout.take() {
            let st = sc.step(ctx, belief);
            let v = sc.unit;
            let found = self.open_game(belief);
            if st != Status::Running {
                self.opening = 2;
                if let Some(g) = found
                    && belief.own_entity(v).is_some_and(|u| u.is_alive())
                {
                    self.open_hunt(ctx.world, belief, v, g);
                }
            } else if let Some(g) = found {
                if sc.cancel(ctx, belief) == Status::Running {
                    self.open_scout = Some(sc);
                } else {
                    self.opening = 2;
                    if belief.own_entity(v).is_some_and(|u| u.is_alive()) {
                        self.open_hunt(ctx.world, belief, v, g);
                    }
                }
            } else {
                self.open_scout = Some(sc);
            }
        }

        // No bush known yet: free villagers scout sectors round home.
        self.bush_found |= !self.berries.is_empty() || self.known_bush(belief).is_some();
        let no_bush = !self.bush_found && !self.explored_all;
        if no_bush {
            let busy = self.busy();
            let new: Vec<EntityId> = vils.iter().copied().filter(|v| !busy.contains(v)).collect();
            if !new.is_empty() {
                for v in new {
                    self.free.retain(|&u| u != v);
                    self.bush_scouts.push(Scout::new(v, self.home));
                }
                let n = self.bush_scouts.len() as f32;
                let a0 = (belief.height as f32 * 0.5 - self.home.y).atan2(belief.width as f32 * 0.5 - self.home.x);
                for (i, s) in self.bush_scouts.iter_mut().enumerate() {
                    s.set_sector(a0 + i as f32 * std::f32::consts::TAU / n, std::f32::consts::PI / n);
                }
                self.note(belief, format!("{} villagers look for bushes", self.bush_scouts.len()));
            }
            let mut bs = std::mem::take(&mut self.bush_scouts);
            bs.retain_mut(|s| s.step(ctx, belief) == Status::Running);
            self.bush_scouts = bs;
        } else if !self.bush_scouts.is_empty() {
            let mut bs = std::mem::take(&mut self.bush_scouts);
            bs.retain_mut(|s| s.cancel(ctx, belief) == Status::Running);
            self.bush_scouts = bs;
        }

        // Assign free villagers (script / random / external RL).
        let busy = self.busy();
        self.free.clear();
        for v in vils.iter().copied().filter(|v| !busy.contains(v)) {
            if self.external {
                self.free.push(v);
                continue;
            }
            let (want_bs, want_bg) = self.script_wants_build(ctx.world, belief, true);
            let mut act = if want_bs || want_bg {
                let mask = self.full_mask(ctx.world, belief, false);
                self.script_action(ctx.world, belief, Some(v), &mask)
            } else {
                let g = self.gather_options(ctx.world, belief);
                let need_wood = self.wood_needed(ctx.world, belief) > 0.0;
                let (verb, _) = self.script_gather_verb(ctx.world, belief, v, need_wood, &g);
                SpatialAction { verb: verb as usize, cell: 0 }
            };
            if self.random > 0.0 && self.rng.f32() < self.random {
                let g = self.gather_options(ctx.world, belief);
                let ok: Vec<usize> = (0..5).filter(|&j| g[j]).collect();
                if !ok.is_empty() {
                    act = SpatialAction {
                        verb: ok[self.rng.below(ok.len())],
                        cell: 0,
                    };
                }
            }
            self.apply_action(ctx.world, belief, Some(v), act, "");
        }

        // Script-only (`!external`) BS/BG build check when all villagers are busy.
        if !self.external {
            let (want_bs, want_bg) = self.script_wants_build(ctx.world, belief, false);
            if want_bs || want_bg {
                let bmask = self.full_mask(ctx.world, belief, true);
                if bmask[Verb::BuildBS as usize] || bmask[Verb::BuildBG as usize] {
                    let act = self.script_action(ctx.world, belief, None, &bmask);
                    if act.verb != Verb::Wait as usize {
                        self.apply_action(ctx.world, belief, None, act, "");
                    }
                }
            }
        }
        self.step_drop_builds(ctx, belief);

        self.recruit_elephant_waiters(ctx, belief);
        self.tick_harvests(ctx, belief);

        // Known elephant: once berries started and >= 10 vils, start a lure (1 + 4 butchers).
        let mut new_elephant = false;
        if self.elephant.is_none()
            && !self.berries.is_empty()
            && vils.len() >= 10
            && let Some(e) = self.elephant_to_hunt(belief)
        {
            let ep = belief.wildlife_by_id(e).map_or(self.home, |o| o.pos);
            let dist = |v: &EntityId| belief.own_entity(*v).map_or(f32::INFINITY, |u| u.pos.distance(ep));
            let busy = self.busy();
            let mut pool: Vec<EntityId> = vils.iter().copied().filter(|v| !busy.contains(v)).collect();
            pool.sort_by(|a, b| dist(a).total_cmp(&dist(b)));
            let mut wood_reserved: Vec<EntityId> = Vec::new();
            if let Some(wd) = self.wood.as_ref().filter(|h| !h.is_cancelling() && h.gathering()) {
                let mut wv: Vec<EntityId> = wd
                    .vils
                    .iter()
                    .copied()
                    .filter(|&v| belief.own_entity(v).is_some_and(|u| u.carry_amount <= 0.0))
                    .collect();
                wv.sort_by(|a, b| dist(a).total_cmp(&dist(b)));
                if need_wood {
                    let take_n = wd.vils.len().saturating_sub(2).min(wv.len());
                    wood_reserved = wv[take_n..].to_vec();
                    pool.extend_from_slice(&wv[..take_n]);
                } else {
                    pool.extend(wv);
                }
            }
            if pool.len() < ELEPHANT_MAX {
                for h in &self.berries {
                    if h.is_cancelling() || !h.gathering() || pool.len() >= ELEPHANT_MAX {
                        continue;
                    }
                    let bl = Self::group_bushes_left(h, belief);
                    let room = h.vils.len().saturating_sub(bl);
                    if room == 0 {
                        continue;
                    }
                    let mut bv: Vec<EntityId> = h
                        .vils
                        .iter()
                        .copied()
                        .filter(|&v| belief.own_entity(v).is_some_and(|u| u.carry_amount <= 0.0) && !pool.contains(&v))
                        .collect();
                    bv.sort_by(|a, b| dist(a).total_cmp(&dist(b)));
                    bv.truncate(room.min(ELEPHANT_MAX - pool.len()));
                    pool.extend(bv);
                }
            }
            if pool.len() < ELEPHANT_MAX {
                for v in wood_reserved {
                    if !pool.contains(&v) {
                        pool.push(v);
                        if pool.len() >= ELEPHANT_MAX {
                            break;
                        }
                    }
                }
            }
            pool.truncate(ELEPHANT_MAX);
            // Lurer: healthy and nearest the elephant. The other 4 stay on their jobs and are
            // called one by one at matching distance (`recruit_elephant_waiters`).
            let lurer = pool.iter().copied().min_by(|a, b| {
                let weak = |v: &EntityId| belief.own_entity(*v).is_some_and(|u| u.hp <= 20.0);
                weak(a).cmp(&weak(b)).then_with(|| dist(a).total_cmp(&dist(b)))
            });
            if pool.len() == ELEPHANT_MAX
                && let Some(lurer) = lurer
                && let Some(mut h) = ElephantHunt::new(ctx.world, belief, e, &[lurer], Way::Lure)
            {
                h.team = pool.iter().copied().filter(|&v| v != lurer).collect();
                self.free.retain(|&v| v != lurer);
                self.remove_from_harvests(lurer);
                self.elephant = Some(h);
                new_elephant = true;
                self.note(belief, format!("elephant lure by {lurer:?}"));
            }
        }
        if new_elephant {
            self.recruit_elephant_waiters(ctx, belief);
        }
        if new_elephant
            && let Some(e) = self.elephant.as_mut()
            && e.step(ctx, belief) != Status::Running
        {
            self.elephant = None;
        }
        Status::Running
    }

    fn cancel(&mut self, ctx: &mut Ctx, belief: &Belief) -> Status {
        self.cancelling = true;
        self.step_cancel(ctx, belief)
    }

    fn value(&self, belief: &Belief) -> f32 {
        if self.cancelling {
            return 0.0;
        }
        if self.tool_at.is_some() {
            1.0
        } else {
            (belief.resources_stock.food / 500.0).min(1.0)
        }
    }

    fn units(&self) -> Vec<EntityId> {
        let mut out = self.busy();
        for &v in &self.free {
            if !out.contains(&v) {
                out.push(v);
            }
        }
        out
    }
}
