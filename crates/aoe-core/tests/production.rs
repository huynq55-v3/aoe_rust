//! Production queue (`TRIBE_Building_Object::add_to_production_queue`,
//! `update_production_queue`, `TRIBE_Action_Make_Obj`).

use aoe_assets::DatFile;
use aoe_core::{Command, EntityId, GameConfig, MapSize, PlayerId, UnitKind, World};

const P1: PlayerId = PlayerId::PLAYER1;

fn dat() -> Option<DatFile> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    path.exists().then(|| DatFile::load_file(&path).unwrap())
}

fn game(dat: &DatFile) -> (World, EntityId) {
    let mut cfg = GameConfig::default();
    cfg.seed = 5;
    cfg.map_size = MapSize::Small;
    let mut w = World::new(cfg, Some(dat));
    let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().id;
    let p = w.player_mut(P1);
    p.resources.food = 2000.0;
    p.resources.wood = 2000.0;
    (w, tc)
}

fn queue(w: &World, b: EntityId) -> usize {
    w.entity(b).unwrap().train_queue.len()
}

fn food(w: &World) -> f32 {
    w.player(P1).resources.food
}

fn count(w: &World, k: UnitKind) -> usize {
    w.entities.iter().filter(|e| e.owner == P1 && e.kind == k && !e.is_dying()).count()
}

/// No queue limit: each click pays and adds one; a right click takes the last one back.
#[test]
fn the_queue_has_no_limit_and_untrain_refunds() {
    let Some(dat) = dat() else { return };
    let (mut w, tc) = game(&dat);
    let f0 = food(&w);
    let c = w.stats_for(P1).get(UnitKind::Villager).cost.food;
    let cmds: Vec<_> = (0..12).map(|_| (P1, Command::Train { building: tc, kind: UnitKind::Villager })).collect();
    w.step(&cmds);
    assert_eq!(queue(&w, tc), 12);
    assert_eq!(food(&w), f0 - 12.0 * c);
    w.step(&[(P1, Command::Untrain { building: tc, kind: UnitKind::Villager })]);
    assert_eq!(queue(&w, tc), 11);
    assert_eq!(food(&w), f0 - 11.0 * c);
}

/// Queuing another unit than the last one empties the queue first, every unit refunded.
#[test]
fn another_unit_empties_the_queue() {
    let Some(dat) = dat() else { return };
    let (mut w, tc) = game(&dat);
    let f0 = food(&w);
    w.step(&[(P1, Command::Train { building: tc, kind: UnitKind::Villager }), (P1, Command::Train { building: tc, kind: UnitKind::Villager })]);
    w.step(&[]);
    assert!(w.entity(tc).unwrap().train_queue[0].work_done > 0.0);
    // Tool Age (tech 101, at the town center) made available; researching it cancels the
    // queue.
    w.tech[1].tech_state[101] = 1;
    let tech = Some(101usize).filter(|&t| w.research_blocker(P1, tc, t).is_none());
    if let Some(t) = tech {
        w.step(&[(P1, Command::Research { building: tc, tech: t as u16 })]);
        let q = &w.entity(tc).unwrap().train_queue;
        assert_eq!(q.len(), 1, "only the research is left");
        let spent = f0 - food(&w);
        let research = 500.0;
        assert!((spent - research).abs() < 0.01, "the two villagers were refunded (spent {spent})");
    } else {
        panic!("no research at the town center");
    }
}

/// A different unit empties the queue (refunded).
#[test]
fn a_different_unit_replaces_the_queue() {
    let Some(dat) = dat() else { return };
    let (mut w, _) = game(&dat);
    let tile = {
        let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap();
        (tc.pos.x as i32 + 4, tc.pos.y as i32 + 4)
    };
    let fp = UnitKind::Barracks.footprint();
    w.map.set_building_footprint(tile, fp, UnitKind::Barracks, true);
    let pos = glam::Vec2::new(tile.0 as f32 + fp.0 as f32 * 0.5, tile.1 as f32 + fp.1 as f32 * 0.5);
    let b = w.spawn_entity(P1, UnitKind::Barracks, pos, 0, 1.0, tile);
    let f0 = food(&w);
    let clubs: Vec<_> = (0..3).map(|_| (P1, Command::Train { building: b, kind: UnitKind::Clubman })).collect();
    w.step(&clubs);
    assert_eq!(queue(&w, b), 3);
    // Axemen made available (as after Bronze Age's tool tech).
    w.tech[1].masters.get_mut(&UnitKind::Axeman.dat_id()).unwrap().static_ext.available = 1;
    w.step(&[(P1, Command::Train { building: b, kind: UnitKind::Axeman })]);
    let q = &w.entity(b).unwrap().train_queue;
    assert_eq!(q.len(), 1, "the clubmen are gone");
    let axe = w.stats_for(P1).get(UnitKind::Axeman).cost;
    assert!((food(&w) - (f0 - axe.food)).abs() < 0.01, "clubmen refunded");
    let _ = f0;
}

/// The training speed is the building's `work_rate`.
#[test]
fn training_goes_at_the_buildings_work_rate() {
    let Some(dat) = dat() else { return };
    let run = |rate: f32| {
        let (mut w, tc) = game(&dat);
        w.tech[1].masters.get_mut(&109).unwrap().moving_ext.work_rate = rate;
        let n0 = count(&w, UnitKind::Villager);
        w.step(&[(P1, Command::Train { building: tc, kind: UnitKind::Villager })]);
        let mut t = 0;
        while count(&w, UnitKind::Villager) == n0 {
            w.step(&[]);
            t += 1;
            assert!(t < 30 * 120);
        }
        t
    };
    let (a, b) = (run(1.0), run(2.0));
    assert!((a as f32 / b as f32 - 2.0).abs() < 0.1, "{a} vs {b}");
}
