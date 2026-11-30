//! Records hunt_group episodes played by the push script (every hunter on its own), as
//! JSON for the replay page.
//!
//!   cargo run --release -p aoe-rl --bin replay_hunt_group -- [--episodes 8] [--out target/replay_hunt_group.json]

use aoe_core::{EntityState, PlayerId, UnitKind};
use aoe_rl::envs::hunt_group::{ACT, HuntGroup, OBS, SLOTS, push_group};
use aoe_rl::vecenv::VecEnv;
use std::fmt::Write;

fn arg<T: std::str::FromStr>(args: &[String], name: &str, def: T) -> T {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(def)
}

fn state(s: &EntityState) -> &'static str {
    match s {
        EntityState::Idle => "idle",
        EntityState::Move(_) => "move",
        EntityState::Gather { .. } => "gather",
        EntityState::ReturnResource { .. } => "return",
        EntityState::AttackUnit(_) => "hunt",
        _ => "other",
    }
}

fn record(env: &mut HuntGroup, want: Option<(&str, &str)>) -> Option<String> {
    let n = SLOTS;
    let (mut obs, mut mask) = (vec![0.0; n * OBS], vec![false; n * ACT]);
    let (mut rew, mut done) = (vec![0.0; n], vec![false; n]);
    env.reset(&mut obs, &mut mask);
    let (slots, tc, _) = env.view(0);
    let hunters = slots.iter().filter(|s| s.0.is_some()).count();
    if hunters < 2 {
        return None;
    }
    let w = env.world(0);
    let mut pts = vec![tc];
    for e in &w.entities {
        if e.kind == UnitKind::Gazelle || (e.owner == PlayerId(1) && matches!(e.kind, UnitKind::Villager | UnitKind::StoragePit)) {
            pts.push(e.pos);
        }
    }
    let lo = pts.iter().fold(glam::Vec2::splat(1e9), |a, p| a.min(*p)) - glam::Vec2::splat(7.0);
    let hi = pts.iter().fold(glam::Vec2::splat(-1e9), |a, p| a.max(*p)) + glam::Vec2::splat(7.0);
    let (x0, y0) = (lo.x.max(0.0) as i32, lo.y.max(0.0) as i32);
    let (x1, y1) = ((hi.x as i32).min(w.map.width as i32 - 1), (hi.y as i32).min(w.map.height as i32 - 1));
    let mut grid = String::new();
    for y in y0..=y1 {
        for x in x0..=x1 {
            let water = w.map.terrain[(y * w.map.width as i32 + x) as usize].is_water();
            grid.push(if water { '~' } else if w.map.is_walkable(x, y) { '.' } else { '#' });
        }
    }
    let pit = w.entities.iter().find(|e| e.owner == PlayerId(1) && e.kind == UnitKind::StoragePit).map(|e| e.pos);
    // Where the herd is, and which drop site is nearer to it.
    let herd: Vec<glam::Vec2> = w.entities.iter().filter(|e| e.kind == UnitKind::Gazelle).map(|e| e.pos).collect();
    let mid = herd.iter().copied().sum::<glam::Vec2>() / herd.len().max(1) as f32;
    let drop = match pit {
        None => "no-pit",
        Some(p) if p.distance(mid) < tc.distance(mid) => "pit-nearer",
        Some(_) => "tc-nearer",
    };
    if want.is_some_and(|(m, d)| m != w.config.map_type.name() || d != drop) {
        return None;
    }
    let map_name = w.config.map_type.name();
    let targets: Vec<Option<u32>> = slots.iter().map(|s| s.1.map(|t| t.0)).collect();
    let mode = if targets.iter().flatten().collect::<std::collections::HashSet<_>>().len() == 1 { "all-one" } else if targets.iter().flatten().collect::<std::collections::HashSet<_>>().len() == hunters { "all-different" } else { "mixed" };
    let mut out = format!(
        "{{\"box\":[{x0},{y0},{},{}],\"grid\":\"{grid}\",\"tc\":[{:.2},{:.2}],\"pit\":{},\"hunters\":{hunters},\"mode\":\"{mode}\",\"map\":\"{map_name}\",\"drop\":\"{drop}\",\"frames\":[",
        x1 - x0 + 1,
        y1 - y0 + 1,
        tc.x,
        tc.y,
        pit.map_or("null".to_string(), |p| format!("[{:.2},{:.2}]", p.x, p.y))
    );
    let mut first = true;
    let mut delivered = [0.0f32; SLOTS];
    let mut prev = [0.0f32; SLOTS];
    loop {
        let act: Vec<usize> = (0..n).map(|s| push_group(&obs[s * OBS..(s + 1) * OBS], &mask[s * ACT..(s + 1) * ACT])).collect();
        let (slots, _, t) = env.view(0);
        let w = env.world(0);
        if !first {
            out.push(',');
        }
        first = false;
        let dbg = env.push_debug(0);
        let mut f = format!("{{\"t\":{t},\"v\":[");
        let mut k = 0;
        for (s, (vil, tgt, active)) in slots.iter().enumerate() {
            let Some(e) = vil.and_then(|id| w.entity(id)) else { continue };
            if e.carry_amount < prev[s] {
                delivered[s] += prev[s] - e.carry_amount;
            }
            prev[s] = e.carry_amount;
            if k > 0 {
                f.push(',');
            }
            k += 1;
            let _ = write!(
                f,
                "[{s},{:.2},{:.2},\"{}\",{:.0},{},{},{},{:.0},{},{},{},{}]",
                e.pos.x,
                e.pos.y,
                state(&e.state),
                e.carry_amount,
                *active as u8,
                (obs[s * OBS + 18] > 0.0) as u8,
                tgt.map_or(0, |t| t.0),
                delivered[s],
                act[s],
                match &e.state {
                    EntityState::Gather { target, .. } => target.0,
                    _ => 0,
                },
                dbg[s].0.map_or("null".to_string(), |(p, len)| format!("[{:.2},{:.2},{:.1}]", p.x, p.y, len)),
                dbg[s].1
            );
        }
        if std::env::var("PATH_DEBUG").is_ok() && t % 50 == 0 {
            for (s, (vil, _, _)) in slots.iter().enumerate() {
                let Some(e) = vil.and_then(|id| w.entity(id)) else { continue };
                for d in w.entities.iter().filter(|d| d.owner == PlayerId(1) && matches!(d.kind, UnitKind::TownCenter | UnitKind::StoragePit)) {
                    let p = aoe_core::find_path(&w.map, e.pos, d.pos, 20_000);
                    let len: f32 = std::iter::once(e.pos).chain(p.iter().copied()).collect::<Vec<_>>().windows(2).map(|q| q[0].distance(q[1])).sum();
                    eprintln!("t{t} slot{s} at {:?} to {:?}: straight {:.1}, path {} points len {:.1} ends {:?}", e.pos, d.kind, e.pos.distance(d.pos), p.len(), len, p.last());
                }
            }
        }
        if std::env::var("TARGET_DEBUG").is_ok() {
            for (s, (_, tgt, active)) in slots.iter().enumerate() {
                if let (true, Some(e)) = (*active, tgt.and_then(|t| w.entity(t))) {
                    eprintln!("t{t} slot{s} target {:?} kind {:?} carcass {} left {} hp {} dying {}", e.id, e.kind, e.is_carcass, e.resource_left, e.hp, e.is_dying());
                }
            }
        }
        f.push_str("],\"g\":[");
        let mut k = 0;
        for (i, e) in w.entities.iter().enumerate() {
            if e.kind != UnitKind::Gazelle || (e.is_carcass && e.resource_left <= 0.0) {
                continue;
            }
            if k > 0 {
                f.push(',');
            }
            k += 1;
            let _ = write!(f, "[{},{:.2},{:.2},{},{:.0},{}]", e.id.0, e.pos.x, e.pos.y, e.is_carcass as u8, e.resource_left, w.shown_to(PlayerId(1), i) as u8);
        }
        f.push_str("]}");
        out.push_str(&f);
        env.step(&act, &mut obs, &mut mask, &mut rew, &mut done);
        // `done` is per hunter; the episode is over when its outcome is in.
        if !env.outcomes.is_empty() {
            break;
        }
    }
    let oc = *env.outcomes.last().unwrap();
    let _ = write!(out, "],\"result\":{{\"food\":{:.0},\"hunter_secs\":{:.0},\"rate\":{:.1},\"lost\":{}}}}}", oc.food, oc.hunter_secs, oc.rate(), oc.lost);
    Some(out)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out_path: String = arg(&args, "--out", "target/replay_hunt_group.json".to_string());
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    // `--per` episodes of each kind (default 2): every land map with the Storage Pit nearer the herd, the TC
    // nearer the herd, and no Storage Pit.
    // `--bench env:seq,...`: those episodes of bench_plan's eval (32 envs, seed 5001, 32 maps).
    if let Some(list) = args.iter().position(|a| a == "--bench").and_then(|i| args.get(i + 1)) {
        let mut eps = Vec::new();
        for item in list.split(',') {
            let (i, seq) = item.split_once(':').unwrap();
            let (i, seq): (usize, u32) = (i.parse().unwrap(), seq.parse().unwrap());
            let mut env = HuntGroup::new(32, 5001, 32, dat.as_ref());
            env.keep_env(i);
            let (mut obs, mut mask) = (vec![0.0; SLOTS * OBS], vec![false; SLOTS * ACT]);
            for _ in 0..seq {
                env.reset(&mut obs, &mut mask);
            }
            match record(&mut env, None) {
                Some(ep) => {
                    eprintln!("== episode {} recorded above (env {i} seq {seq})", eps.len() + 1);
                    eps.push(ep);
                }
                None => eprintln!("env {i} seq {seq}: fewer than 2 hunters, not recorded"),
            }
        }
        std::fs::write(&out_path, format!("[{}]", eps.join(","))).unwrap();
        println!("wrote {out_path} ({} episodes)", eps.len());
        return;
    }
    let mut json = String::from("[");
    let mut got = 0;
    let mut seed = 7001u64;
    let per: usize = arg(&args, "--per", 2);
    for m in [aoe_core::MapType::HillCountry, aoe_core::MapType::Highland] {
        for d in ["pit-nearer", "tc-nearer", "no-pit"].iter().flat_map(|d| std::iter::repeat_n(*d, per)) {
            let mut tries = 0;
            loop {
                tries += 1;
                let mut env = HuntGroup::new(1, seed, 32, dat.as_ref());
                seed += 13;
                if let Some(ep) = record(&mut env, Some((m.name(), d))) {
                    eprintln!("== episode {} recorded above", got + 1);
                    if got > 0 {
                        json.push(',');
                    }
                    json.push_str(&ep);
                    got += 1;
                    eprintln!("{} / {d}: seed {} ({tries} tries)", m.name(), seed - 13);
                    break;
                }
                if tries > 400 {
                    eprintln!("{} / {d}: none found", m.name());
                    break;
                }
            }
        }
    }
    json.push(']');
    std::fs::write(&out_path, json).unwrap();
    println!("wrote {out_path} ({got} episodes)");
}
