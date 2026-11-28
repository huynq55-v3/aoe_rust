//! Original random map generator port (skipped without the RoR DAT).

use aoe_assets::DatFile;
use aoe_core::rmm::{self, RmmParams, RmmPlayer};

fn dat() -> Option<DatFile> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default())
        .join("AOE1/data2/empires.dat");
    path.exists().then(|| DatFile::load_file(&path).unwrap())
}

fn make(dat: &DatFile, map_type: u8, size: i32, n: usize, seed: u32) -> rmm::RmmMap {
    let players: Vec<RmmPlayer> = (0..n).map(|i| RmmPlayer { civ_index: 1 + i, team: 1 }).collect();
    rmm::generate(&RmmParams { dat, size, map_type, players: &players, seed, fixed_positions: true, random_game: true })
        .unwrap()
}

#[test]
#[ignore]
fn print_map() {
    let Some(dat) = dat() else { return };
    let t: u8 = std::env::var("MT").ok().and_then(|s| s.parse().ok()).unwrap_or(3);
    let seed: u32 = std::env::var("SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let m = make(&dat, t, 72, 2, seed);
    let mut grid: Vec<Vec<char>> = (0..m.height)
        .map(|y| {
            (0..m.width)
                .map(|x| match m.terrain[y * m.width + x] {
                    0 => b"..,,'"[m.heights[y * m.width + x].min(4) as usize] as char,
                    1 => '~',
                    22 => '=',
                    4 => '_',
                    2 => ':',
                    6 => ';',
                    10 | 19 | 20 | 13 => 'T',
                    v => (b'a' + v) as char,
                })
                .collect()
        })
        .collect();
    let mut counts = std::collections::BTreeMap::new();
    for o in m.objects.iter().filter(|o| o.alive) {
        *counts.entry((o.owner, o.master_id)).or_insert(0) += 1;
        let c = match o.master_id {
            109 => 'C',
            83 => 'v',
            66 => 'G',
            102 => 'S',
            59 => 'B',
            _ => continue,
        };
        grid[o.y as usize][o.x as usize] = c;
    }
    for row in grid {
        println!("{}", row.into_iter().collect::<String>());
    }
    println!("{counts:?}\norigins {:?}", m.land_origins);
}

#[test]
fn every_map_type_and_size_generates_players_with_start_units() {
    let Some(dat) = dat() else { return };
    for (mt, size, n) in [(0u8, 72, 2), (1, 96, 4), (2, 120, 6), (3, 72, 2), (4, 144, 8), (5, 96, 3), (6, 120, 4), (7, 200, 8), (8, 72, 2), (3, 250, 8)] {
        for seed in [1u32, 77, 31337] {
            let t0 = std::time::Instant::now();
            let m = make(&dat, mt, size, n, seed);
            let dt = t0.elapsed();
            for p in 1..=n as u8 {
                let tcs = m.objects.iter().filter(|o| o.alive && o.owner == p && o.master_id == 109).count();
                let vils = m.objects.iter().filter(|o| o.alive && o.owner == p && o.master_id == 83).count();
                assert_eq!((tcs, vils), (1, 3), "type {mt} size {size} seed {seed} player {p}");
            }
            assert!(dt.as_secs_f32() < 5.0, "type {mt} size {size}: {dt:?}");
            println!("type {mt} size {size} n {n} seed {seed}: {} objects in {dt:?}", m.objects.len());
        }
    }
}

#[test]
fn same_seed_same_map() {
    let Some(dat) = dat() else { return };
    let a = make(&dat, 3, 96, 4, 9);
    let b = make(&dat, 3, 96, 4, 9);
    let c = make(&dat, 3, 96, 4, 10);
    assert_eq!(a.terrain, b.terrain);
    assert_eq!(a.after_rand, b.after_rand);
    assert_ne!(a.terrain, c.terrain);
}

#[test]
fn world_uses_the_original_generator_with_the_dat() {
    use aoe_core::{GameConfig, MapSize, PlayerId, UnitKind, World};
    let Some(dat) = dat() else { return };
    for seed in 0..10u64 {
        let mut cfg = GameConfig::default();
        cfg.seed = seed;
        cfg.map_size = MapSize::Tiny;
        let w = World::new(cfg, Some(&dat));
        for p in [PlayerId::PLAYER1, PlayerId::PLAYER2] {
            let tc = w.entities.iter().find(|e| e.owner == p && e.kind == UnitKind::TownCenter).unwrap();
            let vils = w.entities.iter().filter(|e| e.owner == p && e.kind == UnitKind::Villager).count();
            assert_eq!(vils, 3);
            // DAT objects (land 1): gold 8 at 12..18, berries 7+-1 at 7..16 (group area 3),
            // trees at 8..22. The placement box is square around the land origin.
            let near = |k: UnitKind, r: f32| {
                w.entities
                    .iter()
                    .filter(|e| e.kind == k && (e.pos - tc.pos).abs().max_element() <= r)
                    .count()
            };
            assert!(near(UnitKind::GoldMine, 18.0 + 3.0) >= 7, "seed {seed}");
            assert!(near(UnitKind::BerryBush, 16.0 + 4.0) >= 5, "seed {seed}");
            assert!(near(UnitKind::Tree, 23.0) >= 3, "seed {seed}");
        }
        assert!(w.entities.iter().filter(|e| e.kind == UnitKind::Tree).count() > 300);
    }
}
