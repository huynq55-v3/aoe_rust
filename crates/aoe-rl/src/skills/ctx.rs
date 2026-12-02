//! Shared execution context, command-mask gate, and graceful cargo drain for skills.

use super::Belief;
use aoe_core::{Command, EntityId, EntityState, PlayerId, World};
use std::sync::OnceLock;

fn log_blocks() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("CTX_LOG_BLOCKS").is_some())
}

/// Safety timeout for [`drain_cargo`] (30 game-seconds) so an unreachable drop site
/// cannot stall cancellation forever.
pub const DRAIN_TIMEOUT_TICKS: u32 = 30 * 30;

/// Counters for commands emitted or blocked by [`World::check_command`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct EmitStats {
    pub emitted: u64,
    pub blocked_engine: u64,
    pub blocked_policy: u64,
    pub blocked_gather: u64,
    pub blocked_build: u64,
    pub blocked_train: u64,
    pub blocked_move: u64,
    pub blocked_attack: u64,
    pub blocked_age: u64,
    pub blocked_other: u64,
}

impl EmitStats {
    #[inline]
    pub fn blocked_total(&self) -> u64 {
        self.blocked_engine + self.blocked_policy
    }

    pub fn merge(&mut self, other: &Self) {
        self.emitted += other.emitted;
        self.blocked_engine += other.blocked_engine;
        self.blocked_policy += other.blocked_policy;
        self.blocked_gather += other.blocked_gather;
        self.blocked_build += other.blocked_build;
        self.blocked_train += other.blocked_train;
        self.blocked_move += other.blocked_move;
        self.blocked_attack += other.blocked_attack;
        self.blocked_age += other.blocked_age;
        self.blocked_other += other.blocked_other;
    }

    fn record_block(&mut self, engine: bool, cmd: &Command) {
        if !engine {
            self.blocked_engine += 1;
        } else {
            self.blocked_policy += 1;
        }
        match cmd {
            Command::Gather { .. } => self.blocked_gather += 1,
            Command::Build { .. } => self.blocked_build += 1,
            Command::Train { .. } => self.blocked_train += 1,
            Command::Move { .. } | Command::AttackMove { .. } => self.blocked_move += 1,
            Command::AttackUnit { .. } => self.blocked_attack += 1,
            Command::AdvanceAge { .. } => self.blocked_age += 1,
            _ => self.blocked_other += 1,
        }
    }
}

/// Shared per-step skill execution context enforcing [`World::check_command`].
pub struct Ctx<'a> {
    pub world: &'a mut World,
    pub player: PlayerId,
    cmds: &'a mut Vec<(PlayerId, Command)>,
    pub stats: &'a mut EmitStats,
}

impl<'a> Ctx<'a> {
    pub fn new(
        world: &'a mut World,
        player: PlayerId,
        cmds: &'a mut Vec<(PlayerId, Command)>,
        stats: &'a mut EmitStats,
    ) -> Self {
        Self { world, player, cmds, stats }
    }

    /// Emits `cmd` for `self.player` only if [`World::check_command`] allows it.
    /// Unmasked commands (`Stop`, `DropOff`, `RepairOrBuild`, `Untrain`) pass whenever
    /// their target unit list is non-empty.
    pub fn emit(&mut self, cmd: Command) -> bool {
        match &cmd {
            Command::Stop { units } | Command::DropOff { units, .. } if units.is_empty() => {
                return false;
            }
            Command::RepairOrBuild { builders, .. } if builders.is_empty() => {
                return false;
            }
            _ => {}
        }
        if let Some(chk) = self.world.check_command(self.player, &cmd)
            && !chk.allowed()
        {
            self.stats.record_block(chk.engine, &cmd);
            if log_blocks() && self.stats.blocked_total() <= 20 {
                eprintln!("[ctx block t={}] {chk:?} {cmd:?}", self.world.tick);
            }
            return false;
        }
        self.cmds.push((self.player, cmd));
        self.stats.emitted += 1;
        true
    }
}

/// Drops off any carried resources from `units` before stopping and releasing them.
///
/// Returns `true` once all alive units are empty-handed (or no valid drop site exists, or
/// [`DRAIN_TIMEOUT_TICKS`] elapsed) and non-idle units have been ordered to `Stop`.
pub fn drain_cargo(ctx: &mut Ctx, belief: &Belief, units: &[EntityId], drain_ticks: &mut u32) -> bool {
    *drain_ticks = drain_ticks.saturating_add(1);
    let mut alive = Vec::new();
    for &id in units {
        if let Some(u) = belief.own_entity(id)
            && u.is_alive()
        {
            alive.push(u);
        }
    }
    if alive.is_empty() {
        return true;
    }

    let mut pending_dropoff = false;
    if *drain_ticks <= DRAIN_TIMEOUT_TICKS {
        let mut to_stop_idle = Vec::new();
        for &u in &alive {
            if u.carry_amount > 0.0
                && let Some(rt) = u.carry_type
                && let Some(site) = belief.own_drop_site(rt, u.carry_from_hunt, u.pos)
            {
                pending_dropoff = true;
                if !matches!(u.state, EntityState::ReturnResource { dropoff, .. } if dropoff == site) {
                    ctx.emit(Command::DropOff { units: vec![u.id], dropoff: site });
                }
            } else if !matches!(u.state, EntityState::Idle) {
                to_stop_idle.push(u.id);
            }
        }
        if pending_dropoff {
            if !to_stop_idle.is_empty() {
                ctx.emit(Command::Stop { units: to_stop_idle });
            }
            return false;
        }
    }

    let to_stop: Vec<EntityId> = alive
        .into_iter()
        .filter(|u| !matches!(u.state, EntityState::Idle))
        .map(|u| u.id)
        .collect();
    if !to_stop.is_empty() {
        ctx.emit(Command::Stop { units: to_stop });
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envs::hunt::template;
    use crate::skills::P1;
    use aoe_core::UnitKind;
    use glam::Vec2;

    #[test]
    fn ctx_emit_blocks_invalid_and_fogged_commands_and_tracks_stats() {
        let mut w = template(1, None);
        let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap();
        let tc_id = tc.id;
        let tc_pos = tc.pos;
        let vil_id = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::Villager).unwrap().id;

        // Spawn a tree inside Unexplored fog far from the TC.
        let hidden_tree_pos = Vec2::new((tc_pos.x + 30.0).min(w.map.width as f32 - 3.0), tc_pos.y);
        let tree_id = w.spawn_entity(
            PlayerId::GAIA,
            UnitKind::Tree,
            hidden_tree_pos,
            0,
            1.0,
            (hidden_tree_pos.x as i32, hidden_tree_pos.y as i32),
        );
        // Spawn a visible gazelle next to TC.
        let gz_pos = Vec2::new(tc_pos.x + 2.0, tc_pos.y);
        let gz_id = w.spawn_entity(PlayerId::GAIA, UnitKind::Gazelle, gz_pos, 0, 1.0, (gz_pos.x as i32, gz_pos.y as i32));
        w.step(&[]);

        let mut cmds = Vec::new();
        let mut stats = EmitStats::default();
        let mut ctx = Ctx::new(&mut w, P1, &mut cmds, &mut stats);

        // 1. Policy block: Gather on unexplored fog tree.
        assert!(!ctx.emit(Command::Gather { units: vec![vil_id], target: tree_id }));
        assert_eq!(ctx.stats.blocked_policy, 1);
        assert_eq!(ctx.stats.blocked_gather, 1);

        // 2. Engine block: AdvanceAge without buildings/food.
        assert!(!ctx.emit(Command::AdvanceAge { town_center: tc_id }));
        assert_eq!(ctx.stats.blocked_engine, 1);
        assert_eq!(ctx.stats.blocked_age, 1);

        // 3. Policy block: Build House on unexplored tile.
        assert!(!ctx.emit(Command::Build {
            builders: vec![vil_id],
            kind: UnitKind::House,
            tile: (hidden_tree_pos.x as i32, hidden_tree_pos.y as i32),
        }));
        assert_eq!(ctx.stats.blocked_build, 1);

        // 4. Allowed: Gather on visible gazelle + unmasked Stop.
        assert!(ctx.emit(Command::Gather { units: vec![vil_id], target: gz_id }));
        assert!(ctx.emit(Command::Stop { units: vec![vil_id] }));
        assert_eq!(ctx.stats.emitted, 2);
        assert_eq!(cmds.len(), 2);
    }

    #[test]
    fn harvest_cancel_drops_off_cargo_before_releasing() {
        use crate::skills::harvest::Harvest;
        use crate::skills::{Skill, Status};

        let mut w = template(1, None);
        let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().pos;
        let tree_pos = Vec2::new(tc.x + 2.5, tc.y);
        let tree_id = w.spawn_entity(
            PlayerId::GAIA,
            UnitKind::Tree,
            tree_pos,
            0,
            1.0,
            (tree_pos.x as i32, tree_pos.y as i32),
        );
        let vils: Vec<EntityId> = w
            .entities
            .iter()
            .filter(|e| e.owner == P1 && e.kind == UnitKind::Villager)
            .take(2)
            .map(|e| e.id)
            .collect();
        w.step(&[]);

        let mut belief = Belief::new(&w, P1);
        let mut sk = Harvest::new(&belief, &vils, tree_id, false, None);
        let mut cmds = Vec::new();
        let mut stats = EmitStats::default();

        // Run until at least one villager is carrying wood.
        let mut carrying_seen = false;
        for _ in 0..30 * 20 {
            let now = std::mem::take(&mut cmds);
            w.step(&now);
            belief.update(&w);
            let mut ctx = Ctx::new(&mut w, P1, &mut cmds, &mut stats);
            assert_eq!(sk.step(&mut ctx, &belief), Status::Running);
            if vils.iter().any(|&v| belief.own_entity(v).is_some_and(|u| u.carry_amount > 0.0)) {
                carrying_seen = true;
                break;
            }
        }
        assert!(carrying_seen, "villager should carry wood before cancel");
        let wood_before = belief.resources_stock.wood;

        let mut ctx = Ctx::new(&mut w, P1, &mut cmds, &mut stats);
        let st0 = sk.cancel(&mut ctx, &belief);
        assert_eq!(st0, Status::Running, "must keep running while carrying cargo");

        let mut cancelled = false;
        for _ in 0..30 * 15 {
            let now = std::mem::take(&mut cmds);
            w.step(&now);
            belief.update(&w);
            let mut ctx = Ctx::new(&mut w, P1, &mut cmds, &mut stats);
            if sk.step(&mut ctx, &belief) == Status::Cancelled {
                cancelled = true;
                break;
            }
        }
        assert!(cancelled, "harvest cancel should complete once cargo is dropped off");
        assert!(belief.resources_stock.wood > wood_before, "carried wood must be dropped off before release");
        assert!(sk.units().is_empty());
        for &v in &vils {
            let u = belief.own_entity(v).unwrap();
            assert_eq!(u.carry_amount, 0.0);
        }
        w.step(&std::mem::take(&mut cmds));
        for &v in &vils {
            assert!(matches!(w.entity(v).unwrap().state, EntityState::Idle));
        }
    }

    #[test]
    fn gazelle_and_elephant_cancel_drop_off_cargo_or_stop_cleanly() {
        use crate::skills::elephant::{ElephantHunt, Way};
        use crate::skills::gazelle::{GazelleHunt, HuntWay};
        use crate::skills::{Skill, Status};

        // Part A: GazelleHunt (InPlace) drops off hunted meat before releasing.
        let mut w = template(1, None);
        let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().pos;
        let gz_pos = aoe_env::scenario::open_tile_near(&w, tc + Vec2::new(2.5, 0.0));
        let gz_id = w.spawn_entity(PlayerId::GAIA, UnitKind::Gazelle, gz_pos, 0, 1.0, (gz_pos.x as i32, gz_pos.y as i32));
        w.entities.iter_mut().find(|e| e.id == gz_id).unwrap().hp = 3.0;
        let vils: Vec<EntityId> = w
            .entities
            .iter()
            .filter(|e| e.owner == P1 && e.kind == UnitKind::Villager)
            .take(2)
            .map(|e| e.id)
            .collect();
        w.step(&[]);

        let mut belief = Belief::new(&w, P1);
        let mut gsk = GazelleHunt::new(&w, &belief, &vils, vec![gz_id], HuntWay::InPlace);
        let mut cmds = Vec::new();
        let mut stats = EmitStats::default();
        let mut carried = false;
        for _ in 0..30 * 25 {
            let now = std::mem::take(&mut cmds);
            w.step(&now);
            belief.update(&w);
            let mut ctx = Ctx::new(&mut w, P1, &mut cmds, &mut stats);
            assert_eq!(gsk.step(&mut ctx, &belief), Status::Running);
            if vils.iter().any(|&v| belief.own_entity(v).is_some_and(|u| u.carry_amount > 0.0)) {
                carried = true;
                break;
            }
        }
        assert!(carried, "gazelle hunter should carry meat before cancel");
        let food_before = belief.resources_stock.food;

        let mut ctx = Ctx::new(&mut w, P1, &mut cmds, &mut stats);
        assert_eq!(gsk.cancel(&mut ctx, &belief), Status::Running);
        let mut g_done = false;
        for _ in 0..30 * 15 {
            let now = std::mem::take(&mut cmds);
            w.step(&now);
            belief.update(&w);
            let mut ctx = Ctx::new(&mut w, P1, &mut cmds, &mut stats);
            if gsk.step(&mut ctx, &belief) == Status::Cancelled {
                g_done = true;
                break;
            }
        }
        assert!(g_done, "gazelle cancel must finish after meat dropoff");
        assert!(belief.resources_stock.food > food_before, "carried meat must be dropped off");

        // Part B: ElephantHunt mid-lure/hunt stops cleanly when empty and cancels immediately.
        let mut w2 = template(1, None);
        let tc2 = w2.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().pos;
        let el_pos = Vec2::new(tc2.x + 6.0, tc2.y);
        let el_id = w2.spawn_entity(PlayerId::GAIA, UnitKind::Elephant, el_pos, 0, 1.0, (el_pos.x as i32, el_pos.y as i32));
        let vils2: Vec<EntityId> = w2
            .entities
            .iter()
            .filter(|e| e.owner == P1 && e.kind == UnitKind::Villager)
            .map(|e| e.id)
            .collect();
        w2.step(&[]);

        let mut b2 = Belief::new(&w2, P1);
        let mut esk = ElephantHunt::new(&w2, &b2, el_id, &vils2, Way::Direct).unwrap();
        let mut cmds2 = Vec::new();
        let mut stats2 = EmitStats::default();
        for _ in 0..10 {
            let now = std::mem::take(&mut cmds2);
            w2.step(&now);
            b2.update(&w2);
            let mut ctx = Ctx::new(&mut w2, P1, &mut cmds2, &mut stats2);
            assert_eq!(esk.step(&mut ctx, &b2), Status::Running);
        }
        let mut ctx = Ctx::new(&mut w2, P1, &mut cmds2, &mut stats2);
        assert_eq!(esk.cancel(&mut ctx, &b2), Status::Cancelled);
        w2.step(&cmds2);
        for &v in &vils2 {
            assert!(matches!(w2.entity(v).unwrap().state, EntityState::Idle));
        }
    }
}
