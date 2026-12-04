//! Replay "camera follow" (`--replay`, `--watch`): before a recorded command is played the
//! game holds a moment; the camera pans to the unit that gets it, a mouse cursor goes from
//! the unit to where the order points (the tile walked to, the thing clicked, the building
//! placed, shown as its ghost) and clicks; then the command is played and the game goes on.
//! `V` cycles: both sides → P1 only → P2 only → off.

use aoe_core::{Command, EntityId, PlayerId, UnitKind, World};
use glam::Vec2;
use std::collections::VecDeque;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Follow {
    Off,
    Both,
    #[cfg_attr(not(test), allow(dead_code))]
    P1,
    #[cfg_attr(not(test), allow(dead_code))]
    P2,
}

impl Follow {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn next(self) -> Self {
        match self {
            Follow::Both => Follow::P1,
            Follow::P1 => Follow::P2,
            Follow::P2 => Follow::Off,
            Follow::Off => Follow::Both,
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn label(self) -> &'static str {
        match self {
            Follow::Off => "tắt",
            Follow::Both => "cả hai phe",
            Follow::P1 => "chỉ P1",
            Follow::P2 => "chỉ P2",
        }
    }

    fn wants(self, p: PlayerId) -> bool {
        match self {
            Follow::Off => false,
            Follow::Both => true,
            Follow::P1 => p == PlayerId(1),
            Follow::P2 => p == PlayerId(2),
        }
    }
}

/// One order being shown.
#[derive(Clone)]
pub struct Show {
    pub player: PlayerId,
    pub actors: Vec<EntityId>,
    /// Where the cursor starts (the units) and ends (what the order points at).
    pub from: Vec2,
    pub to: Vec2,
    pub target: Option<EntityId>,
    pub build: Option<(UnitKind, (i32, i32))>,
    pub label: String,
    /// Seconds since it began.
    pub t: f32,
    clicked: bool,
}

/// What stays on screen a little after the click.
pub struct After {
    pub player: PlayerId,
    pub build: Option<(UnitKind, (i32, i32))>,
    pub ttl: f32,
}

/// Seconds: the camera pans to the units, the cursor travels, the click, the end.
const PAN: f32 = 0.35;
const TRAVEL: f32 = 0.45;
const CLICK: f32 = PAN + TRAVEL;
const END: f32 = CLICK + 0.25;
/// Walks shorter than this (tiles) are not shown: the policy steps a tile at a time.
const SHORT_WALK: f32 = 2.5;
/// Seconds the target and ghost stay after the click.
pub const AFTER: f32 = 1.2;

pub struct Director {
    pub follow: Follow,
    queue: VecDeque<Show>,
    pub cur: Option<Show>,
    pub after: Vec<After>,
    /// The tick whose commands are being shown (the game waits), then the one let through.
    held: Option<u64>,
    released: Option<u64>,
}

impl Director {
    pub fn new(on: bool) -> Self {
        Director { follow: if on { Follow::Both } else { Follow::Off }, queue: VecDeque::new(), cur: None, after: Vec::new(), held: None, released: None }
    }

    /// A new game: nothing pending.
    pub fn reset(&mut self) {
        self.queue.clear();
        self.cur = None;
        self.after.clear();
        self.held = None;
        self.released = None;
    }

    pub fn is_on(&self) -> bool {
        self.follow != Follow::Off
    }

    pub fn set_follow(&mut self, follow: Follow) {
        self.follow = follow;
        if self.follow == Follow::Off {
            self.queue.clear();
            self.cur = None;
            self.after.clear();
            self.held = None;
        }
    }

    pub fn toggle(&mut self) {
        self.set_follow(if self.is_on() { Follow::Off } else { Follow::Both });
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn cycle(&mut self) {
        self.set_follow(self.follow.next());
    }

    /// Whether the game should wait before playing `cmds` (the commands of `tick`): true
    /// while they are shown.
    pub fn hold(&mut self, w: &World, tick: u64, cmds: &[(PlayerId, Command)]) -> bool {
        if self.follow == Follow::Off || self.released == Some(tick) {
            return false;
        }
        if self.held == Some(tick) {
            if self.cur.is_none() && self.queue.is_empty() {
                self.held = None;
                self.released = Some(tick);
                return false;
            }
            return true;
        }
        let shows: Vec<Show> = cmds.iter().filter(|(p, _)| self.follow.wants(*p)).filter_map(|(p, c)| describe(w, *p, c)).collect();
        if shows.is_empty() {
            return false;
        }
        self.queue.extend(shows);
        self.held = Some(tick);
        true
    }

    /// Advances the show by `dt` seconds; returns where a click just happened.
    pub fn update(&mut self, dt: f32) -> Option<(Vec2, PlayerId)> {
        for a in &mut self.after {
            a.ttl -= dt;
        }
        self.after.retain(|a| a.ttl > 0.0);
        if self.cur.is_none() {
            self.cur = self.queue.pop_front();
        }
        let mut click = None;
        if let Some(s) = &mut self.cur {
            s.t += dt;
            if !s.clicked && s.t >= CLICK {
                s.clicked = true;
                click = Some((s.to, s.player));
                self.after.push(After { player: s.player, build: s.build, ttl: AFTER });
            }
            if s.t >= END {
                self.cur = None;
            }
        }
        click
    }

    /// The cursor's world position, if an order is being shown.
    pub fn cursor(&self) -> Option<Vec2> {
        let s = self.cur.as_ref()?;
        let k = ((s.t - PAN) / TRAVEL).clamp(0.0, 1.0);
        let k = k * k * (3.0 - 2.0 * k);
        Some(s.from.lerp(s.to, k))
    }

    /// Where the camera should look: the units first, then along with the cursor.
    pub fn camera_target(&self) -> Option<Vec2> {
        let s = self.cur.as_ref()?;
        if s.t < PAN { Some(s.from) } else { self.cursor() }
    }

    /// The building ghost to draw (the order being shown once the cursor is on its way,
    /// then a while after the click) and how opaque.
    pub fn ghosts(&self) -> Vec<(PlayerId, UnitKind, (i32, i32), f32)> {
        let mut out: Vec<_> = self.after.iter().filter_map(|a| a.build.map(|(k, t)| (a.player, k, t, 0.7 * (a.ttl / AFTER).min(1.0)))).collect();
        if let Some(s) = &self.cur
            && let Some((k, t)) = s.build
            && s.t >= PAN
            && !s.clicked
        {
            out.push((s.player, k, t, 0.6));
        }
        out
    }
}

/// A short Vietnamese name.
pub fn kind_name(k: UnitKind) -> String {
    match k {
        UnitKind::Villager => "dân".into(),
        UnitKind::Clubman => "lính giáo".into(),
        UnitKind::TownCenter => "TC".into(),
        UnitKind::House => "nhà dân".into(),
        UnitKind::Granary => "BG".into(),
        UnitKind::StoragePit => "BS".into(),
        UnitKind::Market => "Chợ".into(),
        UnitKind::Farm => "ruộng".into(),
        UnitKind::BerryBush => "bụi quả".into(),
        UnitKind::Tree => "cây".into(),
        UnitKind::Gazelle => "hươu".into(),
        UnitKind::Elephant => "voi".into(),
        UnitKind::Lion => "sư tử".into(),
        UnitKind::GoldMine => "mỏ vàng".into(),
        UnitKind::StoneMine => "mỏ đá".into(),
        _ => format!("{k:?}"),
    }
}

fn tech_name(t: u16) -> String {
    match t {
        101 => "lên Đời Công Cụ".into(),
        102 => "lên Đời Đồ Đồng".into(),
        103 => "lên Đời Đồ Sắt".into(),
        _ => format!("nghiên cứu #{t}"),
    }
}

/// The order `c` of `p` as something to show, if it is about units still there.
fn describe(w: &World, p: PlayerId, c: &Command) -> Option<Show> {
    let pos = |id: EntityId| w.entity(id).map(|e| e.pos);
    let name = |id: EntityId| w.entity(id).map_or_else(|| "?".to_string(), |e| if e.is_carcass { format!("xác {}", kind_name(e.kind)) } else { kind_name(e.kind) });
    let (actors, to, target, build, what): (Vec<EntityId>, Option<Vec2>, Option<EntityId>, Option<(UnitKind, (i32, i32))>, String) = match c {
        Command::Move { units, target } | Command::AttackMove { units, target } => {
            // A step of a tile or so (the policy walks a tile at a time): not worth a stop.
            let from = units.first().and_then(|&id| pos(id))?;
            if from.distance(*target) < SHORT_WALK {
                return None;
            }
            (units.clone(), Some(*target), None, None, "đi".into())
        }
        Command::AttackUnit { units, target } => (units.clone(), pos(*target), Some(*target), None, format!("đánh {}", name(*target))),
        Command::Gather { units, target } => {
            let verb = match w.entity(*target).map(|e| (e.kind, e.is_carcass)) {
                Some((_, true)) => "lấy thịt",
                Some((UnitKind::BerryBush, _)) => "hái",
                Some((UnitKind::Tree, _)) => "chặt",
                Some((UnitKind::Farm, _)) => "làm",
                Some((UnitKind::Gazelle | UnitKind::Elephant | UnitKind::Lion, _)) => "săn",
                Some((UnitKind::GoldMine | UnitKind::StoneMine, _)) => "đào",
                _ => "thu",
            };
            (units.clone(), pos(*target), Some(*target), None, format!("{verb} {}", name(*target)))
        }
        Command::DropOff { units, dropoff } => (units.clone(), pos(*dropoff), Some(*dropoff), None, format!("nộp về {}", name(*dropoff))),
        Command::Build { builders, kind, tile } => {
            let fp = kind.footprint();
            let c = Vec2::new(tile.0 as f32 + fp.0 as f32 * 0.5, tile.1 as f32 + fp.1 as f32 * 0.5);
            (builders.clone(), Some(c), None, Some((*kind, *tile)), format!("xây {}", kind_name(*kind)))
        }
        Command::RepairOrBuild { builders, target } => (builders.clone(), pos(*target), Some(*target), None, format!("xây tiếp {}", name(*target))),
        Command::Train { building, kind } => (vec![*building], pos(*building), Some(*building), None, format!("ra {}", kind_name(*kind))),
        Command::Research { building, tech } => (vec![*building], pos(*building), Some(*building), None, tech_name(*tech)),
        Command::AdvanceAge { town_center } => (vec![*town_center], pos(*town_center), Some(*town_center), None, "lên đời".into()),
        Command::Stop { units } => (units.clone(), None, None, None, "dừng".into()),
        _ => return None,
    };
    let live: Vec<Vec2> = actors.iter().filter_map(|&id| pos(id)).collect();
    if live.is_empty() {
        return None;
    }
    let from = live.iter().copied().sum::<Vec2>() / live.len() as f32;
    let who = match actors.len() {
        1 => name(actors[0]),
        n => format!("{n} {}", name(actors[0])),
    };
    Some(Show { player: p, actors, from, to: to.unwrap_or(from), target, build, label: format!("P{} {who}: {what}", p.0), t: 0.0, clicked: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An order is held while it is shown, then let through once; P2's are skipped when
    /// following P1 only.
    #[test]
    fn an_order_waits_for_its_show_then_plays() {
        let w = World::new(aoe_core::GameConfig::default(), None);
        let vil = |p: PlayerId| w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::Villager).map(|e| e.id).unwrap();
        let mv = |p: PlayerId| (p, Command::Move { units: vec![vil(p)], target: w.entity(vil(p)).unwrap().pos + Vec2::new(6.0, 0.0) });
        let mut d = Director::new(true);
        assert!(d.hold(&w, 5, &[mv(PlayerId(1))]));
        let mut clicks = 0;
        for _ in 0..200 {
            clicks += d.update(0.02).is_some() as usize;
            if !d.hold(&w, 5, &[mv(PlayerId(1))]) {
                break;
            }
        }
        assert_eq!(clicks, 1, "one click per order");
        assert!(!d.hold(&w, 5, &[mv(PlayerId(1))]), "let through once shown");
        assert_eq!(d.ghosts().len(), 0);
        d.cycle(); // P1 only
        assert!(!d.hold(&w, 9, &[mv(PlayerId(2))]), "P2's order is not shown");
        assert!(d.hold(&w, 9, &[mv(PlayerId(1))]));
        // A one-tile step is not shown.
        let step = (PlayerId(1), Command::Move { units: vec![vil(PlayerId(1))], target: w.entity(vil(PlayerId(1))).unwrap().pos + Vec2::new(1.5, 0.0) });
        let mut d = Director::new(true);
        assert!(!d.hold(&w, 3, &[step]));
    }

    #[test]
    fn toggle_switches_between_both_and_off() {
        let w = World::new(aoe_core::GameConfig::default(), None);
        let vil = |p: PlayerId| w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::Villager).map(|e| e.id).unwrap();
        let mv = |p: PlayerId| (p, Command::Move { units: vec![vil(p)], target: w.entity(vil(p)).unwrap().pos + Vec2::new(6.0, 0.0) });

        let mut d = Director::new(true);
        assert!(d.is_on());
        assert_eq!(d.follow, Follow::Both);
        assert!(d.hold(&w, 5, &[mv(PlayerId(1)), mv(PlayerId(2))]));
        d.update(0.9);
        assert!(d.cur.is_some());

        d.toggle();
        assert!(!d.is_on());
        assert_eq!(d.follow, Follow::Off);
        assert!(d.cur.is_none());
        assert!(d.ghosts().is_empty());
        assert!(!d.hold(&w, 6, &[mv(PlayerId(1))]));
        assert!(!d.hold(&w, 6, &[mv(PlayerId(2))]));

        d.toggle();
        assert!(d.is_on());
        assert_eq!(d.follow, Follow::Both);
        assert!(d.hold(&w, 7, &[mv(PlayerId(1))]));
        assert!(d.hold(&w, 8, &[mv(PlayerId(2))]));
    }
}
