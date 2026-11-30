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

use crate::envs::hunt::{DIRS, STEP_TILES, template, walk_mask, walk_obs};
use crate::envs::hunt_one::{Push, busy_with, drop_route, drop_site, free_spot, angle_to, push_home_hl, push_side, push_target_avoiding, toward};
use crate::rng::Rng;
use crate::vecenv::{Episode, VecEnv};
use aoe_assets::DatFile;
use aoe_core::{Command, EntityId, EntityState, PlayerId, ResourceType, UnitKind, World};
use aoe_env::scenario::open_tile_near;
use glam::Vec2;
use rayon::prelude::*;

const P1: PlayerId = PlayerId(1);
const FRAME_SKIP: u32 = 30;
pub const MAX_DECISIONS: u32 = 480;
pub const SLOTS: usize = 4;
const GRID: i32 = 5;
const N_OTHER: usize = 4;
const TIME_COST: f32 = 0.02;
/// Push planning (`plan_ways`): the ways tried, how long each try runs, and the scoring.
/// Within `PLAN_NEAR` tiles a villager gets round a gazelle within the try (walking about
/// 0.8 tiles a second); farther it first sneaks round behind it.
/// Two bolts of the gazelle (1.6 s rest, about 3 tiles run each) after stepping in (or a
/// hit and the run after it).
const PLAN_AFTER: u32 = 8;
/// Well inside the 1.84 tiles (measured) at which a gazelle bolts.
/// The gazelle is home, to be shot, when it is this near the edge of a drop site
/// (`home_dist`: walk to the nearest edge).
const HOME_AT: f32 = 1.0;
const PLAN_RADII: [f32; 2] = [1.0, 1.4];
const PLAN_ANGLES: u32 = 12;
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
}

impl GroupOutcome {
    /// Food per villager-minute of hunting.
    pub fn rate(&self) -> f32 {
        self.food / (self.hunter_secs / 60.0).max(1.0 / 60.0)
    }
}

#[derive(Clone, Default)]
struct Slot {
    /// The planner twice found no way of pushing that gets the gazelle nearer home: leave
    /// it unless it is home.
    cornered: bool,
    /// The way of pushing being carried out (`plan_ways`), and where it walks this second
    /// (used by action 12).
    plan: Option<Plan>,
    plan_to: Option<Vec2>,
    /// Ways of pushing in a row (or waits with none worth taking) after which the gazelle
    /// was really no nearer home than when it was picked; two make it cornered.
    no_gain: u32,
    /// How far the gazelle was from home (`home_dist`) when the last way was picked.
    picked_at: Option<f32>,
    /// No way of pushing beats where the gazelle is now: stand still until it stops
    /// running, then pick again.
    hold: bool,
    /// Where the gazelle was a second ago (to tell it has stopped running).
    gz_last: Vec2,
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
        w.retain_entities(|e| !(e.owner == P1 && e.kind == UnitKind::Villager));
        self.tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).map_or(Vec2::ZERO, |e| e.pos);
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
                w.spawn_entity(P1, UnitKind::StoragePit, pos, 0, 1.0, tile);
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
            let vil = w.spawn_entity(P1, UnitKind::Villager, at, 0, 1.0, (at.x as i32, at.y as i32));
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
                self.slots[s].active && !t.is_carcass && !t.is_dying() && self.world.shown_to(P1, i)
            });
            let Some(i) = live else {
                self.slots[s].way = None;
                continue;
            };
            let tp = self.world.entities[i].pos;
            if self.slots[s].push.on {
                // Found again every second: a mate's villager can scare the gazelle off it.
                {
                    self.slots[s].path = drop_route(&self.world, tp).map_or(Vec::new(), |(_, p, _)| std::iter::once(tp).chain(p).collect());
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
    /// `PLAN_AFTER` seconds after it got round (or, pushing, until the gazelle is home; or,
    /// shooting, until it is dead); a way the villager cannot get round for (it stops
    /// moving for 2 s first) is left out. A way scores the gazelle's walk home at the end
    /// (0 if home), plus `SCARE_COST` per tile another hunter's gazelle ends farther from
    /// home than now, plus `LOST_COST` if the gazelle went out of sight. Returns the best way
    /// and its score (None: none), the gazelle's walk home now (`home_dist`), and whether any way
    /// keeping it in sight ends it nearer home than now; None when
    /// it has no walk home.
    fn plan_ways(&self, s: usize, shoot: bool) -> Option<(Option<(Plan, f32)>, f32, bool)> {
        let vid = self.slots[s].vil?;
        let ti = self.target_idx(s)?;
        let gid = self.world.entities[ti].id;
        let t = self.world.entities[ti].pos;
        let target = self.slots[s].target?;
        let v0 = self.world.entity(vid)?.pos;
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
        let mut best: Option<(Plan, f32)> = None;
        let mut nearer = false;
        for &r in radii {
            for k in 0..PLAN_ANGLES {
                let dir = Vec2::from_angle(k as f32 * std::f32::consts::TAU / PLAN_ANGLES as f32);
                let mut plan = Plan { dir, r, staged: false, after: 0, age: 0, deadline: 0, still: 0, last: v0 };
                let mut w = self.world.clone();
                let mut sec = 0;
                let mut last = v0;
                let mut still = 0;
                // Bounded only by the episode's end.
                while sec < MAX_DECISIONS.saturating_sub(self.t) {
                    let was = plan.staged;
                    let Some(q) = push_move(&w, vid, gid, &mut plan) else { break };
                    if plan.staged && !was {
                        plan.deadline = sec + 2;
                    }
                    let cmd = if plan.staged && shoot {
                        if was { vec![] } else { vec![(P1, Command::Gather { units: vec![vid], target })] }
                    } else {
                        vec![(P1, Command::Move { units: vec![vid], target: q })]
                    };
                    for f in 0..30 {
                        w.step(if f == 0 { &cmd } else { &[] });
                    }
                    sec += 1;
                    let g = w.entity(gid);
                    if shoot && g.is_none_or(|g| g.is_carcass || g.is_dying()) {
                        break;
                    }
                    if !shoot && g.is_some_and(|g| is_home(&w, g.pos)) {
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
                if !plan.staged {
                    continue;
                }
                let Some(i) = w.entity_index(gid) else { continue };
                let Some(len) = len_of(&w, w.entities[i].pos) else { continue };
                let lost = if w.entities[i].is_carcass || w.shown_to(P1, i) { 0.0 } else { LOST_COST };
                let scare: f32 = mates(&w).iter().zip(&mates_now).map(|(a, b)| (a - b).max(0.0)).sum();
                let score = len + lost + SCARE_COST * scare;
                nearer |= lost == 0.0 && len < now;
                if std::env::var("PLAN_DEBUG2").is_ok() {
                    eprintln!("   way {dir:?} r {r} shoot {shoot} secs {sec} len {len:.2} scare {scare:.2} lost {lost}");
                }
                if best.as_ref().is_none_or(|b| score < b.1) {
                    best = Some((Plan { staged: false, after: 0, ..plan }, score));
                }
            }
        }
        if std::env::var("PLAN_DEBUG").is_ok() {
            eprintln!("t{} slot{s} shoot {shoot} t {t:?} now {now:.2} best {:?}", self.t, best.map(|b| (b.0.dir, b.0.r, b.1)));
        }
        Some((best, now, nearer))
    }

    /// Slot `s`'s gazelle is alive and in sight, farther than `HOME_AT` from home.
    fn not_home(&self, s: usize) -> bool {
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
            !t.is_carcass && !t.is_dying() && t.hp > 0.0 && self.world.shown_to(P1, i) && is_home(&self.world, t.pos)
        })
    }

    /// The gazelle is home: pick the way to shoot it (`plan_ways`) and take its first step;
    /// with no way found, shoot from where the villager is.
    fn start_shooting(&mut self, s: usize) -> Option<Command> {
        self.slots[s].shoot = self.plan_ways(s, true).and_then(|(best, _, _)| best).map(|b| b.0);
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
                && self.world.shown_to(P1, i)
                && self.slots[s].way.is_some()
        })
    }

    /// Worth starting a push: as `push_live`, and farther than `HOME_AT` from home.
    fn push_wanted(&self, s: usize) -> bool {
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
                Some(self.sneak_move(s, id, e.pos, e.pos + Vec2::new(dx, dy).normalize() * STEP_TILES))
            }
            9 => {
                if self.exhausted(s) {
                    return None;
                }
                // A live gazelle is shot only once it is home.
                if self.not_home(s) {
                    return None;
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
            11 => (e.pos.distance(sl.last_seen) > 2.0).then(|| self.sneak_move(s, id, e.pos, sl.last_seen)),
            12 => {
                let i = self.target_idx(s)?;
                let t = &self.world.entities[i];
                if t.is_carcass || t.is_dying() || !self.world.shown_to(P1, i) {
                    return None;
                }
                let d = sl.way?.0;
                // Carrying out a way of pushing; farther: sneak round behind it, or (nowhere
                // behind it to get to) nearer it, for the planner to take over.
                if sl.hold && sl.push.on {
                    return Some(Command::Move { units: vec![id], target: e.pos });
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
                Some(c) => self.world.check_command(P1, &c).is_some_and(|k| k.allowed()),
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
        let shown = ti.is_some_and(|i| w.shown_to(P1, i));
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
                g.kind == UnitKind::Gazelle && Some(g.id) != sl.target && !g.is_carcass && !g.is_dying() && w.shown_to(P1, i)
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
        let was_active: Vec<bool> = self.slots.iter().map(|s| s.active).collect();
        let mut cmds = Vec::new();
        if !self.stops.is_empty() {
            cmds.push((P1, Command::Stop { units: std::mem::take(&mut self.stops) }));
        }
        for s in 0..SLOTS {
            if !self.slots[s].active {
                continue;
            }
            if let Some(c) = self.follow_route(s) {
                self.slots[s].push.on = false;
                cmds.push((P1, c));
                continue;
            }
            // The engine found no way to its carcass (mates stand round it against a wall)
            // and has it look for other food: send it back to its carcass each second until
            // a mate's trip home frees a spot, or the carcass is eaten up.
            if self.no_room(s) {
                cmds.push((P1, Command::Gather { units: vec![self.slots[s].vil.unwrap()], target: self.slots[s].target.unwrap() }));
                continue;
            }
            let mut a = acts[s];
            // Home and about to be shot: the planner picks where from (and the shooting way
            // being carried out goes on), whatever the policy says.
            if self.slots[s].shoot.is_some() || (a == 9 && !self.shooting(s) && self.home_live(s)) {
                if let Some(c) = self.continue_shooting(s) {
                    cmds.push((P1, c));
                }
                continue;
            }
            // Being shot but no longer home (it ran when hit): push it back first; a mate
            // pushes it: stop shooting meanwhile.
            if self.shooting_away(s) {
                if self.push_live(s) {
                    a = 12;
                } else if let Some(id) = self.slots[s].vil {
                    cmds.push((P1, Command::Stop { units: vec![id] }));
                    continue;
                }
            }
            let geo = self.push_geo(s);
            let was_on = self.slots[s].push.on;
            let on = self.slots[s].push.step_with(a, geo, u32::MAX, 0.0, u32::MAX);
            if !on {
                self.slots[s].plan = None;
                self.slots[s].no_gain = 0;
                self.slots[s].picked_at = None;
                self.slots[s].hold = false;
            }
            if on {
                let (v, t, d, len) = geo.unwrap();
                let _ = (v, t, d);
                // Home: shoot it.
                let _ = len;
                if is_home(&self.world, t) {
                    self.slots[s].push.on = false;
                    self.slots[s].plan = None;
                    self.slots[s].no_gain = 0;
                self.slots[s].picked_at = None;
                    debug_log(|| format!("t{} slot{s} push ends: home, shooting", self.t));
                    if let Some(c) = self.start_shooting(s) {
                        cmds.push((P1, c));
                    }
                    continue;
                }
                // Near enough for a way of pushing to play out within the look-ahead: carry
                // one out, picking a new one when it is done. Farther: sneak round behind.
                // (A way once picked is carried out even if getting round takes it farther.)
                if self.slots[s].plan.is_none() && v.distance(t) > PLAN_NEAR {
                } else if self.slots[s].plan.is_none() && !(self.slots[s].hold && t != self.slots[s].gz_last) {
                    // The last way is carried out (or the wait is over: the gazelle stopped
                    // running). Did it really get the gazelle nearer home?
                    let now = home_dist(&self.world, t);
                    let sl = &mut self.slots[s];
                    if let (Some(was), Some(now)) = (sl.picked_at, now) {
                        sl.no_gain = if now < was { 0 } else { sl.no_gain + 1 };
                    }
                    sl.hold = false;
                    if sl.no_gain >= 2 {
                        sl.push.on = false;
                        sl.push.gave_up = true;
                        sl.cornered = true;
                        debug_log(|| format!("t{} slot{s} push ends: cornered (twice no nearer home after a way or a wait)", self.t));
                        continue;
                    }
                    if let Some((best, now, nearer)) = self.plan_ways(s, false) {
                        let sl = &mut self.slots[s];
                        // The gazelle stands and no way of pushing tried gets it any nearer
                        // home: cornered now.
                        if !nearer && t == sl.gz_last {
                            sl.push.on = false;
                            sl.push.gave_up = true;
                            sl.cornered = true;
                            debug_log(|| format!("t{} slot{s} push ends: cornered (the gazelle stands and no way of pushing gets it nearer home)", self.t));
                            continue;
                        }
                        sl.picked_at = Some(now);
                        // Carry out the best way unless it ends worse than now; then stand
                        // still and look again once the gazelle stops running.
                        sl.plan = best.filter(|b| b.1 <= now).map(|b| b.0);
                        sl.hold = sl.plan.is_none();
                    }
                }
                self.slots[s].gz_last = t;
                let (vid, gid) = (self.slots[s].vil.unwrap(), self.world.entities[self.target_idx(s).unwrap()].id);
                let mut plan = self.slots[s].plan;
                self.slots[s].plan_to = plan.as_mut().and_then(|p| push_move(&self.world, vid, gid, p));
                if let Some(p) = plan.as_mut() {
                    p.age += 1;
                    if p.staged {
                        p.after += 1;
                    } else {
                        p.still = if v.distance(p.last) < 0.1 { p.still + 1 } else { 0 };
                    }
                    p.last = v;
                }
                if let Some(p) = plan
                    && std::env::var("PLAN_DEBUG").is_ok()
                {
                    eprintln!("t{} slot{s} plan age {} deadline {} still {} staged {} after {} to {:?} v {v:?}", self.t, p.age, p.deadline, p.still, p.staged, p.after, self.slots[s].plan_to);
                }
                self.slots[s].plan = plan.filter(|p| p.after <= PLAN_AFTER && self.slots[s].plan_to.is_some() && (p.staged || (p.age <= p.deadline && p.still < 2)));

            } else if was_on {
                if self.slots[s].push.gave_up {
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
                cmds.push((P1, c));
            }
            if let Some(i) = self.target_idx(s) {
                self.slots[s].last_pos = self.world.entities[i].pos;
            }
        }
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
        for k in 0..FRAME_SKIP {
            self.world.step(if k == 0 { &cmds } else { &[] });
            if let Some((s, _, _)) = sd
                && let Some(e) = self.slots[s].vil.and_then(|id| self.world.entity(id))
            {
                eprintln!("  f{k} pos {:.2?} {:?} phase {:?} timer {:.2} carry {:.1} path {}", e.pos, e.state, e.gather_phase, e.action_timer, e.carry_amount, e.path.len());
            }
        }
        self.t += 1;
        let dt = FRAME_SKIP as f32 / 30.0;
        let mut own = [0.0f32; SLOTS];
        for s in 0..SLOTS {
            if !was_active[s] {
                continue;
            }
            let sl_target = self.target_idx(s);
            let seen = sl_target.is_some_and(|i| self.world.shown_to(P1, i));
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

pub struct HuntGroup {
    templates: Vec<World>,
    envs: Vec<One>,
    pub outcomes: Vec<GroupOutcome>,
}

impl HuntGroup {
    pub fn new(n: usize, seed: u64, n_maps: usize, dat: Option<&DatFile>) -> Self {
        let templates: Vec<World> = (0..n_maps as u64).into_par_iter().map(|s| template(seed * 1000 + s, dat)).collect();
        let proto = One { world: templates[0].clone(), slots: vec![Slot::default(); SLOTS], tc: Vec2::ZERO, t: 0, ret: 0.0, rng: Rng::new(0), oc: GroupOutcome::default(), stops: Vec::new() };
        let envs = (0..n).map(|i| One { rng: Rng::new(seed.wrapping_mul(104_729) + i as u64), ..proto.clone() }).collect();
        HuntGroup { templates, envs, outcomes: Vec::new() }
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
                let (r, ended, d) = e.step(a);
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
            if let Some((ep, oc)) = fin {
                eps.push(ep);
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
        .filter(|e| e.owner == P1 && matches!(e.kind, UnitKind::TownCenter | UnitKind::StoragePit) && e.is_completed() && !e.is_dying())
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
        .filter(|e| e.owner == P1 && matches!(e.kind, UnitKind::TownCenter | UnitKind::StoragePit) && e.is_completed() && !e.is_dying())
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
            .filter(|e| e.owner == P1 && matches!(e.kind, UnitKind::TownCenter | UnitKind::StoragePit) && e.is_completed() && !e.is_dying())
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
