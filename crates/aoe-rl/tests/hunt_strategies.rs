//! Measured on the engine: how 3 villagers should take a gazelle herd.
//!   A "pile on": all three shoot one gazelle and butcher one carcass at a time.
//!   B "one each": every villager shoots and butchers its own gazelle.
//!   C "herd home": the three stand on an arc behind the herd and push the whole herd
//!     towards the TC, then play B once every gazelle is within 6 tiles (or after 3 min).
//!   D "herd, then pile on": as C, then A.
//!
//!   cargo test --release -p aoe-rl --test hunt_strategies -- --ignored --nocapture

use aoe_core::{CivChoice, CivId, Command, EntityId, EntityState, MapSize, PlayerId, UnitKind, World};
use aoe_env::scenario::{open_tile_near, two_side_config};
use glam::Vec2;

const P1: PlayerId = PlayerId(1);

fn dat() -> Option<aoe_assets::DatFile> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap())
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Plan {
    PileOn,
    OneEach,
    HerdHome,
    HerdThenPile,
}

struct Setup {
    w: World,
    tc: Vec2,
    vils: Vec<EntityId>,
    herd: Vec<EntityId>,
}

fn setup(seed: u64, dist: f32, dat: Option<&aoe_assets::DatFile>) -> Option<Setup> {
    let mut cfg = two_side_config(MapSize::Tiny, 1, 1, seed);
    for s in &mut cfg.players {
        s.civ = CivChoice::Fixed(CivId::Greek);
    }
    let mut w = World::new(cfg, dat);
    w.retain_entities(|e| !e.kind.is_wildlife());
    let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter)?.pos;
    let vils: Vec<EntityId> = w.entities.iter().filter(|e| e.owner == P1 && e.kind == UnitKind::Villager).map(|e| e.id).collect();
    // A direction whose herd centre is open and not near the map edge.
    let (mw, mh) = (w.map.width as f32, w.map.height as f32);
    let centre = (0..16).map(|k| {
        let a = (seed as f32 * 0.7) + k as f32 * std::f32::consts::TAU / 16.0;
        tc + Vec2::new(a.cos(), a.sin()) * dist
    }).find(|c| c.x > 4.0 && c.y > 4.0 && c.x < mw - 4.0 && c.y < mh - 4.0 && w.map.is_walkable(c.x as i32, c.y as i32))?;
    let mut herd = Vec::new();
    for off in [Vec2::new(-1.0, -1.0), Vec2::new(1.0, -1.0), Vec2::new(-1.0, 1.0), Vec2::new(1.0, 1.0)] {
        let p = open_tile_near(&w, centre + off);
        herd.push(w.spawn_entity(PlayerId::GAIA, UnitKind::Gazelle, p, 0, 1.0, (p.x as i32, p.y as i32)));
    }
    Some(Setup { w, tc, vils, herd })
}

/// Food delivered after 2, 4, 8 min, food lost to decay by 8 min, gazelles within 6 tiles
/// of the TC when the push ended (C only).
fn run(s: &mut Setup, plan: Plan) -> ([f32; 3], f32, usize) {
    let mut out = [0.0; 3];
    let mut own: Vec<Option<EntityId>> = vec![None; s.vils.len()];
    let mut pushing = matches!(plan, Plan::HerdHome | Plan::HerdThenPile);
    let mut home = 0;
    let food = |w: &World| w.player(P1).stats.gathered.food;
    for d in 0..960u32 {
        let w = &s.w;
        let alive = |id: EntityId| w.entity(id).filter(|e| !e.is_carcass && !e.is_dying());
        let meat = |id: EntityId| w.entity(id).filter(|e| e.is_carcass && e.resource_left > 0.0);
        let mut cmds = Vec::new();
        if pushing {
            let live: Vec<EntityId> = s.herd.iter().copied().filter(|&g| alive(g).is_some()).collect();
            let far: Vec<EntityId> = live.iter().copied().filter(|&g| alive(g).unwrap().pos.distance(s.tc) > 6.0).collect();
            if far.is_empty() || d >= 360 {
                pushing = false;
                home = live.len() - far.len();
            } else {
                // Villager i pushes the far gazelle ranked i by angle around the TC.
                let mut far = far;
                far.sort_by(|a, b| {
                    let ang = |g: EntityId| { let v = alive(g).unwrap().pos - s.tc; v.y.atan2(v.x) };
                    ang(*a).total_cmp(&ang(*b))
                });
                for (i, &v) in s.vils.iter().enumerate() {
                    let g = alive(far[i * far.len() / s.vils.len()]).unwrap().pos;
                    let spot = g + (g - s.tc).normalize_or_zero() * 1.2;
                    cmds.push((P1, Command::Move { units: vec![v], target: spot }));
                }
            }
        }
        if !pushing {
            for (i, &v) in s.vils.iter().enumerate() {
                let Some(e) = w.entity(v) else { continue };
                if !matches!(e.state, EntityState::Idle) {
                    continue;
                }
                let target = match plan {
                    Plan::PileOn | Plan::HerdThenPile => {
                        // Carcass with meat nearest the TC, else the live gazelle nearest the TC.
                        let pick = |f: &dyn Fn(EntityId) -> Option<Vec2>| s.herd.iter().copied().filter_map(|g| f(g).map(|p| (g, p.distance(s.tc)))).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0);
                        pick(&|g| meat(g).map(|e| e.pos)).or_else(|| pick(&|g| alive(g).map(|e| e.pos)))
                    }
                    _ => {
                        // Keep my own gazelle while it has meat; else take one nobody owns.
                        if own[i].is_some_and(|g| alive(g).is_none() && meat(g).is_none()) {
                            own[i] = None;
                        }
                        if own[i].is_none() {
                            let taken: Vec<EntityId> = own.iter().flatten().copied().collect();
                            own[i] = s.herd.iter().copied()
                                .filter(|g| !taken.contains(g) && (alive(*g).is_some() || meat(*g).is_some()))
                                .min_by(|a, b| {
                                    let dd = |g: EntityId| w.entity(g).unwrap().pos.distance(e.pos);
                                    dd(*a).total_cmp(&dd(*b))
                                })
                                // Everything is taken: help with any meat left.
                                .or_else(|| s.herd.iter().copied().find(|g| meat(*g).is_some() || alive(*g).is_some()));
                        }
                        own[i]
                    }
                };
                if let Some(t) = target {
                    cmds.push((P1, Command::Gather { units: vec![v], target: t }));
                }
            }
        }
        for k in 0..15 {
            s.w.step(if k == 0 { &cmds } else { &[] });
        }
        match d + 1 {
            240 => out[0] = food(&s.w),
            480 => out[1] = food(&s.w),
            960 => out[2] = food(&s.w),
            _ => {}
        }
    }
    let w = &s.w;
    let left: f32 = s.herd.iter().filter_map(|&g| w.entity(g)).map(|e| e.resource_left.max(0.0)).sum();
    let carried: f32 = s.vils.iter().filter_map(|&v| w.entity(v)).map(|e| e.carry_amount).sum();
    let total = 150.0 * s.herd.len() as f32;
    (out, (total - out[2] - left - carried).max(0.0), home)
}

#[test]
#[ignore = "measurement"]
fn hunt_strategies() {
    let d = dat();
    for dist in [4.0, 10.0, 18.0] {
        for plan in [Plan::PileOn, Plan::OneEach, Plan::HerdHome, Plan::HerdThenPile] {
            let (mut f, mut lost, mut home, mut n) = ([0.0f32; 3], 0.0, 0usize, 0);
            for seed in 0..16 {
                let Some(mut s) = setup(seed, dist, d.as_ref()) else { continue };
                let (o, l, h) = run(&mut s, plan);
                for k in 0..3 {
                    f[k] += o[k];
                }
                lost += l;
                home += h;
                n += 1;
            }
            let n = n as f32;
            println!(
                "herd at {dist:>4} tiles  {:<12} food 2min {:>4.0}  4min {:>4.0}  8min {:>4.0}  decayed by 8min {:>4.0}{}",
                format!("{plan:?}"),
                f[0] / n,
                f[1] / n,
                f[2] / n,
                lost / n,
                if matches!(plan, Plan::HerdHome | Plan::HerdThenPile) { format!("  gazelles brought within 6 tiles {:.1}/4", home as f32 / n) } else { String::new() }
            );
        }
    }
}

#[test]
#[ignore = "measurement"]
fn starting_herds_on_real_maps() {
    let d = dat();
    for seed in 0..12 {
        let mut cfg = two_side_config(if seed % 2 == 0 { MapSize::Tiny } else { MapSize::Small }, 1, 1, seed);
        for s in &mut cfg.players {
            s.civ = CivChoice::Fixed(CivId::Greek);
        }
        let w = World::new(cfg, d.as_ref());
        let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().pos;
        let mut g: Vec<(f32, f32)> = w.entities.iter().filter(|e| e.kind == UnitKind::Gazelle).map(|e| (e.pos.distance(tc), e.resource_left)).collect();
        g.sort_by(|a, b| a.0.total_cmp(&b.0));
        let near: Vec<String> = g.iter().take_while(|x| x.0 < 30.0).map(|x| format!("{:.0}", x.0)).collect();
        let ele = w.entities.iter().filter(|e| e.kind == UnitKind::Elephant && e.pos.distance(tc) < 30.0).count();
        println!("seed {seed}: gazelles within 30 tiles of P1's TC: {} at {near:?} (food each {:?}); elephants within 30: {ele}", near.len(), g.first().map(|x| x.1));
    }
}
