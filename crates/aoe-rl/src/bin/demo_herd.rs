//! Plays the herd lesson's starts (`demo_starts --lessons herd`) with a script and saves
//! them as demonstrations, as a person would with `aoe-client --play`: each villager takes
//! a gazelle, walks round it (never in front of it, on the home side), stands behind it
//! and steps on, so it runs home.
//!
//!   cargo run --release -p aoe-rl --bin demo_herd -- [--starts demos/starts_herd] [--out demos/played]

use aoe_core::{Command, EntityId, PlayerId, Replay, UnitKind, World};
use aoe_rl::envs::lessons::{HERD_HOME, HERD_NEAR, Lesson, Track, home};
use glam::Vec2;

fn arg(args: &[String], name: &str, def: &str) -> String {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned()).unwrap_or_else(|| def.to_string())
}

/// How the script plays: how far behind its gazelle (tiles) a villager stands to push (a
/// gazelle runs from a unit within 3 tiles), how wide it walks round one it must not scare
/// the wrong way, every how many frames it gives its orders again. Each start is played
/// with each of `WAYS` and the best game kept.
#[derive(Clone, Copy)]
struct Way {
    push: f32,
    round: f32,
    every: u64,
}
const WAYS: [Way; 6] = [
    Way { push: 2.0, round: 6.0, every: 15 },
    Way { push: 1.5, round: 6.0, every: 15 },
    Way { push: 2.0, round: 7.0, every: 10 },
    Way { push: 1.5, round: 7.0, every: 10 },
    Way { push: 2.0, round: 5.0, every: 20 },
    Way { push: 1.0, round: 6.0, every: 15 },
];

/// A side turned 90°.
fn perp(v: Vec2) -> Vec2 {
    Vec2::new(-v.y, v.x)
}

/// Where villager at `v` should go for its gazelle at `g` (home at `h`).
fn goal(v: Vec2, g: Vec2, h: Vec2, way: Way) -> Vec2 {
    let out = (g - h).normalize_or_zero();
    let behind = g + out * way.push;
    let rel = v - g;
    // On the far side already (or beside it, far enough): straight to the spot behind.
    if rel.dot(out) > 0.5 || rel.length() > way.round + 2.0 && rel.dot(out) > -1.0 {
        return behind;
    }
    // On the home side: round it, on the side the villager is on, wide enough not to scare it.
    let side = if rel.dot(perp(out)) >= 0.0 { perp(out) } else { -perp(out) };
    if rel.dot(out) < -1.0 { g + side * way.round } else { g + side * way.round * 0.7 + out * way.round * 0.8 }
}

fn play(start: &Replay, dat: Option<&aoe_assets::DatFile>, way: Way) -> (Replay, f32) {
    let mut w = World::new(start.config.clone(), dat);
    if let Some(s) = &start.setup {
        w.apply_setup(s);
    }
    let p = PlayerId(1);
    let mut r = Replay::new(0, start.config.clone());
    r.setup = start.setup.clone();
    r.lesson = start.lesson.clone();
    r.note = format!("{} (ván mẫu do script chơi)", start.note);
    let h = home(&w, p).unwrap();
    let herd: Vec<EntityId> = w.entities.iter().filter(|e| e.kind == UnitKind::Gazelle && e.pos.distance(h) < HERD_NEAR).map(|e| e.id).collect();
    let vils: Vec<EntityId> = w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).map(|e| e.id).collect();
    let mut t = Track::default();
    let lesson = Lesson::Herd;
    let mut last: Vec<Option<Vec2>> = vec![None; vils.len()];
    while w.tick < start.ticks {
        let mut cmds = Vec::new();
        if w.tick % way.every == 0 {
            let pos = |id: EntityId| w.entity(id).map(|e| e.pos);
            // The gazelles still out, farthest from home first; each to the nearest free villager.
            let mut out: Vec<Vec2> = herd.iter().filter_map(|&g| pos(g)).filter(|g| g.distance(h) > HERD_HOME - 1.0).collect();
            out.sort_by(|a, b| b.distance(h).total_cmp(&a.distance(h)));
            let mut free: Vec<usize> = (0..vils.len()).collect();
            let mut goals: Vec<Option<Vec2>> = vec![None; vils.len()];
            for g in &out {
                if free.is_empty() {
                    break;
                }
                let j = *free.iter().min_by(|&&a, &&b| pos(vils[a]).unwrap().distance(*g).total_cmp(&pos(vils[b]).unwrap().distance(*g))).unwrap();
                free.retain(|&x| x != j);
                goals[j] = Some(goal(pos(vils[j]).unwrap(), *g, h, way));
            }
            // Villagers with no gazelle of their own back up the farthest one, from its sides.
            if let Some(&far) = out.first() {
                let o = (far - h).normalize_or_zero();
                for (n, &j) in free.iter().enumerate() {
                    let side = if n % 2 == 0 { perp(o) } else { -perp(o) };
                    goals[j] = Some(goal(pos(vils[j]).unwrap(), far + side * 2.5, h, way));
                }
            }
            for (j, g) in goals.into_iter().enumerate() {
                let Some(g) = g else { continue };
                let g = Vec2::new(g.x.clamp(1.0, w.map.width as f32 - 1.5), g.y.clamp(1.0, w.map.height as f32 - 1.5));
                // A new order only when the goal moved (as a person clicks again).
                if last[j].is_none_or(|l| l.distance(g) > 0.75) {
                    cmds.push((p, Command::Move { units: vec![vils[j]], target: g }));
                    last[j] = Some(g);
                }
            }
        }
        r.record(&w, &cmds);
        w.step(&cmds);
        r.after_step(&w);
        lesson.track(&w, p, &mut t);
        if lesson.finished(&w, [t].iter()) {
            break;
        }
    }
    let score = lesson.score(&w, p, &t).unwrap_or(0.0);
    (r, score)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let starts = arg(&args, "--starts", "demos/starts_herd");
    let out = std::path::PathBuf::from(arg(&args, "--out", "demos/played"));
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    let mut files: Vec<_> = std::fs::read_dir(&starts).expect("--starts").filter_map(|e| e.ok().map(|e| e.path())).filter(|f| f.extension().is_some_and(|x| x == "json")).collect();
    files.sort();
    std::fs::create_dir_all(&out).unwrap();
    for f in files {
        let start: Replay = serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
        if start.lesson != "herd" {
            continue;
        }
        let (r, score) = WAYS.iter().map(|&way| play(&start, dat.as_ref(), way)).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        let name = f.file_name().unwrap();
        std::fs::write(out.join(name), serde_json::to_string(&r).unwrap()).unwrap();
        println!("{}: điểm {score:.2}, {:.1} phút, {} lệnh", name.to_string_lossy(), r.ticks as f32 / 1800.0, r.cmds.len());
    }
}
