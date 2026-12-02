//! Records scripted `LênĐời2` games (`skills::age`, the `bench_age` setting) as JSON for
//! the replay page: the map, P1's fog, then one frame a second with the villagers (and
//! their job), P1's buildings, the wildlife and bushes P1 sees, the stock, and the script's
//! log lines.
//!
//!   cargo run --release -p aoe-rl --bin replay_age -- [--maps 1,3,8,23] [--vils 8] [--out target/replay_age.json]

use aoe_core::{Age, CivChoice, CivId, FogState, MapSize, MapType, UnitKind, World};
use aoe_env::scenario::two_side_config;
use aoe_rl::skills::age::AgeUp;
use aoe_rl::skills::{Belief, Ctx, EmitStats, P1, Skill, Status};
use std::fmt::Write;

fn start(seed: u64, dat: Option<&aoe_assets::DatFile>) -> World {
    let size = if seed % 2 == 0 { MapSize::Tiny } else { MapSize::Small };
    let mut cfg = two_side_config(size, 1, 1, seed);
    cfg.map_type = MapType::HillCountry;
    for s in &mut cfg.players {
        s.civ = CivChoice::Fixed(CivId::Shang);
    }
    World::new(cfg, dat)
}

fn fog(w: &World) -> Vec<u8> {
    let (mw, mh) = (w.map.width as i32, w.map.height as i32);
    (0..mh)
        .flat_map(|y| (0..mw).map(move |x| (x, y)))
        .map(|(x, y)| match w.view_state(P1, x, y) {
            FogState::Unexplored => 0,
            FogState::Explored => 1,
            FogState::Visible => 2,
        })
        .collect()
}

fn kind(k: UnitKind) -> Option<&'static str> {
    Some(match k {
        UnitKind::Gazelle => "gazelle",
        UnitKind::Elephant => "elephant",
        UnitKind::Lion => "lion",
        UnitKind::BerryBush => "bush",
        UnitKind::TownCenter => "tc",
        UnitKind::House => "house",
        UnitKind::Granary => "granary",
        UnitKind::StoragePit => "pit",
        UnitKind::Barracks => "barracks",
        _ => return None,
    })
}

fn record(seed: u64, vils: usize, dat: Option<&aoe_assets::DatFile>) -> String {
    let mut w = start(seed, dat);
    let mut belief = Belief::new(&w, P1);
    let mut stats = EmitStats::default();
    let mut sk = AgeUp::new(&belief, vils);
    let (mw, mh) = (w.map.width, w.map.height);
    let mut grid = String::new();
    for y in 0..mh as i32 {
        for x in 0..mw as i32 {
            let water = w.map.terrain[y as usize * mw + x as usize].is_water();
            let tree = w.entities.iter().any(|e| e.kind == UnitKind::Tree && e.pos.x as i32 == x && e.pos.y as i32 == y);
            grid.push(if water { '~' } else if tree { 'T' } else if w.map.is_walkable(x, y) { '.' } else { '#' });
        }
    }
    let enemy: Vec<String> = w.entities.iter().filter(|e| e.kind == UnitKind::TownCenter && e.owner != P1).map(|e| format!("[{:.1},{:.1}]", e.pos.x, e.pos.y)).collect();
    let mut last = fog(&w);
    let fog0: String = last.iter().map(|b| (b'0' + b) as char).collect();
    let mut frames = Vec::new();
    let mut cmds = Vec::new();
    let mut logged = 0;
    let mut tool = None;
    for f in 0..30 * 30 * 60u32 {
        let now = std::mem::take(&mut cmds);
        w.step(&now);
        belief.update(&w);
        let mut ctx = Ctx::new(&mut w, P1, &mut cmds, &mut stats);
        let st = sk.step(&mut ctx, &belief);
        if f % 30 == 0 || st != Status::Running {
            let now = fog(&w);
            let diff: Vec<String> = last.iter().zip(&now).enumerate().filter(|(_, (a, b))| a != b).map(|(i, (_, b))| format!("{i},{b}")).collect();
            last = now;
            let units: Vec<String> = w
                .entities
                .iter()
                .filter(|e| e.owner == P1 && e.kind == UnitKind::Villager && !e.is_dying())
                .map(|e| format!("[{:.2},{:.2},\"{}\",{:.0},{:.2}]", e.pos.x, e.pos.y, sk.job_of(e.id), e.carry_amount, e.hp / e.max_hp.max(1.0)))
                .collect();
            let things: Vec<String> = w
                .entities
                .iter()
                .enumerate()
                .filter(|(_, e)| !e.is_dying() && (e.owner == P1 || e.owner.is_gaia()))
                .filter(|(i, e)| e.owner == P1 || w.shown_to(P1, *i))
                .filter(|(_, e)| !(e.kind == UnitKind::BerryBush && e.resource_left <= 0.0))
                .filter_map(|(_, e)| {
                    let k = kind(e.kind)?;
                    let k = if e.is_carcass { "carcass" } else { k };
                    Some(format!("[\"{k}\",{:.1},{:.1},{}]", e.pos.x, e.pos.y, if e.is_completed() || !e.kind.is_building() { 1 } else { 0 }))
                })
                .collect();
            let p = w.player(P1);
            let r = p.resources;
            let logs: Vec<String> = sk.log[logged..].iter().filter(|l| !l.contains('[')).map(|l| format!("{l:?}")).collect();
            logged = sk.log.len();
            frames.push(format!(
                "{{\"t\":{},\"food\":{:.0},\"wood\":{:.0},\"pop\":{},\"cap\":{},\"age\":{},\"u\":[{}],\"o\":[{}],\"d\":[{}],\"log\":[{}]}}",
                f / 30,
                r.food,
                r.wood,
                p.pop,
                p.pop_cap,
                if p.age == Age::Tool { 2 } else if p.researching_age.is_some() { 1 } else { 0 },
                units.join(","),
                things.join(","),
                diff.join(","),
                logs.join(",")
            ));
        }
        if tool.is_none() && w.player(P1).age == Age::Tool {
            tool = Some(f / 30);
        }
        if st != Status::Running {
            break;
        }
    }
    let mut out = String::new();
    let _ = write!(
        out,
        "{{\"map\":{seed},\"vils\":{vils},\"tool\":{},\"w\":{mw},\"h\":{mh},\"grid\":\"{grid}\",\"enemy\":[{}],\"fog0\":\"{fog0}\",\"frames\":[{}]}}",
        tool.map_or("null".into(), |t| t.to_string()),
        enemy.join(","),
        frames.join(",")
    );
    out
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1)).cloned();
    let maps: Vec<u64> = get("--maps").unwrap_or("1,3,8,23".into()).split(',').filter_map(|x| x.parse().ok()).collect();
    let vils: usize = get("--vils").and_then(|v| v.parse().ok()).unwrap_or(8);
    let out = get("--out").unwrap_or("target/replay_age.json".into());
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    let eps: Vec<String> = maps.iter().map(|&m| record(m, vils, dat.as_ref())).collect();
    std::fs::write(&out, format!("[{}]", eps.join(","))).unwrap();
    println!("wrote {out} ({} games)", eps.len());
}
