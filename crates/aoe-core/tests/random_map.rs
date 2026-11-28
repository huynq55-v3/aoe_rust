//! Random civs and start positions follow `TRIBE_Game::start_game` / `calc_land_start`.

use aoe_core::map::calc_land_start;
use aoe_core::{CivChoice, GameConfig, MapSize, MsvcRand, PlayerId, World};
use std::collections::HashSet;

#[test]
fn random_civs_and_start_positions_vary_with_the_seed() {
    let mut civs = HashSet::new();
    let mut sides = HashSet::new();
    for seed in 0..120u64 {
        let mut cfg = GameConfig::default();
        cfg.seed = seed;
        cfg.map_size = MapSize::Tiny;
        for p in &mut cfg.players {
            p.civ = CivChoice::Random;
        }
        let w = World::new(cfg, None);
        civs.insert(w.player(PlayerId::PLAYER1).civ);
        let p = w.p1_spawn;
        let c = w.map.width as f32 * 0.5;
        sides.insert(((p.x > c) as u8, (p.y > c) as u8));
    }
    assert_eq!(civs.len(), 16, "every civ should come up: {civs:?}");
    assert_eq!(sides.len(), 4, "player 1 should start on every side: {sides:?}");
}

#[test]
fn land_origins_avoid_the_central_box() {
    // Tiny map, 2 players, edge 10: radius2 = 52/sqrt(2) = 36.77; box (11, 60) on both axes.
    for seed in 0..500u32 {
        let mut r = MsvcRand::new(seed);
        for (x, y) in calc_land_start(&mut r, 72, 72, 10, 2) {
            assert!((10..=62).contains(&x) && (10..=62).contains(&y), "({x},{y})");
            let inside = x > 11 && x < 60 && y > 11 && y < 60;
            assert!(!inside, "seed {seed}: ({x},{y}) is inside the central box");
        }
    }
}
