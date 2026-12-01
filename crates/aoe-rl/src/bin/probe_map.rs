//! What the map generator puts round P1 on the `bench_age` maps, next to the DAT's random
//! map script (the original's tables): berries, gazelles, elephants, lions, trees.
//!
//!   cargo run --release -p aoe-rl --bin probe_map -- [--maps 8]

use aoe_core::UnitKind;
use aoe_rl::envs::age_up::start;
use aoe_rl::skills::P1;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let maps: u64 = args.iter().position(|a| a == "--maps").and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(8);
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = aoe_assets::DatFile::load_file(&path).unwrap();
    let kinds = [UnitKind::BerryBush, UnitKind::Gazelle, UnitKind::Elephant, UnitKind::Lion];
    for (mi, name) in [(7usize, "Hill Country"), (4, "Highland")] {
        println!("DAT script {name} (maps[{mi}]): objects (id, per group ± var, groups, player, land, radius)");
        for o in &dat.random_maps[mi].objects {
            if let Some(k) = kinds.iter().find(|k| k.dat_id() as i32 == o.obj_id) {
                println!("  {k:?} id {}: {} ± {} x {} groups, player {}, land {}, radius {}..{}", o.obj_id, o.object_number_per_group, o.object_number_variance, o.number_of_groups, o.player_id, o.land_id, o.land_inner_radius, o.land_outer_radius);
            }
        }
    }
    for seed in 1..=maps {
        let w = start(seed, Some(&dat));
        let tc = w.entities.iter().find(|e| e.owner == P1 && e.kind == UnitKind::TownCenter).unwrap().pos;
        let mut line = format!("map {seed} ({}x{}):", w.map.width, w.map.height);
        for k in kinds {
            let d: Vec<f32> = w.entities.iter().filter(|e| e.kind == k).map(|e| e.pos.distance(tc)).collect();
            let near = d.iter().filter(|&&x| x <= 20.0).count();
            let mid = d.iter().filter(|&&x| x > 20.0 && x <= 40.0).count();
            line += &format!("  {k:?} {} (≤20: {near}, 20–40: {mid})", d.len());
        }
        let trees = w.entities.iter().filter(|e| e.kind == UnitKind::Tree && e.pos.distance(tc) <= 20.0).count();
        line += &format!("  trees ≤20: {trees}");
        println!("{line}");
    }
}
