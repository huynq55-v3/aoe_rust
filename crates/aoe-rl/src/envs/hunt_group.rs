//! M1b v5: 1–4 villagers hunt one herd, each with a gazelle the macro gave it
//! (docs/RL_DESIGN.md §7.0d). One shared policy; each villager is an agent slot.
//!
//! * Map as in `hunt_one`: a real 1v1 start, a herd of 4–7 gazelles 12–27 tiles from
//!   P1's TC, a Storage Pit 3–12 tiles from the herd in half the episodes.
//! * A stand-in macro gives targets: all on one gazelle (25%), all on different ones
//!   (35%), or each on a random one (40%). Villagers start 2–20 tiles from the TC and
//!   join at random times in the first 60 s (all at once in a third of the episodes).
//! * Per slot the observation starts with the same 19 numbers as `hunt_one` (so its
//!   scripts work here), then 4 other gazelles and 4 other hunters (relative position,
//!   present, same target, pushing, carrying).
//! * Actions as `hunt_one` (13; 12 is the push option).
//! * Reward per slot: half its own food, half the hunters' mean, / 10; −0.02 per second
//!   while hunting. A slot ends when its carcass is empty and delivered, or when the
//!   target has not been seen for 30 s with the villager at the last seen spot ("lost").
//!   The episode ends when every slot has ended, or after 8 game minutes.

use crate::envs::hunt::{me, DIRS, STEP_TILES, template, walk_mask, walk_obs};
use crate::envs::hunt_one::{PUSH_MAX, PUSH_STALL, Push, angle_to, busy_with, drop_route, drop_site, free_spot, push_home_hl, push_side, push_target_avoiding, toward};
use crate::rng::Rng;
use crate::vecenv::{Episode, VecEnv};
use aoe_assets::DatFile;
use aoe_core::{Command, EntityId, EntityState, PlayerId, ResourceType, UnitKind, World};
use aoe_env::scenario::open_tile_near;
use glam::Vec2;
use rayon::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

/// Time spent, summed over threads: in `plan_ways` (pushing / shooting picks), in whole env
/// steps; how many picks of each and tries (ways run on a clone), and the seconds of game the
/// tries simulated. Read with `plan_stats`.
static PLAN_NS: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static PLAN_CALLS: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static TRIES: AtomicU64 = AtomicU64::new(0);
static TRY_SECS: AtomicU64 = AtomicU64::new(0);
static STEP_NS: AtomicU64 = AtomicU64::new(0);
static STEPS: AtomicU64 = AtomicU64::new(0);

/// Picks recorded for learning the planner (`record_plans`): per pick `FEATURES` inputs
/// (`plan_features`) then `WAYS` scores, each way's score less the walk home now (NaN: a
/// way the villager could not get round for).
static RECORDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static RECORD: std::sync::Mutex<Vec<f32>> = std::sync::Mutex::new(Vec::new());
/// Ways per pick, pushing (`PLAN_RADII` × `PLAN_ANGLES`); a shooting pick fills the first
/// `PLAN_ANGLES`.
pub const WAYS: usize = 24;
/// The square of tiles round the gazelle the planner's inputs show.
pub const PLAN_GRID: i32 = 15;
pub const FEATURES: usize = 14 + 4 * (PLAN_GRID * PLAN_GRID) as usize;

/// The learnt planner (`plan_net`), when set: a pick tries on clones only the `top_k` ways
/// it ranks best (those it thinks the villager can get round for first, then by guessed
/// score) instead of all. Set from the env vars PLAN_NET (a file from train_plan) and
/// PLAN_TOPK (default 5) by `HuntGroup::new`.
static PLAN_NET: std::sync::OnceLock<Option<(crate::plan_net::PlanMlp, usize)>> = std::sync::OnceLock::new();
/// The learnt planner's hidden width (train_plan's default).
pub const PLAN_HIDDEN: usize = 256;

fn plan_net() -> Option<&'static (crate::plan_net::PlanMlp, usize)> {
    PLAN_NET
        .get_or_init(|| {
            let path = std::env::var("PLAN_NET").ok()?;
            let k = std::env::var("PLAN_TOPK").ok().and_then(|v| v.parse().ok()).unwrap_or(5);
            Some((crate::plan_net::PlanMlp::load(&path, FEATURES, PLAN_HIDDEN, WAYS), k))
        })
        .as_ref()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlanFast {
    Off,
    FastSim,
    Spot,
}

static PLAN_FAST: std::sync::OnceLock<PlanFast> = std::sync::OnceLock::new();

fn plan_fast() -> PlanFast {
    *PLAN_FAST.get_or_init(|| match std::env::var("PLAN_FAST").ok().as_deref() {
        None | Some("") | Some("0") => PlanFast::Off,
        Some("spot") => PlanFast::Spot,
        Some(_) => PlanFast::FastSim,
    })
}

/// Label for the active gazelle planner mode (`PLAN_NET`, `PLAN_TOPK`, `PLAN_FAST`),
/// used in logs and cache filenames.
pub fn planner_tag() -> String {
    if plan_fast() == PlanFast::Spot {
        return "spot".to_string();
    }
    let base = match std::env::var("PLAN_NET").ok().filter(|v| !v.is_empty()) {
        None => "full".to_string(),
        Some(_) => {
            let k = std::env::var("PLAN_TOPK").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(5);
            format!("net_k{k}")
        }
    };
    if plan_fast() == PlanFast::FastSim && base != "net_k0" {
        format!("{base}_fast")
    } else {
        base
    }
}

/// `spot` pushes handed to the full planner (`Slot::full`).
pub static SPOT_HANDED: AtomicU64 = AtomicU64::new(0);

/// `spot`: a push given up after (seconds behind it without progress, seconds near it).
fn spot_limits() -> (u32, u32) {
    static V: std::sync::LazyLock<(u32, u32)> = std::sync::LazyLock::new(|| {
        let g = |k: &str, d: u32| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
        (g("SPOT_STALL", PUSH_STALL), g("SPOT_MAX", PUSH_MAX))
    });
    *V
}

/// `spot`: shoot once the gazelle is this near home (walk to a drop site's edge).
fn spot_home_at() -> f32 {
    static V: std::sync::LazyLock<f32> = std::sync::LazyLock::new(|| std::env::var("SPOT_HOME").ok().and_then(|v| v.parse().ok()).unwrap_or(4.0));
    *V
}

/// Starts (or stops) recording planner picks.
pub fn record_plans(on: bool) {
    RECORDING.store(on, Relaxed);
}

/// The picks recorded so far, taken out (rows of `FEATURES + WAYS`).
pub fn take_plans() -> Vec<f32> {
    std::mem::take(&mut *RECORD.lock().unwrap())
}

/// (push ns, push picks, shoot ns, shoot picks, tries, try game-seconds, step ns, steps).
pub fn plan_stats() -> [u64; 8] {
    [
        PLAN_NS[0].load(Relaxed),
        PLAN_CALLS[0].load(Relaxed),
        PLAN_NS[1].load(Relaxed),
        PLAN_CALLS[1].load(Relaxed),
        TRIES.load(Relaxed),
        TRY_SECS.load(Relaxed),
        STEP_NS.load(Relaxed),
        STEPS.load(Relaxed),
    ]
}

const FRAME_SKIP: u32 = 30;
pub const MAX_DECISIONS: u32 = 480;
pub const SLOTS: usize = 4;
const GRID: i32 = 5;
const N_OTHER: usize = 4;
const TIME_COST: f32 = 0.02;
/// How long a way of pushing runs once round, in tries and when carried out: two bolts of
/// the gazelle (1.6 s rest, about 3 tiles run each) after stepping in (or a hit and the run
/// after it). Measured against running a way until it stops working, or for one bolt: both
/// got less food (bench_plan, 300 episodes: 16.4 and 16.7 against 17.1 food per
/// villager-minute).
const PLAN_AFTER: u32 = 8;
/// Push planning (`plan_ways`): the ways tried, how long each try runs, and the scoring.
/// Within `PLAN_NEAR` tiles a villager gets round a gazelle within the try (walking about
/// 0.8 tiles a second); farther it first sneaks round behind it.
/// Well inside the 1.84 tiles (measured) at which a gazelle bolts.
/// The gazelle is home, to be shot, when it is this near the edge of a drop site
/// (`home_dist`: walk to the nearest edge).
const HOME_AT: f32 = 1.0;
const PLAN_RADII: [f32; 2] = [1.0, 1.4];
pub const PLAN_ANGLES: u32 = 12;
const PLAN_NEAR: f32 = 6.0;
const STAGE: f32 = 3.0;
const SCARE_COST: f32 = 1.0;
const LOST_COST: f32 = 5.0;
const LOST_AFTER: u32 = 30;
pub const ACT: usize = 13;
const BASE: usize = 19;
pub const OBS: usize = BASE + N_OTHER * 3 + (SLOTS - 1) * 6 + 121;

#[derive(Debug, Clone, Copy, Default)]
pub struct GroupOutcome {
    pub hunters: usize,
    /// 0 all on one gazelle, 1 all on different ones, 2 random.
    pub mode: u8,
    pub pit: bool,
    pub food: f32,
    /// Sum over hunters of the seconds from joining to ending.
    pub hunter_secs: f32,
    pub finished: usize,
    pub lost: usize,
    /// Hunters that left their gazelle: cornered too far from home, or it ran too far
    /// while being shot (the job ends; another one is found for the villager).
    pub dropped: usize,
    /// Which env of the `HuntGroup` played it, and its how-manyth episode (from 0): the
    /// same (env, seq) is the same setting whatever the villagers do (resets draw from the
    /// env's own rng only).
    pub env: u32,
    pub seq: u32,
}

impl GroupOutcome {
    /// Food per villager-minute of hunting.
    pub fn rate(&self) -> f32 {
        self.food / (self.hunter_secs / 60.0).max(1.0 / 60.0)
    }
}

#[derive(Clone, Default)]
struct Slot {
    /// `spot` mode: the rule's push stalled away from home, so this gazelle is pushed by the
    /// full planner (the learnt planner's best tried, `PLAN_NET`) from now on.
    full: bool,
    /// The planner twice found no way of pushing that gets the gazelle nearer home: leave
    /// it unless it is home.
    cornered: bool,
    /// The way of pushing being carried out (`plan_ways`), and where it walks this second
    /// (used by action 12).
    plan: Option<Plan>,
    plan_to: Option<Vec2>,
    /// Ways of pushing in a row (or waits with none worth taking) after which the gazelle
    /// was really no nearer home than when it was picked (than before a step back taken on
    /// purpose, for the way after it); two make it cornered.
    no_gain: u32,
    /// How far the gazelle was from home (`home_dist`) when the last way was picked (None: the
    /// last pick, a wait for a mate or a way dropped, does not count).
    picked_at: Option<f32>,
    /// The way being carried out is a step back taken on purpose (`plan_ways` two ways
    /// ahead), from this far from home; the way after it must end nearer than that.
    step_back: bool,
    back_from: Option<f32>,
    /// No way of pushing beats where the gazelle is now: stand still until it stops
    /// running, then pick again.
    hold: bool,
    /// Where the gazelle was a second ago (to tell it has stopped running).
    gz_last: Vec2,
    /// Where the gazelle was each second in the try of the way being carried out (from the
    /// pick on).
    plan_traj: Vec<Vec2>,
    /// The way of shooting being carried out (gazelle home), until the villager shoots.
    shoot: Option<Plan>,
    vil: Option<EntityId>,
    target: Option<EntityId>,
    join: u32,
    active: bool,
    ended: bool,
    last_seen: Vec2,
    last_pos: Vec2,
    unseen: u32,
    /// Seconds in a row the engine had it gathering something other than its target (it
    /// retargets a hunter that cannot reach its prey to the nearest animal).
    wrong: u32,
    push: Push,
    /// The target's walk to its drop site, refreshed every few seconds: a point about 3
    /// tiles along it (where to push towards) and its length.
    way: Option<(Vec2, f32)>,
    way_t: u32,
    way_from: Vec2,
    /// While pushing: the target's A* walk home, found once when the push starts and kept
    /// (found again only if the gazelle strays 3 tiles off it), so the push direction does
    /// not jump as a fresh path picks neighbouring tiles.
    path: Vec<Vec2>,
    /// A villager the engine left standing (it gives up on long walks round water): led
    /// along the full path, then given its order again.
    route: Vec<Vec2>,
    route_end: Option<RouteEnd>,
    still: u32,
    route_still: u32,
    prev_pos: Vec2,
    prev_carry: f32,
    delivered: f32,
    secs: f32,
    /// Why the slot ended (`HuntCtl`).
    end: Option<HuntEnd>,
}

/// Why a hunter's job on its gazelle ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HuntEnd {
    /// Carcass eaten up and delivered.
    Finished,
    /// Not seen for 30 s at the last seen spot, or the engine kept it on other food, or stuck.
    Lost,
    /// Cornered too far from home: left.
    Dropped,
    /// The villager died.
    Dead,
}

#[derive(Clone, Copy)]
enum RouteEnd {
    Drop(EntityId),
    Gather,
}

#[derive(Clone)]
struct One {
    world: World,
    slots: Vec<Slot>,
    tc: Vec2,
    t: u32,
    ret: f32,
    rng: Rng,
    oc: GroupOutcome,
    /// Stops for hunters that ended, sent with the next step's commands so they do not
    /// go on to other animals.
    stops: Vec<EntityId>,
}

impl One {
    fn reset(&mut self, templates: &[World]) {
        let mut w = templates[self.rng.below(templates.len())].clone();
        w.retain_entities(|e| !(e.owner == me() && e.kind == UnitKind::Villager));
        self.tc = w.entities.iter().find(|e| e.owner == me() && e.kind == UnitKind::TownCenter).map_or(Vec2::ZERO, |e| e.pos);
        let (mw, mh) = (w.map.width as f32, w.map.height as f32);
        let inside = |p: Vec2| p.clamp(Vec2::splat(4.0), Vec2::new(mw - 4.0, mh - 4.0));
        let ang = self.rng.range(0.0, std::f32::consts::TAU);
        let herd = open_tile_near(&w, inside(self.tc + Vec2::new(ang.cos(), ang.sin()) * self.rng.range(12.0, 27.0)));
        let n = 4 + self.rng.below(4);
        let mut gz = Vec::new();
        for _ in 0..n {
            let at = open_tile_near(&w, herd);
            gz.push(w.spawn_entity(PlayerId::GAIA, UnitKind::Gazelle, at, 0, 1.0, (at.x as i32, at.y as i32)));
        }
        let mut pit = false;
        if self.rng.below(2) == 0 {
            let a = self.rng.range(0.0, std::f32::consts::TAU);
            let spot = herd + Vec2::new(a.cos(), a.sin()) * self.rng.range(3.0, 16.0);
            if let Some(tile) = free_spot(&w, UnitKind::StoragePit, spot, 5) {
                let (fw, fh) = UnitKind::StoragePit.footprint();
                w.map.set_building_footprint(tile, (fw, fh), UnitKind::StoragePit, true);
                let pos = Vec2::new(tile.0 as f32 + fw as f32 * 0.5, tile.1 as f32 + fh as f32 * 0.5);
                w.spawn_entity(me(), UnitKind::StoragePit, pos, 0, 1.0, tile);
                pit = true;
            }
        }
        let hunters = 1 + self.rng.below(SLOTS);
        let mode = self.rng.below(20);
        let mode = if mode < 5 { 0 } else if mode < 12 { 1 } else { 2 };
        let together = self.rng.below(3) == 0;
        let first = self.rng.below(n);
        self.slots = vec![Slot::default(); SLOTS];
        for s in 0..hunters {
            let a = self.rng.range(0.0, std::f32::consts::TAU);
            let at = open_tile_near(&w, inside(self.tc + Vec2::new(a.cos(), a.sin()) * self.rng.range(2.0, 20.0)));
            let vil = w.spawn_entity(me(), UnitKind::Villager, at, 0, 1.0, (at.x as i32, at.y as i32));
            let g = match mode {
                0 => gz[first],
                1 => gz[(first + s) % n],
                _ => gz[self.rng.below(n)],
            };
            let gp = w.entity(g).unwrap().pos;
            self.slots[s] = Slot {
                vil: Some(vil),
                target: Some(g),
                join: if together || s == 0 { 0 } else { self.rng.below(60) as u32 },
                last_seen: gp,
                last_pos: gp,
                ..Default::default()
            };
        }
        self.oc = GroupOutcome { hunters, mode: mode as u8, pit, ..Default::default() };
        self.world = w;
        self.stops.clear();
        self.t = 0;
        self.ret = 0.0;
        self.activate();
        self.refresh_ways();
    }

    /// Refreshes each hunter's `way` (the target's walk home) when it is older than 3 s or
    /// the target moved.
    fn refresh_ways(&mut self) {
        for s in 0..SLOTS {
            let live = self.target_idx(s).filter(|&i| {
                let t = &self.world.entities[i];
                self.slots[s].active && !t.is_carcass && !t.is_dying() && self.world.shown_to(me(), i)
            });
            let Some(i) = live else {
                self.slots[s].way = None;
                continue;
            };
            let tp = self.world.entities[i].pos;
            if self.slots[s].push.on {
                // Found again every second: a mate's villager can scare the gazelle off it.
                // In `spot` mode, reuse the path unless empty, >= 3 s old, or >= 3 tiles off it.
                if !self.spot(s)
                    || self.slots[s].path.is_empty()
                    || self.t >= self.slots[s].way_t + 3
                    || along(&self.slots[s].path, tp).0 >= 3.0
                {
                    self.slots[s].path = drop_route(&self.world, tp).map_or(Vec::new(), |(_, p, _)| std::iter::once(tp).chain(p).collect());
                    self.slots[s].way_t = self.t;
                    self.slots[s].way_from = tp;
                    if std::env::var("ROUTE_CMP").is_ok() {
                        let g = gazelle_route(&self.world, tp).unwrap_or_default();
                        let p = &self.slots[s].path;
                        let brg = |q: &[Vec2]| if q.len() >= 2 { let d = point_at(q, 3.0) - tp; d.y.atan2(d.x).to_degrees() } else { f32::NAN };
                        eprintln!("t{} slot{s} gazelle {tp:?}: drop_route len {:.1} bearing {:.0} | gazelle_route len {:.1} bearing {:.0}", self.t, polyline_len(p), brg(p), polyline_len(&g), brg(&g));
                    }
                }
                let path = &self.slots[s].path;
                self.slots[s].way = (path.len() >= 2).then(|| {
                    let (off, at) = along(path, tp);
                    (point_at(path, at + 3.0), off + polyline_len(path) - at)
                });
                continue;
            }
            self.slots[s].path.clear();
            let sl = &self.slots[s];
            if sl.way.is_some() && self.t < sl.way_t + 3 && tp.distance(sl.way_from) < 1.5 {
                continue;
            }
            let way = drop_route(&self.world, tp).map(|(_, path, len)| {
                let ahead = path.iter().copied().find(|q| q.distance(tp) >= 3.0).or(path.last().copied()).unwrap_or(tp);
                (ahead, len)
            });
            let sl = &mut self.slots[s];
            sl.way = way;
            sl.way_t = self.t;
            sl.way_from = tp;
        }
    }

    fn activate(&mut self) {
        for s in &mut self.slots {
            if s.vil.is_some() && !s.active && !s.ended && s.join <= self.t {
                s.active = true;
            }
        }
    }

    /// Another hunter is pushing slot `s`'s target: one pusher per gazelle (two push it
    /// sideways). Slots take turns in index order, so on a tie the lower one keeps it.
    fn mate_pushing(&self, s: usize) -> bool {
        let me = &self.slots[s];
        (0..SLOTS).any(|o| o != s && self.slots[o].active && self.slots[o].target == me.target && self.slots[o].push.on)
    }

    /// (villager, target, where to push it towards, its walk home) while slot `s`'s target
    /// can be pushed.
    fn push_geo(&self, s: usize) -> Option<(Vec2, Vec2, Vec2, f32)> {
        if !self.push_live(s) {
            return None;
        }
        let v = self.world.entity(self.slots[s].vil?)?.pos;
        let t = self.world.entities[self.target_idx(s)?].pos;
        let (d, len) = self.slots[s].way?;
        Some((v, t, d, len))
    }

    /// Every live gazelle other than slot `s`'s own target: walking past any of them in
    /// sight would make it bolt.
    fn other_gazelles(&self, s: usize) -> Vec<Vec2> {
        let own = self.slots[s].target;
        self.world
            .entities
            .iter()
            .filter(|g| g.kind == UnitKind::Gazelle && Some(g.id) != own && !g.is_carcass && !g.is_dying() && g.hp > 0.0)
            .map(|g| g.pos)
            .collect()
    }

    /// A walk from `v` towards `dest` for slot `s` that keeps out of every gazelle's sight
    /// (its own target too), as a Move to the point 2 tiles along the shortest such walk.
    /// A `dest` in a gazelle's sight becomes the spot 3 tiles out from it on `v`'s side.
    /// The plain Move when there is no such walk.
    fn sneak_move(&self, s: usize, id: EntityId, v: Vec2, dest: Vec2) -> Command {
        let mut scary = self.other_gazelles(s);
        if let Some(t) = self.target_idx(s).map(|i| &self.world.entities[i]).filter(|t| !t.is_carcass && !t.is_dying()) {
            scary.push(t.pos);
        }
        let goal = match scary.iter().find(|g| g.distance(dest) < SIGHT_CLEAR) {
            Some(&g) => g + (v - g).normalize_or(Vec2::X) * 3.0,
            None => dest,
        };
        let step = (walk_mask(&self.world, goal) && v.distance(goal) > 0.7)
            .then(|| sneak_route(&self.world, v, goal, &scary))
            .flatten()
            .map(|path| point_at(&std::iter::once(v).chain(path).collect::<Vec<_>>(), 2.0));
        Command::Move { units: vec![id], target: step.unwrap_or(dest) }
    }

    fn mates_targets(&self, s: usize) -> Vec<Vec2> {
        (0..SLOTS)
            .filter(|&o| o != s && self.slots[o].active && self.slots[o].target != self.slots[s].target)
            .filter_map(|o| self.target_idx(o))
            .map(|i| &self.world.entities[i])
            .filter(|g| !g.is_carcass && !g.is_dying())
            .map(|g| g.pos)
            .collect()
    }

    /// Picks how slot `s`'s villager pushes (`shoot` false) or shoots (`shoot` true) its
    /// gazelle by trying each way in the engine. A way is a side of the gazelle
    /// (`PLAN_ANGLES` directions; for pushing also how near to stand, `PLAN_RADII`): walk
    /// round out of every gazelle's sight to `STAGE` tiles out on that side, then step in to
    /// push, or shoot from there (`push_move`). Each way runs on a clone of the world until
    /// `PLAN_AFTER` seconds after it got round (or, pushing, until the gazelle is home; a
    /// spear, until the gazelle it hit stops running; shooting, until it is dead); a way the villager cannot get round for (it stops
    /// moving for 2 s first) is left out. A way scores the gazelle's walk home at the end
    /// (0 if home), plus `SCARE_COST` per tile another hunter's gazelle ends farther from
    /// home than now, plus `LOST_COST` if the gazelle went out of sight. Returns the best way
    /// and its score (None: none), the gazelle's walk home now (`home_dist`), and whether any way
    /// keeping it in sight ends it nearer home than now; None when
    /// it has no walk home.
    fn plan_ways(&self, s: usize, shoot: bool) -> Option<(Option<(Plan, f32, Vec<Vec2>, f32)>, f32, bool, bool)> {
        let t0 = Instant::now();
        let r = self.plan_ways_inner(s, shoot);
        PLAN_NS[shoot as usize].fetch_add(t0.elapsed().as_nanos() as u64, Relaxed);
        PLAN_CALLS[shoot as usize].fetch_add(1, Relaxed);
        r
    }

    fn plan_ways_inner(&self, s: usize, shoot: bool) -> Option<(Option<(Plan, f32, Vec<Vec2>, f32)>, f32, bool, bool)> {
        let vid = self.slots[s].vil?;
        let ti = self.target_idx(s)?;
        let gid = self.world.entities[ti].id;
        let t = self.world.entities[ti].pos;
        let target = self.slots[s].target?;
        let len_of = |w: &World, p: Vec2| if is_home(w, p) { Some(0.0) } else { home_dist(w, p) };
        let now = len_of(&self.world, t)?;
        // Only the gazelles other hunters are after: the rest of the herd running is no loss.
        let others: Vec<EntityId> = (0..SLOTS)
            .filter(|&o| o != s && self.slots[o].active)
            .filter_map(|o| self.target_idx(o))
            .map(|i| &self.world.entities[i])
            .filter(|g| g.id != gid && !g.is_carcass && !g.is_dying() && g.hp > 0.0)
            .map(|g| g.id)
            .collect();
        // How far the other hunters' gazelles are from home: pushing one's own gazelle must
        // not push a mate's away.
        let mates = |w: &World| -> Vec<f32> { others.iter().map(|&o| w.entity(o).filter(|e| !e.is_carcass).and_then(|e| len_of(w, e.pos)).unwrap_or(0.0)).collect() };
        let mates_now = mates(&self.world);
        let radii: &[f32] = if shoot { &[STAGE] } else { &PLAN_RADII };
        let mut ways: Vec<(f32, u32)> = radii.iter().flat_map(|&r| (0..PLAN_ANGLES).map(move |k| (r, k))).collect();
        let n_ways = ways.len();
        let all_ways = ways.clone();
        let fast = plan_fast() != PlanFast::Off;
        // A gazelle not yet hit can also be pushed by one spear from each side (`Plan::spear`;
        // radius 0 marks these ways). Always all tried: the learnt planner does not rank them.
        let unhit = |w: &World| w.entity(gid).is_some_and(|g| !g.is_carcass && g.hp >= g.max_hp);
        let spears: Vec<(f32, u32)> = if !fast && !shoot && unhit(&self.world) { (0..PLAN_ANGLES).map(|k| (0.0, k)).collect() } else { Vec::new() };
        // The learnt planner picks which ways are worth trying (not while recording: the
        // data needs every way).
        let mut slot_of: Vec<usize> = (0..n_ways).collect();
        if let Some((net, k)) = plan_net().filter(|_| !RECORDING.load(Relaxed)) {
            let (g, l) = net.forward(&self.plan_features(s, shoot, now));
            slot_of.sort_by(|&a, &b| (l[a] <= 0.0).cmp(&(l[b] <= 0.0)).then(g[a].total_cmp(&g[b])));
            if *k == 0 {
                let w = slot_of[0];
                if l[w] <= 0.0 {
                    return Some((None, now, false, false));
                }
                let (r, k_angle) = all_ways[w];
                let v0 = self.world.entity(vid)?.pos;
                let dir = Vec2::from_angle(k_angle as f32 * std::f32::consts::TAU / PLAN_ANGLES as f32);
                let deadline = ((v0.distance(t) + 8.0) / 0.7).ceil() as u32 + 4;
                let plan = Plan { dir, r, staged: false, after: 0, age: 0, deadline, still: 0, last: v0, spear: false, hit: false };
                let pred_end = (now + g[w]).max(0.0);
                let nearer = g[w] < 0.0;
                return Some((Some((plan, pred_end, Vec::new(), pred_end)), now, nearer, false));
            }
            slot_of.truncate(*k);
            ways = slot_of.iter().map(|&w| all_ways[w]).collect();
        }
        // A way run on a clone of `base` (`left` seconds of the episode left): its plan, score,
        // walk home, lost cost, the gazelle each second, and the world at the end.
        // The tries run on rayon threads: they act for this caller's player (`me` is per thread).
        let player = me();
        let run_as = |base: &World, left: u32, &(r, k): &(f32, u32)| -> Option<Try> {
                let v0 = base.entity(vid)?.pos;
                let t = base.entity(gid)?.pos;
                let dir = Vec2::from_angle(k as f32 * std::f32::consts::TAU / PLAN_ANGLES as f32);
                let spear = r == 0.0;
                let mut plan = Plan { dir, r, staged: false, after: 0, age: 0, deadline: 0, still: 0, last: v0, spear, hit: false };
                let hp0 = base.entity(gid)?.hp;
                let mut w = base.clone();
                let mut sec = 0;
                let mut last = v0;
                let mut still = 0;
                let mut traj = vec![t];
                // Bounded only by the episode's end.
                while sec < left {
                    let was = plan.staged;
                    let Some(q) = push_move(&w, vid, gid, &mut plan) else { break };
                    if plan.staged && !was {
                        plan.deadline = sec + 2;
                    }
                    let cmd = if plan.staged && (shoot || spear) {
                        if was || plan.hit { vec![] } else { vec![(me(), Command::Gather { units: vec![vid], target })] }
                    } else {
                        vec![(me(), Command::Move { units: vec![vid], target: q })]
                    };
                    let mut stop = false;
                    for f in 0..30 {
                        let halt = [(me(), Command::Stop { units: vec![vid] })];
                        w.step(if f == 0 { &cmd } else if stop { &halt } else { &[] });
                        stop = false;
                        // One spear only: stop the thrower the frame after it hits (as
                        // `HuntGroup::step` does when carrying it out).
                        if spear && !plan.hit && w.entity(gid).is_some_and(|g| g.hp < hp0) {
                            plan.hit = true;
                            stop = true;
                        }
                    }
                    sec += 1;
                    let g = w.entity(gid);
                    traj.push(g.map_or(*traj.last().unwrap(), |g| g.pos));
                    if shoot && g.is_none_or(|g| g.is_carcass || g.is_dying()) {
                        break;
                    }
                    if !shoot && g.is_some_and(|g| is_home(&w, g.pos)) {
                        break;
                    }
                    // A spear's way ends when the gazelle it hit stops running.
                    if plan.hit && traj.len() >= 2 && traj[traj.len() - 1].distance(traj[traj.len() - 2]) < 0.1 {
                        break;
                    }
                    if plan.staged {
                        plan.after += 1;
                        if plan.after >= PLAN_AFTER {
                            break;
                        }
                    } else {
                        let p = w.entity(vid).map_or(last, |e| e.pos);
                        still = if p.distance(last) < 0.1 { still + 1 } else { 0 };
                        last = p;
                        if still >= 2 {
                            break;
                        }
                    }
                }
                TRIES.fetch_add(1, Relaxed);
                TRY_SECS.fetch_add(sec as u64, Relaxed);
                if !plan.staged || (spear && !plan.hit) {
                    return None;
                }
                let i = w.entity_index(gid)?;
                let len = len_of(&w, w.entities[i].pos)?;
                let lost = if w.entities[i].is_carcass || w.shown_to(me(), i) { 0.0 } else { LOST_COST };
                let scare: f32 = mates(&w).iter().zip(&mates_now).map(|(a, b)| (a - b).max(0.0)).sum();
                if std::env::var("PLAN_DEBUG2").is_ok() {
                    eprintln!("   way {dir:?} r {r} shoot {shoot} secs {sec} len {len:.2} scare {scare:.2} lost {lost}");
                }
                let end = len + lost + SCARE_COST * scare;
                Some(Try { plan, score: end, end, len, lost, traj, secs: sec, world: w })
        };
        let run = |base: &World, left: u32, wy: &(f32, u32)| crate::envs::hunt::as_player(player, || run_as(base, left, wy));
        let left = MAX_DECISIONS.saturating_sub(self.t);
        // Each way on its own clone, in parallel (sequentially in fast mode to avoid
        // nested rayon overhead); results are taken in order, so the pick is deterministic.
        let mut tried: Vec<Option<Try>> = if fast {
            ways.iter().map(|wy| run(&self.world, left, wy)).collect()
        } else {
            ways.par_iter().map(|wy| run(&self.world, left, wy)).collect()
        };
        let spear_tried: Vec<Option<Try>> = if spears.is_empty() {
            Vec::new()
        } else {
            spears.par_iter().map(|wy| run(&self.world, left, wy)).collect()
        };
        let gets_nearer = |x: &Try| x.lost == 0.0 && x.len < now;
        // Only the learnt planner's best were tried and none gets the gazelle nearer home:
        // try the rest too before that counts (it may make the gazelle cornered; a shooting
        // pick makes nothing cornered).
        if !fast && !shoot && slot_of.len() < n_ways && !tried.iter().flatten().any(gets_nearer) {
            let rest: Vec<(f32, u32)> = (0..n_ways).filter(|w| !slot_of.contains(w)).map(|w| all_ways[w]).collect();
            tried.extend(rest.par_iter().map(|wy| run(&self.world, left, wy)).collect::<Vec<_>>());
        }
        if RECORDING.load(Relaxed) {
            let mut row = self.plan_features(s, shoot, now);
            debug_assert_eq!(tried.len(), n_ways);
            row.extend((0..WAYS).map(|w| tried.get(w).and_then(|x| x.as_ref()).map_or(f32::NAN, |x| x.score - now)));
            RECORD.lock().unwrap().extend(row);
        }
        tried.extend(spear_tried);
        let mut best: Option<(Plan, f32, Vec<Vec2>, f32)> = None;
        let mut nearer = false;
        let mut back = false;
        for x in tried.iter().flatten() {
            nearer |= gets_nearer(x);
            if best.as_ref().is_none_or(|b| x.score < b.1) {
                best = Some((Plan { staged: false, after: 0, hit: false, ..x.plan }, x.score, x.traj.clone(), x.end));
            }
        }
        // No way gets it nearer: look two ways ahead. From where each way leaves the gazelle
        // (in sight), try the ways again (the learnt planner's best, when set); take the first
        // way of the pair that ends it nearest home, if that is nearer than now (a step back
        // for two forward). Its score is the pair's.
        if !fast && !shoot && !nearer {
            let firsts: Vec<&Try> = tried.iter().flatten().filter(|x| x.lost == 0.0).collect();
            let seconds = |x: &Try| -> Vec<(f32, u32)> {
                match plan_net() {
                    Some((net, k)) => {
                        let (g, l) = net.forward(&self.plan_features_in(&x.world, s, false, x.len));
                        let mut o: Vec<usize> = (0..n_ways).collect();
                        o.sort_by(|&a, &b| (l[a] <= 0.0).cmp(&(l[b] <= 0.0)).then(g[a].total_cmp(&g[b])));
                        o.truncate(*k);
                        o.iter().map(|&w| all_ways[w]).collect()
                    }
                    None => all_ways.clone(),
                }
            };
            let pairs: Vec<(usize, (f32, u32))> = firsts.iter().enumerate().flat_map(|(i, x)| seconds(x).into_iter().map(move |wy| (i, wy))).collect();
            let ends: Vec<Option<(usize, f32, f32, f32)>> = pairs
                .par_iter()
                .map(|&(i, wy)| {
                    let x = firsts[i];
                    run(&x.world, left.saturating_sub(x.secs), &wy).filter(|y| y.lost == 0.0).map(|y| (i, y.len, y.score, y.end))
                })
                .collect();
            if let Some(&(i, len2, score2, end2)) = ends.iter().flatten().filter(|e| e.1 < now).min_by(|a, b| a.2.total_cmp(&b.2)) {
                let x = firsts[i];
                debug_log(|| format!("t{} slot{s} two ways ahead: {:?} r {} first to {:.2}, then {len2:.2} (now {now:.2})", self.t, x.plan.dir, x.plan.r, x.len));
                nearer = true;
                back = true;
                best = Some((Plan { staged: false, after: 0, hit: false, ..x.plan }, score2, x.traj.clone(), end2));
            }
        }
        if std::env::var("PLAN_DEBUG").is_ok() {
            eprintln!("t{} slot{s} shoot {shoot} t {t:?} now {now:.2} best {:?}", self.t, best.as_ref().map(|b| (b.0.dir, b.0.r, b.1)));
        }
        Some((best, now, nearer, back))
    }

    /// What the planner sees at a pick for slot `s` (`FEATURES` numbers, tiles / 10 for
    /// positions, all relative to the gazelle): shooting or pushing; its walk home now; where
    /// its villager is; points 1, 2, 4, 8 tiles along its walk home (`drop_route`); the
    /// gazelle's place within its tile; then four `PLAN_GRID`×`PLAN_GRID` maps centred on its tile:
    /// tiles one can walk on, gazelles alive, other villagers, and the gazelles other
    /// hunters are after.
    fn plan_features(&self, s: usize, shoot: bool, now: f32) -> Vec<f32> {
        self.plan_features_in(&self.world, s, shoot, now)
    }

    /// `plan_features` as seen in world `w` (a clone during a try).
    fn plan_features_in(&self, w: &World, s: usize, shoot: bool, now: f32) -> Vec<f32> {
        let ti = self.slots[s].target.and_then(|id| w.entity_index(id)).unwrap();
        let t = w.entities[ti].pos;
        let v = self.slots[s].vil.and_then(|id| w.entity(id)).map_or(t, |e| e.pos);
        let mut f = vec![shoot as u8 as f32, now / 10.0, (v.x - t.x) / 10.0, (v.y - t.y) / 10.0];
        let path: Vec<Vec2> = drop_route(w, t).map(|(_, p, _)| std::iter::once(t).chain(p).collect()).unwrap_or_else(|| vec![t]);
        for d in [1.0, 2.0, 4.0, 8.0] {
            let q = point_at(&path, d);
            f.extend([(q.x - t.x) / 10.0, (q.y - t.y) / 10.0]);
        }
        f.extend([t.x - t.x.floor() - 0.5, t.y - t.y.floor() - 0.5]);
        let (cx, cy) = (t.x.floor() as i32, t.y.floor() as i32);
        let h = PLAN_GRID / 2;
        let cell = |p: Vec2| {
            let (x, y) = (p.x.floor() as i32 - cx + h, p.y.floor() as i32 - cy + h);
            (x >= 0 && y >= 0 && x < PLAN_GRID && y < PLAN_GRID).then_some((y * PLAN_GRID + x) as usize)
        };
        let n = (PLAN_GRID * PLAN_GRID) as usize;
        let mut maps = vec![0.0f32; 4 * n];
        for y in 0..PLAN_GRID {
            for x in 0..PLAN_GRID {
                maps[(y * PLAN_GRID + x) as usize] = w.map.is_walkable(cx - h + x, cy - h + y) as u8 as f32;
            }
        }
        let mates: Vec<EntityId> = (0..SLOTS).filter(|&o| o != s && self.slots[o].active).filter_map(|o| self.slots[o].target).collect();
        let me = self.slots[s].vil;
        for e in &w.entities {
            let Some(c) = cell(e.pos) else { continue };
            if e.kind == UnitKind::Gazelle && !e.is_carcass && !e.is_dying() && e.hp > 0.0 && e.id != w.entities[ti].id {
                maps[n + c] += 1.0;
                if mates.contains(&e.id) {
                    maps[3 * n + c] += 1.0;
                }
            }
            if e.owner == crate::envs::hunt::me() && e.kind == UnitKind::Villager && Some(e.id) != me {
                maps[2 * n + c] += 1.0;
            }
        }
        f.extend(maps);
        debug_assert_eq!(f.len(), FEATURES);
        f
    }

    /// Diagnostic (`shot_stats`): why a live gazelle starts being shot.
    fn count_shot(&self, s: usize) {
        let Some(i) = self.target_idx(s) else { return };
        let t = &self.world.entities[i];
        if t.is_carcass || t.is_dying() || t.hp <= 0.0 {
            return;
        }
        let sl = &self.slots[s];
        // Home: at a drop, or within `SPOT_HOME` of one (by the walk, or straight when no
        // walk is kept: the full planner keeps none once the gazelle is home).
        let k = if is_home(&self.world, t.pos)
            || sl.way.is_some_and(|w| w.1 <= spot_home_at())
            || (sl.way.is_none() && home_gap(&self.world, t.pos) <= spot_home_at())
        {
            0
        } else if sl.push.gave_up {
            if sl.cornered { 2 } else { 1 }
        } else if sl.way.is_none() {
            3
        } else {
            4
        };
        SHOTS[k].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// Slot `s` is pushed by the `spot` rule (not handed to the full planner, `Slot::full`).
    fn spot(&self, s: usize) -> bool {
        plan_fast() == PlanFast::Spot && !self.slots[s].full
    }

    fn spot_home(&self, s: usize) -> bool {
        self.spot(s)
            && (self.slots[s].push.gave_up || self.slots[s].way.is_some_and(|w| w.1 <= spot_home_at()))
    }

    /// Slot `s`'s gazelle is alive and in sight, farther than `HOME_AT` from home.
    fn not_home(&self, s: usize) -> bool {
        if self.spot_home(s) {
            return false;
        }
        self.target_idx(s).is_some_and(|i| {
            let t = &self.world.entities[i];
            !t.is_carcass && !t.is_dying() && t.hp > 0.0 && self.slots[s].way.is_some() && !is_home(&self.world, t.pos)
        })
    }

    /// Slot `s`'s villager is shooting (gathering) its own target.
    fn shooting(&self, s: usize) -> bool {
        let target = self.slots[s].target;
        self.slots[s].vil.and_then(|id| self.world.entity(id)).is_some_and(|e| matches!(e.state, EntityState::Gather { target: g, .. } if Some(g) == target))
    }

    /// Slot `s`'s gazelle is alive, in sight and home.
    fn home_live(&self, s: usize) -> bool {
        self.target_idx(s).is_some_and(|i| {
            let t = &self.world.entities[i];
            !t.is_carcass && !t.is_dying() && t.hp > 0.0 && self.world.shown_to(me(), i) && is_home(&self.world, t.pos)
        })
    }

    /// The gazelle is home: pick the way to shoot it (`plan_ways`) and take its first step;
    /// with no way found, shoot from where the villager is.
    fn start_shooting(&mut self, s: usize) -> Option<Command> {
        self.slots[s].shoot = self.plan_ways(s, true).and_then(|(best, _, _, _)| best).map(|b| b.0);
        if self.slots[s].shoot.is_none() {
            return Some(Command::Gather { units: vec![self.slots[s].vil?], target: self.slots[s].target? });
        }
        self.continue_shooting(s)
    }

    /// This second of the way of shooting being carried out: walk round (sneaking) to its
    /// side, then shoot; dropped (shoot from where it is) when it falls behind the try, as
    /// a way of pushing is.
    fn continue_shooting(&mut self, s: usize) -> Option<Command> {
        let Some(mut plan) = self.slots[s].shoot else { return self.start_shooting(s) };
        let vid = self.slots[s].vil?;
        let target = self.slots[s].target?;
        let gid = self.world.entities[self.target_idx(s)?].id;
        let v = self.world.entity(vid)?.pos;
        let shoot_now = Command::Gather { units: vec![vid], target };
        let Some(q) = push_move(&self.world, vid, gid, &mut plan) else {
            self.slots[s].shoot = None;
            return Some(shoot_now);
        };
        plan.age += 1;
        plan.still = if v.distance(plan.last) < 0.1 { plan.still + 1 } else { 0 };
        plan.last = v;
        if plan.staged || plan.age > plan.deadline || plan.still >= 2 {
            self.slots[s].shoot = None;
            return Some(shoot_now);
        }
        self.slots[s].shoot = Some(plan);
        Some(Command::Move { units: vec![vid], target: q })
    }

    /// No way of pushing gets slot `s`'s gazelle home (`why`). Before leaving it, try
    /// shooting it from each side (`plan_ways`): if one ends with the gazelle (or its carcass)
    /// home, shoot from there (the first step's order); else the hunter is cornered.
    fn cornered(&mut self, s: usize, why: &str) -> Option<Command> {
        let sl = &mut self.slots[s];
        sl.push.on = false;
        sl.plan = None;
        sl.hold = false;
        sl.no_gain = 0;
        sl.step_back = false;
        sl.back_from = None;
        sl.picked_at = None;
        if let Some((Some((plan, _, _, end)), _, _, _)) = self.plan_ways(s, true)
            && end <= 0.0
        {
            debug_log(|| format!("t{} slot{s} push ends: cornered ({why}), but shot from a side it ends home", self.t));
            self.slots[s].shoot = Some(plan);
            return self.continue_shooting(s);
        }
        let sl = &mut self.slots[s];
        sl.push.gave_up = true;
        sl.cornered = true;
        debug_log(|| format!("t{} slot{s} push ends: cornered ({why})", self.t));
        None
    }

    /// Slot `s`'s villager is looking for other food (the engine's `enter_gather_search`,
    /// target 0, after failing to walk to its target) while its own carcass still has food.
    fn no_room(&self, s: usize) -> bool {
        let carcass = self.target_idx(s).is_some_and(|i| self.world.entities[i].is_carcass) && !self.exhausted(s);
        carcass && self.slots[s].vil.and_then(|id| self.world.entity(id)).is_some_and(|e| matches!(e.state, EntityState::Gather { target: EntityId(0), .. }))
    }

    /// Slot `s`'s villager is shooting its gazelle while it is not home.
    fn shooting_away(&self, s: usize) -> bool {
        self.shooting(s) && self.not_home(s)
    }

    fn target_idx(&self, s: usize) -> Option<usize> {
        self.slots[s].target.and_then(|id| self.world.entity_index(id))
    }

    fn exhausted(&self, s: usize) -> bool {
        self.target_idx(s).is_none_or(|i| {
            let e = &self.world.entities[i];
            // A carcass eaten up stays a while with `is_carcass` cleared; a live animal has its
            // full food.
            e.resource_left <= 0.0
        })
    }

    /// The target can be pushed: alive, in sight, has a walk home, nobody else pushes it.
    fn push_live(&self, s: usize) -> bool {
        self.target_idx(s).is_some_and(|i| {
            let t = &self.world.entities[i];
            !self.slots[s].push.gave_up
                && !self.mate_pushing(s)
                && !t.is_carcass
                && !t.is_dying()
                && self.world.shown_to(me(), i)
                && self.slots[s].way.is_some()
        })
    }

    /// Worth starting a push: as `push_live`, and farther than `HOME_AT` from home.
    fn push_wanted(&self, s: usize) -> bool {
        if self.spot(s) {
            return self.push_live(s) && !self.spot_home(s);
        }
        self.push_live(s) && self.target_idx(s).is_some_and(|i| !is_home(&self.world, self.world.entities[i].pos))
    }

    /// While slot `s` is led along a route: the order for this step (the next waypoint,
    /// then the order it had), which replaces the policy's action.
    fn follow_route(&mut self, s: usize) -> Option<Command> {
        let id = self.slots[s].vil?;
        let pos = self.world.entity(id)?.pos;
        let sl = &mut self.slots[s];
        while sl.route.first().is_some_and(|q| q.distance(pos) < 1.0) {
            sl.route.remove(0);
        }
        if let Some(&q) = sl.route.first() {
            return Some(Command::Move { units: vec![id], target: q });
        }
        match sl.route_end.take()? {
            RouteEnd::Drop(d) => Some(Command::DropOff { units: vec![id], dropoff: d }),
            RouteEnd::Gather => sl.target.map(|t| Command::Gather { units: vec![id], target: t }),
        }
    }

    /// After a step: notices a villager the engine leaves standing while it should walk
    /// (carrying meat home, or back to its carcass) and gives it a route. True when there
    /// is no way there at all (the hunt is lost).
    fn watch_stuck(&mut self, s: usize) -> bool {
        let Some(e) = self.slots[s].vil.and_then(|id| self.world.entity(id)) else { return false };
        let (pos, state) = (e.pos, e.state.clone());
        let tpos = self.target_idx(s).map(|i| self.world.entities[i].pos);
        let sl = &self.slots[s];
        let moved = pos.distance(sl.prev_pos) > 0.05;
        let should_walk = match state {
            EntityState::ReturnResource { .. } => true,
            EntityState::Gather { target, .. } => Some(target) == sl.target && tpos.is_some_and(|t| t.distance(pos) > 1.5),
            _ => false,
        };
        let routing = !sl.route.is_empty() || sl.route_end.is_some();
        let still = if should_walk && !moved && !routing { sl.still + 1 } else { 0 };
        let mut lost = false;
        let mut route = None;
        if still >= 4 {
            route = match state {
                EntityState::ReturnResource { .. } => drop_route(&self.world, pos).map(|(d, path, _)| (path, RouteEnd::Drop(d))),
                _ => tpos.and_then(|t| {
                    let path = aoe_core::find_path(&self.world.map, pos, t, 20_000);
                    path.last().is_some_and(|q| q.distance(t) < 2.0).then_some((path, RouteEnd::Gather))
                }),
            };
            lost = route.is_none();
        }
        let sl = &mut self.slots[s];
        sl.prev_pos = pos;
        sl.still = if still >= 4 { 0 } else { still };
        if let Some((path, end)) = route {
            sl.route = densify(pos, &path, 3.0);
            sl.route_end = Some(end);
        }
        // Led along a route but not getting anywhere: give up.
        if routing && !moved {
            sl.route_still += 1;
            if sl.route_still >= 5 {
                sl.route.clear();
                sl.route_end = None;
                sl.route_still = 0;
                lost = true;
            }
        } else {
            sl.route_still = 0;
        }
        lost
    }

    fn command(&self, s: usize, a: usize) -> Option<Command> {
        let sl = &self.slots[s];
        if !sl.active {
            return None;
        }
        let id = sl.vil?;
        let e = self.world.entity(id)?;
        match a {
            0 => None,
            1..=8 => {
                let (dx, dy) = DIRS[a - 1];
                let dest = e.pos + Vec2::new(dx, dy).normalize() * STEP_TILES;
                if self.spot(s) {
                    Some(Command::Move { units: vec![id], target: dest })
                } else {
                    Some(self.sneak_move(s, id, e.pos, dest))
                }
            }
            9 => {
                if self.exhausted(s) {
                    return None;
                }
                // A live gazelle is shot only once it is home.
                if self.not_home(s) {
                    return None;
                }
                if self.spot(s) {
                    return Some(Command::Gather { units: vec![id], target: sl.target.unwrap() });
                }
                // Far from a live gazelle: sneak up to 3.5 tiles behind it (out of its and
                // the others' sight; a hit gazelle runs away from the hunter, so homewards),
                // then shoot (one already hit is chased straight).
                let t = self.target_idx(s).map(|i| &self.world.entities[i]).filter(|t| !t.is_carcass && !t.is_dying() && t.hp >= t.max_hp);
                if let Some(t) = t
                    && e.pos.distance(t.pos) > 4.0
                {
                    let back = sl.way.map_or(Vec2::ZERO, |(d, _)| (t.pos - d).normalize_or_zero());
                    let spot = [0.0f32, 0.35, -0.35, 0.7, -0.7, 1.2, -1.2]
                        .iter()
                        .map(|&o| t.pos + Vec2::from_angle(o).rotate(if back == Vec2::ZERO { (e.pos - t.pos).normalize_or(Vec2::X) } else { back }) * 3.5)
                        .find(|&q| walk_mask(&self.world, q))
                        .unwrap_or(t.pos);
                    // Already as near as the walk gets (a tree, or the spot in fog): shoot.
                    let mv = self.sneak_move(s, id, e.pos, spot);
                    if e.pos.distance(spot) > 1.0 && matches!(mv, Command::Move { target, .. } if target.distance(e.pos) > 0.5) {
                        return Some(mv);
                    }
                }
                Some(Command::Gather { units: vec![id], target: sl.target.unwrap() })
            }
            11 => (e.pos.distance(sl.last_seen) > 2.0).then(|| {
                if self.spot(s) {
                    Command::Move { units: vec![id], target: sl.last_seen }
                } else {
                    self.sneak_move(s, id, e.pos, sl.last_seen)
                }
            }),
            12 => {
                let i = self.target_idx(s)?;
                let t = &self.world.entities[i];
                if t.is_carcass || t.is_dying() || !self.world.shown_to(me(), i) {
                    return None;
                }
                let d = sl.way?.0;
                if self.spot(s) {
                    let mut spot = push_target_avoiding(&self.world, e.pos, t.pos, d, sl.push.side, &self.mates_targets(s)).map(|x| x.0).unwrap_or(t.pos);
                    // The engine does not move a unit to a point in its own tile: the order
                    // was given again every second and the villager stood twitching by the
                    // gazelle. Go on the same way into the next tile.
                    let tile = |q: Vec2| (q.x.floor() as i32, q.y.floor() as i32);
                    if tile(spot) == tile(e.pos) {
                        let dir = (spot - e.pos).normalize_or((t.pos - e.pos).normalize_or_zero());
                        spot = [1.2f32, 1.6, 2.0].iter().map(|&r| e.pos + dir * r).find(|&q| tile(q) != tile(e.pos) && walk_mask(&self.world, q)).unwrap_or(t.pos);
                    }
                    return Some(Command::Move { units: vec![id], target: spot });
                }
                // Carrying out a way of pushing; farther: sneak round behind it, or (nowhere
                // behind it to get to) nearer it, for the planner to take over.
                if sl.hold && sl.push.on {
                    return Some(Command::Move { units: vec![id], target: e.pos });
                }
                // A spear's way, round: throw (`HuntGroup::step` stops it the frame it hits);
                // hit: stand.
                if let Some(p) = sl.plan.filter(|p| p.spear && p.staged && sl.push.on) {
                    if p.hit {
                        return Some(Command::Move { units: vec![id], target: e.pos });
                    }
                    return (!self.shooting(s)).then_some(Command::Gather { units: vec![id], target: sl.target? });
                }
                let spot = match sl.plan_to {
                    Some(p) if sl.push.on && sl.plan.is_some() => p,
                    _ => match push_spot(&self.world, e.pos, t.pos, d, &self.mates_targets(s)) {
                        Some(p) => p,
                        None => return Some(self.sneak_move(s, id, e.pos, t.pos)),
                    },
                };
                if std::env::var("SPOT_DEBUG").is_ok() {
                    eprintln!("t{} slot{s} v {:?} t {:?} d {:?} spot {spot:?}", self.t, e.pos, t.pos, d);
                }
                Some(Command::Move { units: vec![id], target: spot })
            }
            _ => {
                if e.carry_amount <= 0.0 {
                    return None;
                }
                Some(Command::DropOff { units: vec![id], dropoff: drop_site(&self.world, e.pos)?.0 })
            }
        }
    }

    fn allowed(&self, s: usize, a: usize) -> bool {
        if a == 0 {
            return true;
        }
        if !self.slots[s].active {
            return false;
        }
        let Some(e) = self.slots[s].vil.and_then(|id| self.world.entity(id)) else { return false };
        match a {
            1..=8 => {
                let (dx, dy) = DIRS[a - 1];
                walk_mask(&self.world, e.pos + Vec2::new(dx, dy).normalize() * STEP_TILES)
            }
            11 => self.command(s, a).is_some(),
            12 => self.push_wanted(s) && self.command(s, a).is_some(),
            _ => match self.command(s, a) {
                None => false,
                Some(Command::DropOff { .. }) => true,
                Some(c) => self.world.check_command(me(), &c).is_some_and(|k| k.allowed()),
            },
        }
    }

    fn write(&self, s: usize, obs: &mut [f32], mask: &mut [bool]) {
        obs.fill(0.0);
        for a in 0..ACT {
            mask[a] = self.allowed(s, a);
        }
        let sl = &self.slots[s];
        if !sl.active {
            return;
        }
        let Some(e) = sl.vil.and_then(|id| self.world.entity(id)) else { return };
        let w = &self.world;
        let p = e.pos;
        let rel = |q: Vec2, sc: f32| ((q - p) / sc).clamp(Vec2::splat(-2.0), Vec2::splat(2.0));
        let put = |o: &mut [f32], k: usize, v: Vec2| {
            o[k] = v.x;
            o[k + 1] = v.y;
        };
        obs[0] = 1.0;
        put(obs, 1, rel(self.tc, 20.0));
        put(obs, 3, rel(sl.last_seen, 10.0));
        let ti = self.target_idx(s);
        let shown = ti.is_some_and(|i| w.shown_to(me(), i));
        if let Some(i) = ti {
            let t = &w.entities[i];
            obs[5] = t.is_carcass as u8 as f32;
            obs[6] = if t.is_carcass { t.resource_left / 150.0 } else { t.hp / t.max_hp.max(1.0) };
            if shown {
                put(obs, 7, (t.pos - sl.last_pos) / 3.0);
            }
        }
        if let Some((_, dp)) = drop_site(w, sl.last_seen) {
            put(obs, 9, rel(dp, 20.0));
        }
        if let Some((_, dp)) = drop_site(w, p) {
            put(obs, 11, rel(dp, 20.0));
        }
        obs[13] = e.carry_amount / 10.0;
        obs[14] = busy_with(&e.state, sl.target) as u8 as f32;
        obs[15] = matches!(e.state, EntityState::Move(_)) as u8 as f32;
        obs[16] = self.t as f32 / MAX_DECISIONS as f32;
        obs[17] = shown as u8 as f32;
        obs[18] = sl.push.on as u8 as f32;
        let mut others: Vec<usize> = (0..w.entities.len())
            .filter(|&i| {
                let g = &w.entities[i];
                g.kind == UnitKind::Gazelle && Some(g.id) != sl.target && !g.is_carcass && !g.is_dying() && w.shown_to(me(), i)
            })
            .collect();
        others.sort_by(|&a, &b| w.entities[a].pos.distance(sl.last_seen).total_cmp(&w.entities[b].pos.distance(sl.last_seen)));
        let mut k = BASE;
        for &i in others.iter().take(N_OTHER) {
            put(obs, k, rel(w.entities[i].pos, 10.0));
            obs[k + 2] = 1.0;
            k += 3;
        }
        // Other hunters, nearest first.
        let mut mates: Vec<(usize, f32)> = (0..SLOTS)
            .filter(|&o| o != s && self.slots[o].active)
            .filter_map(|o| self.slots[o].vil.and_then(|id| w.entity(id)).map(|q| (o, q.pos.distance(p))))
            .collect();
        mates.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut k = BASE + N_OTHER * 3;
        for &(o, _) in mates.iter().take(SLOTS - 1) {
            let q = w.entity(self.slots[o].vil.unwrap()).unwrap();
            put(obs, k, rel(q.pos, 10.0));
            obs[k + 2] = 1.0;
            obs[k + 3] = (self.slots[o].target == sl.target) as u8 as f32;
            obs[k + 4] = self.slots[o].push.on as u8 as f32;
            obs[k + 5] = (q.carry_amount > 0.0) as u8 as f32;
            k += 6;
        }
        let mut j = BASE + N_OTHER * 3 + (SLOTS - 1) * 6;
        let (cx, cy) = (p.x.floor() as i32, p.y.floor() as i32);
        for dy in -GRID..=GRID {
            for dx in -GRID..=GRID {
                obs[j] = walk_obs(w, cx + dx, cy + dy);
                j += 1;
            }
        }
        debug_assert_eq!(j, OBS);
    }

    /// Rewards per slot (0 for slots not hunting this step), slots that ended this step, and
    /// whether the episode is done.
    fn step(&mut self, acts: &[usize]) -> ([f32; SLOTS], [bool; SLOTS], bool) {
        let (cmds, mut throwing, was_active) = self.decide(acts);
        // STATE_DEBUG=slot,t0,t1: every frame of that slot's villager in those seconds.
        let sd: Option<(usize, u32, u32)> = std::env::var("STATE_DEBUG").ok().and_then(|v| {
            let x: Vec<u32> = v.split(',').filter_map(|p| p.parse().ok()).collect();
            (x.len() == 3).then(|| (x[0] as usize, x[1], x[2]))
        });
        let sd = sd.filter(|&(_, t0, t1)| self.t >= t0 && self.t <= t1);
        if let Some((s, _, _)) = sd {
            if let Some(id) = self.slots[s].vil {
                eprintln!("t{} slot{s} cmds {:?}", self.t, cmds.iter().filter(|c| format!("{:?}", c.1).contains(&format!("{id:?},")) || format!("{:?}", c.1).contains(&format!("{id:?}]"))).collect::<Vec<_>>());
            }
        }
        let mut stop: Vec<EntityId> = Vec::new();
        for k in 0..FRAME_SKIP {
            let any = !stop.is_empty();
            let halt = [(me(), Command::Stop { units: std::mem::take(&mut stop) })];
            self.world.step(if k == 0 { &cmds } else if any { &halt } else { &[] });
            stop.extend(self.hits(&mut throwing));

            if let Some((s, _, _)) = sd
                && let Some(e) = self.slots[s].vil.and_then(|id| self.world.entity(id))
            {
                eprintln!("  f{k} pos {:.2?} {:?} phase {:?} timer {:.2} carry {:.1} path {}", e.pos, e.state, e.gather_phase, e.action_timer, e.carry_amount, e.path.len());
            }
        }
        self.account(&was_active)
    }

    /// The commands of one decision (a second) from the slots' actions, the villagers
    /// throwing a spear's way with their gazelle's hp (`hits`), and which slots were active.
    fn decide(&mut self, acts: &[usize]) -> (Vec<(PlayerId, Command)>, Vec<(usize, f32)>, Vec<bool>) {
        let was_active: Vec<bool> = self.slots.iter().map(|s| s.active).collect();
        let mut cmds = Vec::new();
        if !self.stops.is_empty() {
            cmds.push((me(), Command::Stop { units: std::mem::take(&mut self.stops) }));
        }
        for s in 0..SLOTS {
            if !self.slots[s].active {
                continue;
            }
            if let Some(c) = self.follow_route(s) {
                self.slots[s].push.on = false;
                cmds.push((me(), c));
                continue;
            }
            // The engine found no way to its carcass (mates stand round it against a wall)
            // and has it look for other food: send it back to its carcass each second until
            // a mate's trip home frees a spot, or the carcass is eaten up.
            if self.no_room(s) {
                if self.target_idx(s).is_some_and(|i| self.world.shown_to(me(), i)) {
                    cmds.push((me(), Command::Gather { units: vec![self.slots[s].vil.unwrap()], target: self.slots[s].target.unwrap() }));
                } else {
                    cmds.push((me(), Command::Move { units: vec![self.slots[s].vil.unwrap()], target: self.slots[s].last_seen }));
                }
                continue;
            }
            let spot_mode = self.spot(s);
            let mut a = acts[s];
            // Home and about to be shot: the planner picks where from (and the shooting way
            // being carried out goes on), whatever the policy says.
            if !spot_mode && (self.slots[s].shoot.is_some() || (a == 9 && !self.shooting(s) && self.home_live(s))) {
                if let Some(c) = self.continue_shooting(s) {
                    cmds.push((me(), c));
                }
                continue;
            }
            // Being shot but no longer home (it ran when hit): push it back first; a mate
            // pushes it: stop shooting meanwhile.
            if self.shooting_away(s) {
                if self.push_live(s) {
                    a = 12;
                } else if let Some(id) = self.slots[s].vil {
                    cmds.push((me(), Command::Stop { units: vec![id] }));
                    continue;
                }
            }
            let geo = self.push_geo(s);
            let was_on = self.slots[s].push.on;
            let mut on = if spot_mode {
                self.slots[s].push.step_with(a, geo, spot_limits().0, f32::MAX, spot_limits().1)
            } else {
                self.slots[s].push.step_with(a, geo, u32::MAX, 0.0, u32::MAX)
            };
            // The rule's push stalled away from home: the full planner takes this gazelle on
            // (when the learnt planner is there to keep it cheap), the push going on.
            if spot_mode && !on && self.slots[s].push.gave_up && plan_net().is_some() && geo.is_some_and(|g| g.3 > spot_home_at()) {
                debug_log(|| format!("t{} slot{s} spot push stalled: the full planner takes over", self.t));
                SPOT_HANDED.fetch_add(1, Relaxed);
                let sl = &mut self.slots[s];
                sl.full = true;
                sl.push.gave_up = false;
                sl.path.clear();
                on = sl.push.step_with(12, geo, u32::MAX, 0.0, u32::MAX);
            }
            if !on {
                self.slots[s].plan = None;
                self.slots[s].no_gain = 0;
                self.slots[s].step_back = false;
                self.slots[s].back_from = None;
                self.slots[s].picked_at = None;
                self.slots[s].hold = false;
            }
            if on {
                let (v, t, d, len) = geo.unwrap();
                let _ = (v, t, d);
                // Home: shoot it.
                if spot_mode {
                    if len <= spot_home_at() || is_home(&self.world, t) {
                        self.slots[s].push.on = false;
                        self.slots[s].plan = None;
                        self.slots[s].no_gain = 0;
                        self.slots[s].step_back = false;
                        self.slots[s].back_from = None;
                        self.slots[s].picked_at = None;
                        self.slots[s].hold = false;
                        cmds.push((me(), Command::Gather { units: vec![self.slots[s].vil.unwrap()], target: self.slots[s].target.unwrap() }));
                        continue;
                    }
                } else if is_home(&self.world, t) {
                    self.slots[s].push.on = false;
                    self.slots[s].plan = None;
                    self.slots[s].no_gain = 0;
                    self.slots[s].step_back = false;
                    self.slots[s].back_from = None;
                    self.slots[s].picked_at = None;
                    self.slots[s].hold = false;
                    debug_log(|| format!("t{} slot{s} push ends: home, shooting", self.t));
                    if let Some(c) = self.start_shooting(s) {
                        cmds.push((me(), c));
                    }
                    continue;
                }
                if !spot_mode {
                    // Near enough for a way of pushing to play out within the look-ahead: carry
                    // one out, picking a new one when it is done. Farther: sneak round behind.
                    // (A way once picked is carried out even if getting round takes it farther.)
                    if self.slots[s].plan.is_none() && v.distance(t) > PLAN_NEAR {
                        self.slots[s].hold = false;
                    } else if self.slots[s].plan.is_none() && !(self.slots[s].hold && t != self.slots[s].gz_last) {
                        // The last way is carried out (or the wait is over: the gazelle stopped
                        // running). Did it really get the gazelle nearer home?
                        // A step back taken on purpose (two ways ahead, `plan_ways`) is not judged by
                        // itself: the way after it must get the gazelle nearer than before it.
                        let now = home_dist(&self.world, t);
                        let sl = &mut self.slots[s];
                        match (now, sl.picked_at) {
                            (Some(now), Some(was)) => {
                                if sl.step_back {
                                    sl.step_back = false;
                                } else {
                                    let base = sl.back_from.take().unwrap_or(was);
                                    sl.no_gain = if now < base { 0 } else { sl.no_gain + 1 };
                                }
                            }
                            _ => {
                                sl.step_back = false;
                                sl.back_from = None;
                            }
                        }
                        sl.hold = false;
                        if sl.no_gain >= 2 {
                            if let Some(c) = self.cornered(s, "twice no nearer home after a way or a wait") {
                                cmds.push((me(), c));
                            }
                            continue;
                        }
                        if let Some((best, now, nearer, back)) = self.plan_ways(s, false) {
                            let sl = &mut self.slots[s];
                            // The gazelle stands and no way of pushing tried gets it any nearer
                            // home: cornered now.
                            if !nearer && t == sl.gz_last {
                                if let Some(c) = self.cornered(s, "the gazelle stands and no way of pushing gets it nearer home") {
                                    cmds.push((me(), c));
                                }
                                continue;
                            }
                            sl.picked_at = Some(now);
                            // Carry out the best way unless it ends worse than now; then stand
                            // still and look again once the gazelle stops running.
                            let best = best.filter(|b| b.3 <= now);
                            sl.hold = best.is_none();
                            // A way gets it nearer home but would push a mate's gazelle away
                            // (or lose it): waiting for the mate is no sign of a dead end, which
                            // is judged by the walk home alone.
                            if best.is_none() && nearer {
                                sl.picked_at = None;
                            }
                            sl.plan = best.as_ref().map(|b| b.0);
                            if back && sl.plan.is_some() {
                                sl.step_back = true;
                                sl.back_from = Some(now);
                            }
                            sl.plan_traj = best.map_or(Vec::new(), |b| b.2);
                        }
                    }
                    let gz_prev = self.slots[s].gz_last;
                    self.slots[s].gz_last = t;
                    let (vid, gid) = (self.slots[s].vil.unwrap(), self.world.entities[self.target_idx(s).unwrap()].id);
                    let mut plan = self.slots[s].plan;
                    self.slots[s].plan_to = plan.as_mut().and_then(|p| push_move(&self.world, vid, gid, p));
                    let mut done = false;
                    if let Some(p) = plan.as_mut() {
                        p.age += 1;
                        if p.staged {
                            p.after += 1;
                            done = p.after > PLAN_AFTER;
                        } else {
                            p.still = if v.distance(p.last) < 0.1 { p.still + 1 } else { 0 };
                        }
                        p.last = v;
                    }
                    if done {
                        plan = None;
                    }
                    // The gazelle ran while the villager was still getting round, where in the try
                    // it stood (a mate scared it, say): this is no longer the case that was tried.
                    // Pick again; the way does not count as one that got it no nearer.
                    if let Some(p) = plan
                        && !p.staged
                    {
                        let traj = &self.slots[s].plan_traj;
                        let a = p.age as usize;
                        let sim_ran = a < traj.len() && traj[a].distance(traj[a - 1]) >= 0.1;
                        if t.distance(gz_prev) >= 0.1 && !sim_ran {
                            debug_log(|| format!("t{} slot{s} way dropped: the gazelle ran while getting round, unlike in the try", self.t));
                            plan = None;
                            self.slots[s].picked_at = None;
                        }
                    }
                    if let Some(p) = plan
                        && std::env::var("PLAN_DEBUG").is_ok()
                    {
                        eprintln!("t{} slot{s} plan age {} deadline {} still {} staged {} after {} to {:?} v {v:?}", self.t, p.age, p.deadline, p.still, p.staged, p.after, self.slots[s].plan_to);
                    }
                    // (A spear's way ends when the gazelle it hit stops running.)
                    self.slots[s].plan = plan.filter(|p| self.slots[s].plan_to.is_some() && (p.staged || (p.age <= p.deadline && p.still < 2)) && !(p.hit && t.distance(gz_prev) < 0.1));
                }
            } else if was_on {
                if !spot_mode && self.slots[s].push.gave_up {
                    self.slots[s].cornered = true;
                }
                let p = &self.slots[s].push;
                let why = if p.gave_up {
                    "stalled or too long"
                } else if a != 0 && a != 12 {
                    "policy chose another action"
                } else if self.mate_pushing(s) {
                    "a mate pushes it"
                } else if self.target_idx(s).is_some_and(|i| is_home(&self.world, self.world.entities[i].pos)) {
                    "near home"
                } else {
                    "target not pushable (dead, unseen or no way home)"
                };
                debug_log(|| format!("t{} slot{s} push ends: {why}", self.t));
            }
            let a = if self.slots[s].push.on { 12 } else { a };
            if let Some(c) = self.command(s, a) {
                if a == 9 && !self.shooting(s) {
                    self.count_shot(s);
                }
                cmds.push((me(), c));
            }
            if let Some(i) = self.target_idx(s) {
                self.slots[s].last_pos = self.world.entities[i].pos;
            }
        }
        // Villagers throwing a spear's way (`Plan::spear`), with their gazelle's hp: stopped the
        // frame it hits, so only one spear flies.
        let throwing: Vec<(usize, f32)> = (0..SLOTS)
            .filter(|&s| self.slots[s].push.on && self.slots[s].plan.is_some_and(|p| p.spear && p.staged && !p.hit))
            .filter_map(|s| self.target_idx(s).map(|i| (s, self.world.entities[i].hp)))
            .collect();
        (cmds, throwing, was_active)
    }

    /// After a frame: the throwing villagers whose gazelle was hit (to stop, so only one
    /// spear flies); they leave `throwing`.
    fn hits(&mut self, throwing: &mut Vec<(usize, f32)>) -> Vec<EntityId> {
        let mut stop = Vec::new();
        throwing.retain(|&(s, hp)| {
            let hit = self.target_idx(s).is_none_or(|i| self.world.entities[i].hp < hp);
            if hit {
                if let Some(p) = self.slots[s].plan.as_mut() {
                    p.hit = true;
                }
                stop.extend(self.slots[s].vil);
            }
            !hit
        });
        stop
    }

    /// After the decision's frames: deliveries, slots that ended, rewards.
    fn account(&mut self, was_active: &[bool]) -> ([f32; SLOTS], [bool; SLOTS], bool) {
        self.t += 1;
        let dt = FRAME_SKIP as f32 / 30.0;
        let mut own = [0.0f32; SLOTS];
        for s in 0..SLOTS {
            if !was_active[s] {
                continue;
            }
            let sl_target = self.target_idx(s);
            let seen = sl_target.is_some_and(|i| self.world.shown_to(me(), i));
            if let Some(i) = sl_target
                && seen
            {
                self.slots[s].last_seen = self.world.entities[i].pos;
            }
            let stuck = self.watch_stuck(s);
            let me = self.slots[s].vil.and_then(|id| self.world.entity(id));
            let carry = me.filter(|e| e.carry_type == Some(ResourceType::Food)).map_or(0.0, |e| e.carry_amount);
            let near_last = me.is_some_and(|e| e.pos.distance(self.slots[s].last_seen) < 3.0);
            let exhausted = self.exhausted(s);
            // The target alive, how far it is from home, and whether it has been hit.
            let live_way = sl_target
                .map(|i| &self.world.entities[i])
                .filter(|t| !t.is_carcass && !t.is_dying())
                .zip(self.slots[s].way)
                .map(|(t, _)| (home_dist(&self.world, t.pos).unwrap_or(f32::MAX), t.hp < t.max_hp));
            let no_room = self.no_room(s);
            let wrong = !no_room && me.is_some_and(|e| matches!(e.state, EntityState::Gather { target, .. } if Some(target) != self.slots[s].target));
            let sl = &mut self.slots[s];
            sl.wrong = if wrong { sl.wrong + 1 } else { 0 };
            if wrong && std::env::var("HUNT_DEBUG").is_ok() {
                if let Some(EntityState::Gather { target, .. }) = me.map(|e| &e.state) {
                    let g = self.world.entity(*target);
                    eprintln!("t{} slot{s} gathers {target:?} {:?} at {:?} carcass {:?}, not its target {:?}", self.t, g.map(|g| g.kind), g.map(|g| g.pos), g.map(|g| g.is_carcass), sl.target);
                }
            }
            if me.is_some() && carry < sl.prev_carry {
                own[s] = sl.prev_carry - carry;
                sl.delivered += own[s];
            }
            sl.prev_carry = carry;
            sl.secs += dt;
            sl.unseen = if seen { 0 } else { sl.unseen + 1 };
            let finished = exhausted && carry <= 0.0;
            let lost = !exhausted && ((sl.unseen >= LOST_AFTER && near_last) || sl.wrong >= 3 || stuck);
            let dropped = !finished && !lost && carry <= 0.0 && live_way.is_some_and(|(gap, _)| sl.cornered && gap > HOME_AT);
            if dropped {
                debug_log(|| format!("t{} slot{s} leaves its gazelle: {:.1} tiles from home, {}", self.t, live_way.unwrap().0, if sl.cornered { "cornered" } else { "?" }));
                if std::env::var("HUNT_DEBUG").is_ok() {
                    if let Some(i) = sl_target { let t = &self.world.entities[i]; eprintln!("   hp {} / {} kind {:?}", t.hp, t.max_hp, t.kind); }
                }
            }
            if finished || lost || dropped || me.is_none() {
                sl.active = false;
                sl.ended = true;
                sl.end = Some(if me.is_none() {
                    HuntEnd::Dead
                } else if finished {
                    HuntEnd::Finished
                } else if lost {
                    HuntEnd::Lost
                } else {
                    HuntEnd::Dropped
                });
                if let Some(id) = sl.vil {
                    self.stops.push(id);
                }
                self.oc.finished += finished as usize;
                self.oc.lost += lost as usize;
                self.oc.dropped += dropped as usize;
            }
        }
        let n_hunt = was_active.iter().filter(|&&a| a).count().max(1) as f32;
        let team = own.iter().sum::<f32>() / n_hunt;
        let mut r = [0.0f32; SLOTS];
        for s in 0..SLOTS {
            if was_active[s] {
                r[s] = (0.5 * own[s] + 0.5 * team) / 10.0 - TIME_COST;
            }
        }
        self.activate();
        self.refresh_ways();
        let all_ended = self.slots.iter().all(|s| s.vil.is_none() || s.ended);
        let done = all_ended || self.t >= MAX_DECISIONS;
        if done {
            self.oc.food = self.slots.iter().map(|s| s.delivered).sum();
            self.oc.hunter_secs = self.slots.iter().map(|s| s.secs).sum();
        }
        self.ret += r.iter().sum::<f32>();
        // A slot that ended this step is terminal for that agent (its later steps are empty
        // and filtered out of the update); without this, GAE bootstraps its last step from
        // the empty observation that also stands for "not joined yet".
        let mut ended_now = [false; SLOTS];
        for s in 0..SLOTS {
            ended_now[s] = was_active[s] && !self.slots[s].active;
        }
        (r, ended_now, done)
    }
}

/// The hunting of this env run on a world it does not own, for `skills::gazelle`: up to
/// `SLOTS` hunters, each on a gazelle, driven by the push script (`push_group`) with the
/// planner, exactly as in the env. `tick` once a frame: every `FRAME_SKIP` frames it
/// accounts for the last decision and takes the next; in between it stops a villager the
/// frame its spear hits. The world is swapped into the env's state for the call (no copy).
pub struct HuntCtl {
    one: One,
    frame: u32,
    pending: Option<(Vec<bool>, Vec<(usize, f32)>)>,
    /// A slot was assigned since the last decision: its target's walk home is found first.
    fresh: bool,
}

impl HuntCtl {
    pub fn new(w: &World) -> Self {
        let tc = w.entities.iter().find(|e| e.owner == me() && e.kind == UnitKind::TownCenter).map_or(Vec2::ZERO, |e| e.pos);
        let one = One { world: w.clone(), slots: vec![Slot::default(); SLOTS], tc, t: 0, ret: 0.0, rng: Rng::new(0), oc: GroupOutcome::default(), stops: Vec::new() };
        Self { one, frame: 0, pending: None, fresh: false }
    }

    /// A free slot (none ever used, or one that ended), if any.
    pub fn free_slot(&self) -> Option<usize> {
        (0..SLOTS).find(|&s| self.one.slots[s].vil.is_none() || self.one.slots[s].ended)
    }

    /// Slot `s` hunts gazelle `g` with villager `v` starting from `last_seen` (`Belief` pos).
    pub fn assign_at(&mut self, s: usize, v: EntityId, g: EntityId, last_seen: Vec2) {
        self.one.slots[s] = Slot { vil: Some(v), target: Some(g), join: self.one.t, last_seen, last_pos: last_seen, ..Default::default() };
        self.one.slots[s].active = true;
        self.fresh = true;
    }

    /// Slot `s` hunts gazelle `g` with villager `v` from the next decision on.
    pub fn assign(&mut self, w: &World, s: usize, v: EntityId, g: EntityId) {
        let gp = w.entity(g).map_or(Vec2::ZERO, |e| e.pos);
        self.assign_at(s, v, g, gp);
    }

    /// Releases all active slot villagers (for graceful skill cancellation).
    pub fn take_hunters(&mut self) -> Vec<EntityId> {
        let mut out = Vec::new();
        for sl in &mut self.one.slots {
            if !sl.ended
                && let Some(v) = sl.vil
            {
                out.push(v);
            }
            sl.active = false;
            sl.ended = true;
        }
        self.pending = None;
        self.one.stops.clear();
        out
    }

    /// (villager, gazelle) of the slots hunting.
    pub fn hunting(&self) -> Vec<(EntityId, EntityId)> {
        self.one.slots.iter().filter(|s| s.vil.is_some() && !s.ended).filter_map(|s| Some((s.vil?, s.target?))).collect()
    }

    /// Food delivered so far by all slots.
    pub fn delivered(&self) -> f32 {
        self.one.slots.iter().map(|s| s.delivered).sum()
    }

    /// Once a frame. Returns the slots that ended this frame: (slot, villager, gazelle, why);
    /// their villagers have been stopped.
    pub fn tick(&mut self, w: &mut World, out: &mut Vec<(PlayerId, Command)>) -> Vec<(usize, EntityId, EntityId, HuntEnd)> {
        std::mem::swap(&mut self.one.world, w);
        let ended = self.tick_inner(out);
        std::mem::swap(&mut self.one.world, w);
        ended
    }

    fn tick_inner(&mut self, out: &mut Vec<(PlayerId, Command)>) -> Vec<(usize, EntityId, EntityId, HuntEnd)> {
        let mut ended = Vec::new();
        if let Some((_, throwing)) = self.pending.as_mut() {
            let mut t = std::mem::take(throwing);
            let stop = self.one.hits(&mut t);
            if let Some((_, th)) = self.pending.as_mut() {
                *th = t;
            }
            if !stop.is_empty() {
                out.push((me(), Command::Stop { units: stop }));
            }
        }
        if self.frame % FRAME_SKIP == 0 {
            if let Some((was_active, _)) = self.pending.take() {
                let before: Vec<bool> = self.one.slots.iter().map(|s| s.ended).collect();
                self.one.account(&was_active);
                for s in 0..SLOTS {
                    let sl = &self.one.slots[s];
                    if sl.ended && !before[s] {
                        ended.push((s, sl.vil.unwrap(), sl.target.unwrap(), sl.end.unwrap_or(HuntEnd::Lost)));
                    }
                }
                if !self.one.stops.is_empty() {
                    out.push((me(), Command::Stop { units: std::mem::take(&mut self.one.stops) }));
                }
            }
            if self.fresh {
                self.fresh = false;
                self.one.refresh_ways();
            }
            if self.one.slots.iter().any(|s| s.active) {
                let mut acts = vec![0; SLOTS];
                let (mut obs, mut mask) = (vec![0.0; OBS], vec![false; ACT]);
                for (s, a) in acts.iter_mut().enumerate() {
                    if self.one.slots[s].active {
                        self.one.write(s, &mut obs, &mut mask);
                        *a = push_group(&obs, &mask);
                    }
                }
                let (cmds, throwing, was_active) = self.one.decide(&acts);
                out.extend(cmds);
                self.pending = Some((was_active, throwing));
            }
        }
        self.frame += 1;
        ended
    }
}

pub struct HuntGroup {
    templates: Vec<World>,
    envs: Vec<One>,
    pub outcomes: Vec<GroupOutcome>,
    /// Episodes finished by each env.
    done_eps: Vec<u32>,
}

impl HuntGroup {
    pub fn new(n: usize, seed: u64, n_maps: usize, dat: Option<&DatFile>) -> Self {
        let templates: Vec<World> = (0..n_maps as u64).into_par_iter().map(|s| template(seed * 1000 + s, dat)).collect();
        let proto = One { world: templates[0].clone(), slots: vec![Slot::default(); SLOTS], tc: Vec2::ZERO, t: 0, ret: 0.0, rng: Rng::new(0), oc: GroupOutcome::default(), stops: Vec::new() };
        let envs = (0..n).map(|i| One { rng: Rng::new(seed.wrapping_mul(104_729) + i as u64), ..proto.clone() }).collect();
        HuntGroup { templates, envs, outcomes: Vec::new(), done_eps: vec![0; n] }
    }

    /// Keeps only env `i` (for replaying one episode of an eval: then reset it `seq` times).
    pub fn keep_env(&mut self, i: usize) {
        let e = self.envs.swap_remove(i);
        self.envs = vec![e];
        self.done_eps = vec![0];
    }

    pub fn world(&self, i: usize) -> &World {
        &self.envs[i].world
    }

    /// Per slot of env `i`: (villager, target, hunting now), and the TC and decision index.
    pub fn view(&self, i: usize) -> (Vec<(Option<EntityId>, Option<EntityId>, bool)>, Vec2, u32) {
        let e = &self.envs[i];
        (e.slots.iter().map(|s| (s.vil, s.target, s.active)).collect(), e.tc, e.t)
    }

    /// For the replay tool, per slot of env `i`: the point its target is pushed towards
    /// and the walk home's length, and which way round it goes (0 not chosen yet).
    pub fn push_debug(&self, i: usize) -> Vec<(Option<(Vec2, f32)>, f32)> {
        self.envs[i].slots.iter().map(|s| (s.way, s.push.side)).collect()
    }

    fn write_all(&self, obs: &mut [f32], mask: &mut [bool]) {
        obs.par_chunks_mut(SLOTS * OBS).zip(mask.par_chunks_mut(SLOTS * ACT)).zip(self.envs.par_iter()).for_each(|((o, m), e)| {
            for s in 0..SLOTS {
                e.write(s, &mut o[s * OBS..(s + 1) * OBS], &mut m[s * ACT..(s + 1) * ACT]);
            }
        });
    }
}

impl VecEnv for HuntGroup {
    fn n_envs(&self) -> usize {
        self.envs.len() * SLOTS
    }
    fn obs_dim(&self) -> usize {
        OBS
    }
    fn n_actions(&self) -> usize {
        ACT
    }
    fn reset(&mut self, obs: &mut [f32], mask: &mut [bool]) {
        let t = &self.templates;
        self.envs.par_iter_mut().for_each(|e| e.reset(t));
        self.write_all(obs, mask);
    }
    fn step(&mut self, act: &[usize], obs: &mut [f32], mask: &mut [bool], rew: &mut [f32], done: &mut [bool]) -> Vec<Episode> {
        let t = &self.templates;
        let out: Vec<([f32; SLOTS], [bool; SLOTS], bool, Option<(Episode, GroupOutcome)>)> = self
            .envs
            .par_iter_mut()
            .zip(act.par_chunks(SLOTS))
            .map(|(e, a)| {
                let t0 = Instant::now();
                let (r, ended, d) = e.step(a);
                STEP_NS.fetch_add(t0.elapsed().as_nanos() as u64, Relaxed);
                STEPS.fetch_add(1, Relaxed);
                let fin = d.then(|| (Episode { ret: e.ret, len: e.t, success: e.oc.lost == 0 }, e.oc));
                if d {
                    e.reset(t);
                }
                (r, ended, d, fin)
            })
            .collect();
        let mut eps = Vec::new();
        for (i, (r, ended, d, fin)) in out.into_iter().enumerate() {
            for s in 0..SLOTS {
                rew[i * SLOTS + s] = r[s];
                done[i * SLOTS + s] = d || ended[s];
            }
            if let Some((ep, mut oc)) = fin {
                eps.push(ep);
                oc.env = i as u32;
                oc.seq = self.done_eps[i];
                self.done_eps[i] += 1;
                self.outcomes.push(oc);
            }
        }
        self.write_all(obs, mask);
        eps
    }
}

/// The gazelle's way home for pushing it: A* over tiles (8 ways, no corner cutting) from
/// `from` to the nearest drop site (TC or Storage Pit), where a tile next to trees, water,
/// buildings or the map edge costs more (+3 within 1 tile, +1 within 2), so the path keeps
/// room behind the gazelle for the villager pushing it. Tile centres from `from`'s tile
/// to one next to the drop site; None when none can be reached.
#[allow(dead_code)]
fn gazelle_route(w: &World, from: Vec2) -> Option<Vec<Vec2>> {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    let (mw, mh) = (w.map.width as i32, w.map.height as i32);
    let drops: Vec<(Vec2, f32)> = w
        .entities
        .iter()
        .filter(|e| e.owner == me() && matches!(e.kind, UnitKind::TownCenter | UnitKind::StoragePit) && e.is_completed() && !e.is_dying())
        .map(|e| (e.pos, e.kind.footprint().0 as f32 * 0.5 + 1.0))
        .collect();
    if drops.is_empty() {
        return None;
    }
    let free = |x: i32, y: i32| x >= 0 && y >= 0 && x < mw && y < mh && w.map.is_walkable(x, y);
    let near = |x: i32, y: i32, r: i32| (-r..=r).any(|dy| (-r..=r).any(|dx| !free(x + dx, y + dy)));
    let centre = |x: i32, y: i32| Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
    let goal = |x: i32, y: i32| drops.iter().any(|&(d, r)| centre(x, y).distance(d) <= r);
    let h = |x: i32, y: i32| drops.iter().map(|&(d, r)| (centre(x, y).distance(d) - r).max(0.0)).fold(f32::MAX, f32::min);
    let idx = |x: i32, y: i32| (y * mw + x) as usize;
    let (sx, sy) = (from.x.floor() as i32, from.y.floor() as i32);
    if !free(sx, sy) {
        if std::env::var("ROUTE_DEBUG").is_ok() {
            eprintln!("gazelle_route start blocked {from:?}");
        }
        return None;
    }
    let mut cost = vec![f32::MAX; (mw * mh) as usize];
    let mut prev = vec![u32::MAX; (mw * mh) as usize];
    let mut open = BinaryHeap::new();
    let key = |f: f32| Reverse((f * 1000.0) as u64);
    cost[idx(sx, sy)] = 0.0;
    open.push((key(h(sx, sy)), sx, sy));
    let mut end = None;
    let mut expanded = 0;
    let mut done = vec![false; (mw * mh) as usize];
    while let Some((_, x, y)) = open.pop() {
        if std::mem::replace(&mut done[idx(x, y)], true) {
            continue;
        }
        if goal(x, y) {
            end = Some((x, y));
            break;
        }
        expanded += 1;
        if expanded > 20_000 {
            break;
        }
        let c = cost[idx(x, y)];
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
            let (nx, ny) = (x + dx, y + dy);
            if !free(nx, ny) || (dx != 0 && dy != 0 && (!free(x + dx, y) || !free(x, y + dy))) {
                continue;
            }
            let pen = if near(nx, ny, 1) { 3.0 } else if near(nx, ny, 2) { 1.0 } else { 0.0 };
            let nc = c + if dx != 0 && dy != 0 { std::f32::consts::SQRT_2 } else { 1.0 } + pen;
            if nc < cost[idx(nx, ny)] {
                cost[idx(nx, ny)] = nc;
                prev[idx(nx, ny)] = idx(x, y) as u32;
                open.push((key(nc + h(nx, ny)), nx, ny));
            }
        }
    }
    if end.is_none() && std::env::var("ROUTE_DEBUG").is_ok() {
        eprintln!("gazelle_route none from {from:?} expanded {expanded} start_free {}", free(sx, sy));
    }
    let (mut x, mut y) = end?;
    let mut path = vec![centre(x, y)];
    while (x, y) != (sx, sy) {
        let p = prev[idx(x, y)] as i32;
        (x, y) = (p % mw, p / mw);
        path.push(centre(x, y));
    }
    path.reverse();
    path[0] = from;
    Some(path)
}

/// How far from a gazelle a villager walks round it: its sight (2 tiles, centre to
/// centre) plus a margin for walking between tile centres.
const SIGHT_CLEAR: f32 = 2.7;

/// Shortest walk for a villager from `from` to `goal` over tiles (8 ways, no corner
/// cutting) that keeps out of the circles `SIGHT_CLEAR` round the gazelles in `scary`, so
/// it gets behind a gazelle without making it (or a mate's) bolt. A villager already
/// inside a circle may only walk outwards in it. Tile centres after `from` (the last is
/// `goal`); None when there is no such walk.
fn sneak_route(w: &World, from: Vec2, goal: Vec2, scary: &[Vec2]) -> Option<Vec<Vec2>> {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    let (mw, mh) = (w.map.width as i32, w.map.height as i32);
    let centre = |x: i32, y: i32| Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
    let limit: Vec<f32> = scary.iter().map(|g| SIGHT_CLEAR.min(g.distance(from) - 0.01)).collect();
    let free = |x: i32, y: i32| {
        x >= 0 && y >= 0 && x < mw && y < mh && w.map.is_walkable(x, y) && scary.iter().zip(&limit).all(|(g, &r)| g.distance(centre(x, y)) >= r)
    };
    let idx = |x: i32, y: i32| (y * mw + x) as usize;
    let (sx, sy) = (from.x.floor() as i32, from.y.floor() as i32);
    let (gx, gy) = (goal.x.floor() as i32, goal.y.floor() as i32);
    if !(0..mw).contains(&sx) || !(0..mh).contains(&sy) || !free(gx, gy) {
        return None;
    }
    let h = |x: i32, y: i32| {
        let (dx, dy) = ((x - gx).abs() as f32, (y - gy).abs() as f32);
        dx.max(dy) + (std::f32::consts::SQRT_2 - 1.0) * dx.min(dy)
    };
    let mut cost = vec![f32::MAX; (mw * mh) as usize];
    let mut prev = vec![u32::MAX; (mw * mh) as usize];
    let mut done = vec![false; (mw * mh) as usize];
    let mut open = BinaryHeap::new();
    let key = |f: f32| Reverse((f * 1000.0) as u64);
    cost[idx(sx, sy)] = 0.0;
    open.push((key(h(sx, sy)), sx, sy));
    let mut expanded = 0;
    let mut found = false;
    while let Some((_, x, y)) = open.pop() {
        if std::mem::replace(&mut done[idx(x, y)], true) {
            continue;
        }
        if (x, y) == (gx, gy) {
            found = true;
            break;
        }
        expanded += 1;
        if expanded > (mw * mh) as usize {
            break;
        }
        let c = cost[idx(x, y)];
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
            let (nx, ny) = (x + dx, y + dy);
            if !free(nx, ny) || (dx != 0 && dy != 0 && (!free(x + dx, y) || !free(x, y + dy))) {
                continue;
            }
            let nc = c + if dx != 0 && dy != 0 { std::f32::consts::SQRT_2 } else { 1.0 };
            if nc < cost[idx(nx, ny)] {
                cost[idx(nx, ny)] = nc;
                prev[idx(nx, ny)] = idx(x, y) as u32;
                open.push((key(nc + h(nx, ny)), nx, ny));
            }
        }
    }
    if !found {
        return None;
    }
    let (mut x, mut y) = (gx, gy);
    let mut path = vec![goal];
    while (x, y) != (sx, sy) {
        let p = prev[idx(x, y)] as i32;
        (x, y) = (p % mw, p / mw);
        if (x, y) != (sx, sy) {
            path.push(centre(x, y));
        }
    }
    path.reverse();
    Some(path)
}

/// Where a villager at `v` walks next to push the gazelle at `t` towards `d`. Behind it
/// already (within 30 degrees, 3.6 tiles; nearer the walk round would be too short a
/// move to make): step in to stand 1.2 tiles behind. Otherwise:
/// the shortest walk round, out of sight of it and of `mates` (the other hunters'
/// gazelles), to a spot 3 tiles behind it (or 20 / 40 degrees off that), and the point 2
/// tiles along that walk. None when there is nowhere behind it to stand.
fn push_spot(w: &World, v: Vec2, t: Vec2, d: Vec2, mates: &[Vec2]) -> Option<Vec2> {
    let back = (t - d).normalize_or_zero();
    let ba = back.y.atan2(back.x);
    let me = (v - t).normalize_or_zero();
    if me == Vec2::ZERO || (angle_to(me, back).abs() < 0.52 && v.distance(t) < 3.6) {
        return push_target_avoiding(w, v, t, d, 1.0, mates).map(|x| x.0);
    }
    let mut scary = vec![t];
    scary.extend_from_slice(mates);
    let spots: Vec<Vec2> = [0.0f32, 0.35, -0.35, 0.7, -0.7].iter().map(|&o| t + Vec2::new((ba + o).cos(), (ba + o).sin()) * 3.0).filter(|&q| walk_mask(w, q)).collect();
    // Out of sight of every gazelle; in a packed herd, of its own only; failing that, the
    // old step round it.
    [&scary[..], &scary[..1]]
        .iter()
        .find_map(|sc| spots.iter().find_map(|&q| sneak_route(w, v, q, sc)))
        .map(|path| point_at(&std::iter::once(v).chain(path).collect::<Vec<_>>(), 2.0))
        .or_else(|| push_target_avoiding(w, v, t, d, push_side(v, t, d), mates).map(|x| x.0))
}

/// One way run on a clone (`plan_ways`): the way, its score, the gazelle's walk home at the
/// end, the cost of losing it from sight, where it was each second, the seconds it took,
/// and the world at the end.
struct Try {
    plan: Plan,
    score: f32,
    /// What the score charges for where the way leaves things (in tiles): the gazelle's walk
    /// home, and the lost and scare costs.
    end: f32,
    len: f32,
    lost: f32,
    traj: Vec<Vec2>,
    secs: u32,
    world: World,
}

/// A way of pushing a gazelle: from the side `dir` (unit vector from the gazelle), standing
/// `r` tiles from it once in. `staged`: got round to `STAGE` tiles out on that side;
/// `after`: seconds since. `age`: seconds since it was picked; `deadline`: by when it got
/// round in the try, plus 2 s; `still`, `last`: seconds without moving while getting round.
/// A way whose carrying out falls behind its try (past the deadline, or 2 s without
/// moving) is dropped and a new one picked.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Plan {
    dir: Vec2,
    r: f32,
    staged: bool,
    after: u32,
    age: u32,
    deadline: u32,
    still: u32,
    last: Vec2,
    /// A way of pushing by one spear: once round (`STAGE` tiles out on its side), throw
    /// one spear and stand (the gazelle, hit, runs straight away from the thrower, about 3
    /// tiles; a second spear would kill it). Only for a gazelle not yet hit.
    spear: bool,
    /// The spear hit.
    hit: bool,
}


/// Where villager `vid` walks this second to carry out `plan` on gazelle `gid` in `w`:
/// until it is round, the next 2 tiles of the shortest walk to `STAGE` tiles out on the
/// plan's side keeping out of every gazelle's sight (straight there if there is none);
/// then `r` tiles from the gazelle on that side. None when either is gone.
fn push_move(w: &World, vid: EntityId, gid: EntityId, plan: &mut Plan) -> Option<Vec2> {
    let v = w.entity(vid)?.pos;
    let g = w.entity(gid).filter(|g| !g.is_carcass && !g.is_dying())?;
    let stage = g.pos + plan.dir * STAGE;
    if !plan.staged && v.distance(stage) < 0.8 {
        plan.staged = true;
    }
    if plan.staged {
        return Some(g.pos + plan.dir * plan.r);
    }
    let scary: Vec<Vec2> = w.entities.iter().filter(|e| e.kind == UnitKind::Gazelle && !e.is_carcass && !e.is_dying() && e.hp > 0.0).map(|e| e.pos).collect();
    let step = walk_mask(w, stage)
        .then(|| sneak_route(w, v, stage, &scary))
        .flatten()
        .map(|path| point_at(&std::iter::once(v).chain(path).collect::<Vec<_>>(), 2.0));
    Some(step.unwrap_or(stage))
}

/// How far `p` is from the nearest drop site's footprint (TC or Storage Pit, built):
/// straight-line distance to the edge of its tiles, 0 inside.
fn home_gap(w: &World, p: Vec2) -> f32 {
    w.entities
        .iter()
        .filter(|e| e.owner == me() && matches!(e.kind, UnitKind::TownCenter | UnitKind::StoragePit) && e.is_completed() && !e.is_dying())
        .map(|e| {
            let (fw, fh) = e.kind.footprint();
            let half = Vec2::new(fw as f32, fh as f32) * 0.5;
            ((p - e.pos).abs() - half).max(Vec2::ZERO).length()
        })
        .fold(f32::MAX, f32::min)
}

/// How far `p` is from home: the shortest walk to the nearest edge of a drop site's
/// footprint (TC or Storage Pit). Walks the drop site's path (`drop_route`) and leaves it
/// at whichever point the nearest edge is straight there over open tiles. A gazelle this
/// near is shot; it is also what the planner scores. None when no drop site can be walked
/// to.
fn home_dist(w: &World, p: Vec2) -> Option<f32> {
    let edge = |q: Vec2| {
        w.entities
            .iter()
            .filter(|e| e.owner == me() && matches!(e.kind, UnitKind::TownCenter | UnitKind::StoragePit) && e.is_completed() && !e.is_dying())
            .map(|e| {
                let (fw, fh) = e.kind.footprint();
                let half = Vec2::new(fw as f32, fh as f32) * 0.5;
                q.clamp(e.pos - half, e.pos + half)
            })
            .min_by(|a, b| a.distance(q).total_cmp(&b.distance(q)))
    };
    // Straight from `q` to the edge point `e` over open tiles (the tiles of `e`'s building
    // aside).
    let clear = |q: Vec2, e: Vec2| {
        let n = (q.distance(e) / 0.25).ceil() as i32;
        (0..n).all(|k| {
            let x = q.lerp(e, k as f32 / n as f32);
            home_gap(w, x) <= 0.0 || w.map.is_walkable(x.x.floor() as i32, x.y.floor() as i32)
        })
    };
    let near = |q: Vec2| edge(q).filter(|&e| clear(q, e)).map(|e| q.distance(e));
    let mut best = near(p).unwrap_or(f32::MAX);
    if let Some((_, path, _)) = drop_route(w, p) {
        let mut walked = 0.0;
        let mut at = p;
        for &q in &path {
            let seg = at.distance(q);
            let n = (seg / 0.25).ceil().max(1.0) as i32;
            for k in 1..=n {
                let x = at.lerp(q, k as f32 / n as f32);
                if let Some(d) = near(x) {
                    best = best.min(walked + seg * k as f32 / n as f32 + d);
                }
            }
            walked += seg;
            at = q;
            if walked >= best {
                break;
            }
        }
    }
    (best < f32::MAX).then_some(best)
}

/// The gazelle at `p` is home: within `HOME_AT` of it by `home_dist` (cheap test first:
/// the walk is never shorter than the straight gap).
fn is_home(w: &World, p: Vec2) -> bool {
    home_gap(w, p) <= HOME_AT && home_dist(w, p).is_some_and(|d| d <= HOME_AT)
}

fn polyline_len(path: &[Vec2]) -> f32 {
    path.windows(2).map(|q| q[0].distance(q[1])).sum()
}

/// `p` projected onto the polyline `path`: (how far `p` is from it, how far along it).
fn along(path: &[Vec2], p: Vec2) -> (f32, f32) {
    let mut best = (f32::MAX, 0.0);
    let mut start = 0.0;
    for q in path.windows(2) {
        let seg = q[1] - q[0];
        let l = seg.length();
        let k = if l > 1e-4 { ((p - q[0]).dot(seg) / (l * l)).clamp(0.0, 1.0) } else { 0.0 };
        let off = p.distance(q[0] + seg * k);
        if off < best.0 {
            best = (off, start + k * l);
        }
        start += l;
    }
    best
}

/// The point `at` tiles along `path` (its end past that).
fn point_at(path: &[Vec2], mut at: f32) -> Vec2 {
    for q in path.windows(2) {
        let l = q[0].distance(q[1]);
        if at <= l {
            return q[0].lerp(q[1], if l > 1e-4 { at / l } else { 0.0 });
        }
        at -= l;
    }
    *path.last().unwrap()
}

/// Prints when `HUNT_DEBUG` is set (for the replay tool).
static SHOTS: [std::sync::atomic::AtomicU64; 5] = [const { std::sync::atomic::AtomicU64::new(0) }; 5];

/// Live gazelles started being shot, by why: [home (within `SPOT_HOME`), push gave up
/// (stalled / too long), cornered, no walk home known and farther than `SPOT_HOME`, other].
/// Counts only shots ordered through the policy's action 9 (the full planner's own shooting
/// ways, `continue_shooting`, are not counted).
pub fn shot_stats() -> [u64; 5] {
    std::array::from_fn(|k| SHOTS[k].load(std::sync::atomic::Ordering::Relaxed))
}

fn debug_log(msg: impl FnOnce() -> String) {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("HUNT_DEBUG").is_ok());
    if *ON {
        eprintln!("{}", msg());
    }
}

/// `path` from `from` with points at most `step` tiles apart, so each leg is a short walk
/// the engine's capped search finds.
fn densify(from: Vec2, path: &[Vec2], step: f32) -> Vec<Vec2> {
    let mut out = Vec::new();
    let mut prev = from;
    for &q in path {
        let n = (prev.distance(q) / step).ceil().max(1.0) as usize;
        for k in 1..=n {
            out.push(prev.lerp(q, k as f32 / n as f32));
        }
        prev = q;
    }
    out
}

/// Script for one hunter: `push_home_hl`, except that while a mate pushes the same gazelle
/// it waits 5–7 tiles from it (nearer would scare it sideways) until it can be shot.
pub fn push_group(obs: &[f32], mask: &[bool]) -> usize {
    if obs[0] == 0.0 {
        return 0;
    }
    let mates = BASE + N_OTHER * 3;
    let waiting = obs[5] == 0.0 && (0..SLOTS - 1).any(|j| {
        let k = mates + j * 6;
        obs[k + 2] > 0.0 && obs[k + 3] > 0.0 && obs[k + 4] > 0.0
    });
    if !waiting || obs[14] > 0.0 {
        return push_home_hl(obs, mask);
    }
    let target = Vec2::new(obs[3], obs[4]) * 10.0;
    let d = target.length();
    if d < 5.0 {
        toward(-target, mask)
    } else if d > 7.0 && obs[15] == 0.0 {
        toward(target, mask)
    } else {
        0
    }
}
