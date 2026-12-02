//! Benchmarks `skills::harvest`: building the drop site at the sources against carrying to
//! the TC, on the same settings. Per episode: a real 1v1 start (`hunt::template`, its own
//! bushes and trees), 3–5 villagers 2–6 tiles from the TC, and
//! * berries: one bush cluster on our side (nearer our TC than the enemy's) picked at
//!   random, gathered to the end;
//! * wood: the tree nearest a random point 6–15 tiles from the TC, `--wood` wood (200).
//!
//! Ends when the skill is done, or after 20 game minutes. Wood counts net of the Storage
//! Pit's 120 wood when one is built; the rate is per villager-minute of the whole skill.
//!
//!   cargo run --release -p aoe-rl --bin bench_harvest -- [--episodes 300] [--wood 200]

use aoe_core::fog::SightArea;
use aoe_core::{EntityId, UnitKind, World};
use aoe_env::scenario::open_tile_near;
use aoe_rl::envs::hunt::template;
use aoe_rl::rng::Rng;
use aoe_rl::skills::harvest::Harvest;
use aoe_rl::skills::{Belief, Ctx, EmitStats, P1, Skill, Status};
use glam::Vec2;
use rayon::prelude::*;

#[derive(Default, Clone, Copy)]
struct Res {
    ok: bool,
    got: f32,
    secs: f32,
    vils: usize,
    dist: f32,
    no_spot: bool,
    built_at: f32,
    /// What the drop site cost (of the same resource when it is wood).
    cost: f32,
}

const MAX_SECS: u32 = 20 * 60;

fn world_cluster(w: &World, first: EntityId, gap: f32) -> Vec<EntityId> {
    let Some(k) = w.entity(first).map(|e| e.kind) else { return Vec::new() };
    let all: Vec<(EntityId, Vec2)> = w.entities.iter().filter(|e| e.kind == k && e.resource_left > 0.0).map(|e| (e.id, e.pos)).collect();
    let mut out = vec![first];
    let mut i = 0;
    while i < out.len() {
        let p = w.entity(out[i]).map_or(Vec2::ZERO, |e| e.pos);
        for &(id, q) in &all {
            if !out.contains(&id) && p.distance(q) <= gap {
                out.push(id);
            }
        }
        i += 1;
    }
    out
}

fn run(base: &World, seed: u64, wood: Option<f32>, build: bool) -> Res {
    let mut rng = Rng::new(seed);
    let mut w = base.clone();
    w.retain_entities(|e| !(e.owner == P1 && e.kind == UnitKind::Villager));
    let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().pos;
    let first = if wood.is_some() {
        let p = tc + Vec2::from_angle(rng.range(0.0, std::f32::consts::TAU)) * rng.range(6.0, 15.0);
        w.entities.iter().filter(|e| e.kind == UnitKind::Tree).min_by(|a, b| a.pos.distance(p).total_cmp(&b.pos.distance(p))).map(|e| e.id)
    } else {
        // Clusters on our side: nearer our TC than the enemy's.
        let enemy = w.entities.iter().find(|e| e.owner != P1 && !e.owner.is_gaia() && e.kind == UnitKind::TownCenter).map_or(Vec2::splat(-1e6), |e| e.pos);
        let mut seen: Vec<EntityId> = Vec::new();
        let mut clusters = Vec::new();
        for e in w.entities.iter().filter(|e| e.kind == UnitKind::BerryBush && e.pos.distance(tc) < e.pos.distance(enemy)) {
            if !seen.contains(&e.id) {
                let c = world_cluster(&w, e.id, 3.0);
                seen.extend(&c);
                clusters.push(e.id);
            }
        }
        (!clusters.is_empty()).then(|| clusters[rng.below(clusters.len())])
    };
    let Some(first) = first else { return Res::default() };
    let n = 3 + rng.below(3);
    let vils: Vec<EntityId> = (0..n)
        .map(|_| {
            let b = rng.range(0.0, std::f32::consts::TAU);
            let p = open_tile_near(&w, tc + Vec2::from_angle(b) * rng.range(2.0, 6.0));
            w.spawn_entity(P1, UnitKind::Villager, p, 0, 1.0, (p.x as i32, p.y as i32))
        })
        .collect();
    // Reveal the chosen cluster or tree stand once (as if scouted) before updating Belief.
    let fp = w.entity(first).unwrap().pos;
    let areas: Vec<SightArea> = if wood.is_some() {
        vec![SightArea::Circle { player: P1.0, x: fp.x as i32, y: fp.y as i32, r: 6 }]
    } else {
        world_cluster(&w, first, 3.0)
            .into_iter()
            .filter_map(|id| w.entity(id))
            .map(|e| SightArea::Circle { player: P1.0, x: e.pos.x as i32, y: e.pos.y as i32, r: 5 })
            .collect()
    };
    for &a in &areas {
        w.fog.explore(a);
    }
    let mut belief = Belief::new(&w, P1);
    for &a in &areas {
        w.fog.unexplore(a);
    }
    belief.update(&w);

    let mut sk = Harvest::new(&belief, &vils, first, build, wood);
    let c = sk.sources.iter().filter_map(|&b| w.entity(b)).map(|b| b.pos).sum::<Vec2>() / sk.sources.len().max(1) as f32;
    let mut res = Res { vils: n, dist: c.distance(tc), secs: MAX_SECS as f32, ..Default::default() };
    let mut cmds = Vec::new();
    let mut stats = EmitStats::default();
    for f in 0..30 * MAX_SECS {
        let now = std::mem::take(&mut cmds);
        w.step(&now);
        belief.update(&w);
        let mut ctx = Ctx::new(&mut w, P1, &mut cmds, &mut stats);
        let st = sk.step(&mut ctx, &belief);
        if std::env::var("HV_TRACE").is_ok_and(|v| v.parse::<u64>().ok() == Some(seed)) && f % 150 == 0 {
            eprintln!("t{} delivered {} cmds {:?}", f / 30, sk.delivered, cmds);
            for &v in &vils {
                let e = w.entity(v).unwrap();
                eprintln!("   {:?} {:.1?} carry {} {:?}", v, e.pos, e.carry_amount, e.state);
            }
        }
        if res.built_at == 0.0 && sk.site.is_some() {
            res.built_at = f as f32 / 30.0;
        }
        if st != Status::Running {
            res.ok = st == Status::Done;
            res.secs = f as f32 / 30.0;
            break;
        }
    }
    if !res.ok && std::env::var("HV_FAILS").is_ok() {
        let alive = vils.iter().filter(|&&v| w.entity(v).is_some_and(|e| !e.is_dying())).count();
        eprintln!("fail seed {seed} wood {wood:?} build {build}: delivered {}, {alive}/{} alive, sources left {}", sk.delivered, vils.len(), sk.sources.iter().filter(|&&b| w.entity(b).is_some_and(|b| b.resource_left > 0.0)).count());
    }
    res.got = sk.delivered;
    if sk.site.is_some() && wood.is_some() {
        res.cost = w.unit_cost(P1, aoe_rl::skills::harvest::site_for(UnitKind::Tree)).wood;
    }
    res.no_spot = sk.no_spot;
    res
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |name: &str, def: f32| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(def);
    let n = arg("--episodes", 300.0) as u64;
    let wood_amount = arg("--wood", 200.0);
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    let maps: Vec<World> = (1..=16).map(|s| template(s, dat.as_ref())).collect();
    let st = maps[0].stats_for(P1);
    println!(
        "Granary {:?}, Storage Pit {:?}; bush {} food, tree {} wood",
        st.cost(UnitKind::Granary),
        st.cost(UnitKind::StoragePit),
        st.get(UnitKind::BerryBush).initial_resource,
        st.get(UnitKind::Tree).initial_resource
    );
    for wood in [None, Some(wood_amount)] {
        for build in [false, true] {
            let rs: Vec<Res> = (0..n).into_par_iter().map(|k| run(&maps[k as usize % maps.len()], 2000 + k, wood, build)).collect();
            let rs: Vec<&Res> = rs.iter().filter(|r| r.vils > 0).collect();
            let name = format!("{} {}", if wood.is_some() { "wood   " } else { "berries" }, if build { "build site" } else { "to TC     " });
            let show = |label: &str, rs: &[&Res]| {
                let m = rs.len().max(1) as f32;
                let got: f32 = rs.iter().map(|r| r.got - r.cost).sum();
                let vmin: f32 = rs.iter().map(|r| r.secs * r.vils as f32 / 60.0).sum();
                println!(
                    "{name} {label:<12}: {:>3} eps; done {:>3.0}%, got {:>4.0}/ep (net of the site's wood), {:.1} tiles from the TC, {:>4.1} per villager-minute, {:>4.0} s/ep, site up at {:.0} s, no spot {}",
                    rs.len(),
                    rs.iter().filter(|r| r.ok).count() as f32 / m * 100.0,
                    got / m,
                    rs.iter().map(|r| r.dist).sum::<f32>() / m,
                    got / vmin.max(1e-3),
                    rs.iter().map(|r| r.secs).sum::<f32>() / m,
                    rs.iter().map(|r| r.built_at).sum::<f32>() / rs.iter().filter(|r| r.built_at > 0.0).count().max(1) as f32,
                    rs.iter().filter(|r| r.no_spot).count()
                );
            };
            show("all", &rs);
            for (lo, hi) in [(0.0, 10.0), (10.0, 16.0), (16.0, 999.0)] {
                let part: Vec<&Res> = rs.iter().copied().filter(|r| r.dist >= lo && r.dist < hi).collect();
                if !part.is_empty() {
                    show(&format!("{lo:.0}–{hi:.0} tiles"), &part);
                }
            }
        }
    }
}
