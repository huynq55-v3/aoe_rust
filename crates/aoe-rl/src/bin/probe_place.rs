//! Prints `check_build_placement` codes for a Granary round a point on a `bench_age` map
//! (fog revealed): 0 ok, 2 terrain, 3 slope, 6 an object in the way, 7 off the map.
//!   cargo run --release -p aoe-rl --bin probe_place -- <map> <x> <y> [r]

use aoe_core::{CivChoice, CivId, MapSize, MapType, RevealMode, UnitKind, World};
use aoe_env::scenario::two_side_config;
use aoe_rl::skills::P1;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (seed, cx, cy): (u64, i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap(), a[3].parse().unwrap());
    let r: i32 = a.get(4).and_then(|v| v.parse().ok()).unwrap_or(9);
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    let size = if seed % 2 == 0 { MapSize::Tiny } else { MapSize::Small };
    let mut cfg = two_side_config(size, 1, 1, seed);
    cfg.map_type = [MapType::HillCountry, MapType::Highland][(seed / 2 % 2) as usize];
    for s in &mut cfg.players {
        s.civ = CivChoice::Fixed(CivId::Greek);
    }
    cfg.reveal_mode = RevealMode::AllVisible;
    let w = World::new(cfg, dat.as_ref());
    for y in cy - r..=cy + r {
        let row: String = (cx - r..=cx + r)
            .map(|x| {
                let here = w.entities.iter().find(|e| e.pos.x as i32 == x && e.pos.y as i32 == y);
                match here.map(|e| e.kind) {
                    Some(UnitKind::BerryBush) => 'B',
                    Some(UnitKind::Tree) => 'T',
                    _ => char::from_digit(w.check_build_placement(P1, UnitKind::Granary, (x - 1, y - 1)) as u32, 10).unwrap(),
                }
            })
            .collect();
        println!("{y:3} {row}");
    }
}
