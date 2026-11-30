//! Fuzz tests for the RL action checks (`World::check_command`, src/world/mask.rs).
//!
//! 1. `check.engine` must equal "the command changed the world": the world is cloned, one
//!    copy steps with the command and one without, and the two are compared.
//! 2. Random commands (valid or not) never panic and keep basic invariants.
//!
//! `cargo test --release -p aoe-core --test mask` runs short versions; the M0 sizes
//! (1M random commands) run with `-- --ignored`.

use aoe_assets::DatFile;
use aoe_core::{Command, EntityId, GameConfig, MapSize, PlayerId, ScriptedAi, UnitKind, World};
use glam::Vec2;

fn dat() -> Option<DatFile> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    path.exists().then(|| DatFile::load_file(&path).unwrap())
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> Option<T> {
        (!v.is_empty()).then(|| v[self.below(v.len())])
    }
}

/// Two-sided game on Tiny (teams 2 and 3, both "human" so unit AI keeps orders), played by
/// ScriptedAi for `secs` game-seconds so that buildings, queues and armies exist.
fn mid_game(dat: Option<&DatFile>, seed: u64, secs: u64) -> World {
    let mut cfg = GameConfig::default();
    cfg.map_size = MapSize::Tiny;
    cfg.seed = seed;
    cfg.pop_limit = 50;
    for (i, p) in cfg.players.iter_mut().enumerate() {
        p.is_human = true;
        p.team = 2 + (i % 2) as u8;
    }
    let mut w = World::new(cfg, dat);
    let mut a1 = ScriptedAi::new(PlayerId::PLAYER1);
    let mut a2 = ScriptedAi::new(PlayerId::PLAYER2);
    for pi in [1, 2] {
        let r = &mut w.players[pi].resources;
        r.food += 2000.0;
        r.wood += 2000.0;
        r.gold += 1000.0;
        r.stone += 500.0;
    }
    for _ in 0..secs * 30 {
        let mut c = a1.decide(&w);
        c.extend(a2.decide(&w));
        w.step(&c);
    }
    w
}

/// Both players build a Granary and a Storage Pit with all villagers, so that advancing to
/// the Tool Age becomes possible (ScriptedAi rarely gets there).
fn with_age_buildings(mut w: World) -> World {
    for kind in [UnitKind::Granary, UnitKind::StoragePit] {
        let mut cmds = Vec::new();
        for p in [PlayerId(1), PlayerId(2)] {
            let vils: Vec<EntityId> =
                w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).map(|e| e.id).collect();
            let c = w.player_spawns[p.0 as usize - 1];
            if let Some(tile) = w.find_build_spot_near(p, kind, c, 4, 14) {
                cmds.push((p, Command::Build { builders: vils, kind, tile }));
            }
        }
        w.step(&cmds);
        for _ in 0..30 * 60 {
            w.step(&[]);
        }
    }
    w
}

fn random_command(w: &World, rng: &mut Rng) -> (PlayerId, Command) {
    let p = PlayerId(1 + rng.below(2) as u8);
    let own: Vec<EntityId> = w.entities.iter().filter(|e| e.owner == p).map(|e| e.id).collect();
    let all: Vec<EntityId> = w.entities.iter().map(|e| e.id).collect();
    let units: Vec<EntityId> = (0..1 + rng.below(3)).filter_map(|_| rng.pick(&own)).collect();
    let any = |rng: &mut Rng| rng.pick(&all).unwrap_or(EntityId(0));
    let kind = UnitKind::ALL[rng.below(UnitKind::ALL.len())];
    let base = w.player_spawns.get(p.0 as usize - 1).copied().unwrap_or(Vec2::splat(20.0));
    let tile = (
        base.x as i32 + rng.below(25) as i32 - 12,
        base.y as i32 + rng.below(25) as i32 - 12,
    );
    let cmd = match rng.below(7) {
        0 => Command::Move { units, target: Vec2::new(tile.0 as f32 + 0.5, tile.1 as f32 + 0.5) },
        1 => Command::AttackUnit { units, target: any(rng) },
        2 => Command::Gather { units, target: any(rng) },
        3 => {
            // Half the time: a building of ours and a unit it lists as trainable.
            let b = rng.pick(&own).unwrap_or(EntityId(0));
            let bk = w.entity(b).map(|e| e.kind);
            let listed = bk.map(|k| w.trainable_at(p, k)).unwrap_or_default();
            let kind = if rng.below(2) == 0 { rng.pick(&listed).unwrap_or(kind) } else { kind };
            Command::Train { building: b, kind }
        }
        4 => Command::Build { builders: units, kind, tile },
        5 => {
            let tcs: Vec<EntityId> =
                w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::TownCenter).map(|e| e.id).collect();
            let tc = if rng.below(2) == 0 { rng.pick(&tcs) } else { None };
            Command::AdvanceAge { town_center: tc.or_else(|| rng.pick(&own)).unwrap_or(EntityId(0)) }
        }
        _ => {
            let b = rng.pick(&own).unwrap_or(EntityId(0));
            let listed = w.entity(b).map(|e| w.researchable_at(p, e.kind)).unwrap_or_default();
            let tech = if rng.below(2) == 0 { rng.pick(&listed) } else { None }
                .unwrap_or_else(|| rng.below(w.techs().len().max(1)));
            Command::Research { building: b, tech: tech as u16 }
        }
    };
    (p, cmd)
}

fn listed_units(c: &Command) -> Vec<EntityId> {
    match c {
        Command::Move { units, .. } | Command::AttackUnit { units, .. } | Command::Gather { units, .. } => units.clone(),
        Command::Build { builders, .. } => builders.clone(),
        _ => Vec::new(),
    }
}

fn digest(w: &World) -> String {
    format!("{:?}|{:?}|{:?}", w.entities, w.players, w.projectiles)
}

fn kind_name(c: &Command) -> &'static str {
    match c {
        Command::Move { .. } => "Move",
        Command::AttackUnit { .. } => "AttackUnit",
        Command::Gather { .. } => "Gather",
        Command::Train { .. } => "Train",
        Command::Build { .. } => "Build",
        Command::AdvanceAge { .. } => "AdvanceAge",
        Command::Research { .. } => "Research",
        _ => "other",
    }
}

fn engine_check_matches(samples: usize) {
    let dat = dat();
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut mismatches: Vec<String> = Vec::new();
    let mut accepted = std::collections::BTreeMap::<&str, (usize, usize)>::new();
    for (seed, secs) in [(1u64, 60u64), (2, 240), (3, 480)] {
        let mut w = mid_game(dat.as_ref(), seed, secs);
        if seed == 3 {
            w = with_age_buildings(w);
            for pi in [1, 2] {
                w.players[pi].resources.food += 2000.0;
            }
        }
        for _ in 0..samples / 3 {
            let (p, cmd) = random_command(&w, &mut rng);
            let Some(check) = w.check_command(p, &cmd) else { continue };
            let mut a = w.clone();
            let mut b = w.clone();
            a.step(&[(p, cmd.clone())]);
            // Baseline: a command that is surely rejected but names the same units. `step`
            // calls `ai_tasked_by_player` for every command, accepted or not, which re-tasks
            // the player's own listed units to their current action (kept as in the engine;
            // see docs/RL_DESIGN.md). Only the extra effect of `cmd` is compared.
            b.step(&[(p, Command::AttackUnit { units: listed_units(&cmd), target: EntityId(u32::MAX) })]);
            let changed = digest(&a) != digest(&b);
            let slot = accepted.entry(kind_name(&cmd)).or_default();
            slot.0 += 1;
            slot.1 += check.engine as usize;
            if changed != check.engine && mismatches.len() < 20 {
                mismatches.push(format!("seed {seed} t{secs}s {p:?} engine={} changed={changed}: {cmd:?}", check.engine));
            }
        }
    }
    eprintln!("samples per command (total, engine-accepted): {accepted:?}");
    assert!(mismatches.is_empty(), "check.engine disagrees with apply_command:\n{}", mismatches.join("\n"));
    for (k, (n, ok)) in &accepted {
        assert!(*ok > 0 && ok < n, "{k}: fuzz never produced both valid and invalid commands ({ok}/{n})");
    }
}

fn random_commands_never_panic(steps: usize, per_step: usize) {
    let dat = dat();
    let mut rng = Rng(12345);
    let mut w = mid_game(dat.as_ref(), 9, 30);
    for s in 0..steps {
        let cmds: Vec<_> = (0..per_step).map(|_| random_command(&w, &mut rng)).collect();
        w.step(&cmds);
        if s % 50 == 0 {
            for p in &w.players {
                let r = p.resources;
                assert!(r.food >= -1e-3 && r.wood >= -1e-3 && r.gold >= -1e-3 && r.stone >= -1e-3, "negative bank {r:?}");
            }
            for e in &w.entities {
                assert!(e.hp <= e.max_hp + 1e-3 && e.hp.is_finite() && e.pos.is_finite(), "bad entity {:?}", e.kind);
            }
        }
        if w.winner.is_some() {
            w = mid_game(dat.as_ref(), 10 + s as u64, 30);
        }
    }
}

#[test]
fn engine_check_matches_apply_command() {
    engine_check_matches(1500);
}

#[test]
fn random_commands_short() {
    random_commands_never_panic(2_000, 20); // 40k commands
}

#[test]
#[ignore = "M0 size: ~1M random commands, run with --ignored"]
fn random_commands_1m() {
    random_commands_never_panic(50_000, 20);
}

#[test]
#[ignore = "M0 size, run with --ignored"]
fn engine_check_matches_apply_command_large() {
    engine_check_matches(15_000);
}

#[test]
fn foreign_units_in_a_command_are_not_touched() {
    // FIXED 2026-11-29: `ai_tasked_by_player` ignored ownership, so P1 could stop or re-task
    // P2's units by naming their ids in any command.
    let dat = dat();
    let w = mid_game(dat.as_ref(), 2, 120);
    // P2 villagers that are busy (gathering etc.).
    let victims: Vec<EntityId> = w
        .entities
        .iter()
        .filter(|e| e.owner == PlayerId(2) && e.kind == UnitKind::Villager && !e.is_idle())
        .map(|e| e.id)
        .collect();
    assert!(!victims.is_empty());
    let mut a = w.clone();
    let mut b = w.clone();
    // P1 "stops" P2's villagers: apply_command rejects it (not P1's units).
    a.step(&[(PlayerId(1), Command::Stop { units: victims.clone() })]);
    b.step(&[]);
    for _ in 0..30 {
        a.step(&[]);
        b.step(&[]);
    }
    let changed: Vec<_> = victims
        .iter()
        .filter(|&&v| format!("{:?}", a.entity(v).map(|e| (&e.state, &e.ai))) != format!("{:?}", b.entity(v).map(|e| (&e.state, &e.ai))))
        .collect();
    assert!(changed.is_empty(), "P1's Stop changed {} of {} P2 villagers", changed.len(), victims.len());
}

