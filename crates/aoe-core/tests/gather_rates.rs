//! Gathering rates measured in the simulation (`RGE_Action_Gather` state 7 / 8).

use aoe_assets::DatFile;
use aoe_core::{Command, GameConfig, MapSize, PlayerId, ResourceType, UnitKind, World};
use glam::Vec2;

const P1: PlayerId = PlayerId::PLAYER1;

fn dat() -> Option<DatFile> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    path.exists().then(|| DatFile::load_file(&path).unwrap())
}

/// One villager on `res` with a storage pit / granary `gap` tiles away; resources banked
/// in `secs` seconds after the first trip.
fn measure(dat: &DatFile, res: UnitKind, gap: f32, gold_mod: Option<f32>) -> f32 {
    let mut cfg = GameConfig::default();
    cfg.seed = 4;
    cfg.map_size = MapSize::Small;
    let mut w = World::new(cfg, Some(dat));
    let c = Vec2::new(w.map.width as f32 * 0.5, w.map.height as f32 * 0.5).floor();
    w.retain_entities(|e| e.pos.distance(c) >= 20.0);
    if let Some(m) = gold_mod {
        w.tech[1].attributes[47] = m;
        w.refresh_player_masters(P1);
    }
    let drop_kind = if res == UnitKind::BerryBush { UnitKind::Granary } else { UnitKind::StoragePit };
    let fp = drop_kind.footprint();
    let dtile = (c.x as i32, c.y as i32);
    w.map.set_building_footprint(dtile, fp, drop_kind, true);
    let dpos = Vec2::new(dtile.0 as f32 + fp.0 as f32 * 0.5, dtile.1 as f32 + fp.1 as f32 * 0.5);
    w.spawn_entity(P1, drop_kind, dpos, 0, 1.0, dtile);
    let rpos = Vec2::new(dpos.x + fp.0 as f32 * 0.5 + gap + 0.5, dpos.y);
    let rtile = (rpos.x as i32, rpos.y as i32);
    let rp = Vec2::new(rtile.0 as f32 + 0.5, rtile.1 as f32 + 0.5);
    let node = w.spawn_entity(PlayerId::GAIA, res, rp, 0, 1.0, rtile);
    let v = w.spawn_entity(P1, UnitKind::Villager, rp + Vec2::new(-0.7, 0.0), 0, 1.0, (rtile.0 - 1, rtile.1));
    w.step(&[(P1, Command::Gather { units: vec![v], target: node })]);
    let rt = match res {
        UnitKind::GoldMine => ResourceType::Gold,
        UnitKind::StoneMine => ResourceType::Stone,
        _ => ResourceType::Food,
    };
    let bank = |w: &World| {
        let r = w.player(P1).resources;
        match rt {
            ResourceType::Gold => r.gold,
            ResourceType::Stone => r.stone,
            _ => r.food,
        }
    };
    // Skip to the first drop-off, then count 3 minutes.
    let b0 = bank(&w);
    let mut t = 0;
    while bank(&w) == b0 {
        w.step(&[]);
        t += 1;
        assert!(t < 30 * 120, "no drop-off");
    }
    // From the first drop-off to the last one in the next 3 minutes.
    let (b1, mut last_b, mut last_t) = (bank(&w), bank(&w), 0usize);
    for i in 1..=30 * 180 {
        w.step(&[]);
        let b = bank(&w);
        if b != last_b {
            last_b = b;
            last_t = i;
        }
    }
    (last_b - b1) / (last_t as f32 / 30.0) * 60.0
}

/// Per minute with the drop site 1 and 4 tiles away, against `work_rate × 60` (no walking).
#[test]
fn gather_rates_per_minute() {
    let Some(dat) = dat() else { return };
    for (k, wr) in [(UnitKind::BerryBush, 0.45), (UnitKind::GoldMine, 0.45), (UnitKind::StoneMine, 0.45)] {
        let near = measure(&dat, k, 1.0, None);
        let far = measure(&dat, k, 4.0, None);
        eprintln!("{k:?}: {near:.1}/min at 1 tile, {far:.1}/min at 4 tiles, ceiling {:.1}/min", wr * 60.0);
        assert!(near <= wr * 60.0 + 0.5 && near > wr * 60.0 * 0.6, "{k:?} {near}");
        assert!(far < near);
    }
}

/// Attribute 47 (the gold miner's `attribute_type2`) multiplies what the miner gets and
/// carries.
#[test]
fn gold_mining_attribute_scales_the_miner() {
    let Some(dat) = dat() else { return };
    let base = measure(&dat, UnitKind::GoldMine, 1.0, None);
    let more = measure(&dat, UnitKind::GoldMine, 1.0, Some(1.25));
    eprintln!("gold {base:.1} → {more:.1} with attribute 47 = 1.25");
    assert!(more > base * 1.15, "{base} {more}");
}
