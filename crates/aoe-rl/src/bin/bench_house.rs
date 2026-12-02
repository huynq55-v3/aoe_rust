//! Benchmarks `skills::build` with Houses: on 16 maps (`hunt::template`), 1 or 2 of the
//! start villagers build 1–4 Houses one after another near the TC (within 12 tiles).
//! Reports the share built, spot failures, seconds per House, the pop cap gained, and on
//! which frame the foundation appears after the command.
//!
//!   cargo run --release -p aoe-rl --bin bench_house

use aoe_core::UnitKind;
use aoe_rl::envs::hunt::template;
use aoe_rl::skills::build::Build;
use aoe_rl::skills::{Belief, Ctx, EmitStats, P1, Skill, Status};

fn main() {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    for builders in [1usize, 2] {
        let (mut ok, mut failed, mut secs, mut cap, mut tries) = (0, 0, 0.0f32, 0i32, 0);
        let mut appear = Vec::new();
        for seed in 1..=16 {
            let mut w = template(seed, dat.as_ref());
            w.player_mut(P1).resources.wood = 1000.0;
            let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().pos;
            let vils: Vec<_> = w.entities.iter().filter(|e| e.owner == P1 && e.kind == UnitKind::Villager).map(|e| e.id).take(builders).collect();
            for _ in 0..4 {
                tries += 1;
                let cap0 = w.player(P1).pop_cap as i32;
                let houses0 = w.entities.iter().filter(|e| e.owner == P1 && e.kind == UnitKind::House).count();
                let mut b = Build::new(&vils, UnitKind::House, tc, 12);
                let mut belief = Belief::new(&w, P1);
                let mut stats = EmitStats::default();
                let mut cmds = Vec::new();
                let mut st = Status::Running;
                let mut f = 0;
                let mut seen = false;
                while f < 30 * 300 {
                    let now = std::mem::take(&mut cmds);
                    w.step(&now);
                    belief.update(&w);
                    let mut ctx = Ctx::new(&mut w, P1, &mut cmds, &mut stats);
                    st = b.step(&mut ctx, &belief);
                    if !seen && w.entities.iter().filter(|e| e.owner == P1 && e.kind == UnitKind::House).count() > houses0 {
                        seen = true;
                        appear.push(f);
                    }
                    f += 1;
                    if st != Status::Running {
                        break;
                    }
                }
                w.step(&cmds);
                if st == Status::Done {
                    ok += 1;
                    secs += f as f32 / 30.0;
                    cap += w.player(P1).pop_cap as i32 - cap0;
                } else {
                    failed += 1;
                }
            }
        }
        appear.sort();
        println!(
            "{builders} builder(s): {ok}/{tries} Houses built, {failed} failed, {:.1} s per House (walk included), pop cap +{:.1} per House, foundation appears at frame {} (median) after the command",
            secs / ok.max(1) as f32,
            cap as f32 / ok.max(1) as f32,
            appear.get(appear.len() / 2).copied().unwrap_or(0)
        );
    }
}
