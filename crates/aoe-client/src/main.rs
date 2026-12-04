mod app;
mod atlas;
mod director;
mod icons;
mod iso;
mod renderer;
mod record;
mod watch;

use aoe_assets::AoeAssets;
use aoe_core::{
    CivId, GameConfig, MapSize, MapType, PlayerId, ScriptedAi, UnitKind, VillagerRole, World,
};
use app::AoeApp;
use std::path::PathBuf;
use std::time::Instant;

struct CliArgs {
    assets_dir: PathBuf,
    seed: u64,
    map_size: Option<MapSize>,
    quick_start: bool,
    verify_assets: bool,
    windowed: bool,
    watch: Option<watch::WatchCfg>,
    play: Option<record::PlayCfg>,
}

fn parse_args() -> CliArgs {
    let default_assets = std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join("AOE1"))
        .unwrap_or_else(|| PathBuf::from("AOE1"));

    let mut args = CliArgs {
        assets_dir: default_assets,
        // Like the original with no seed set (`random_game_seed == -1`): a new game every
        // launch. Pass `--seed N` to replay one.
        seed: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(42, |d| d.as_nanos() as u64),
        map_size: None,
        quick_start: false,
        verify_assets: false,
        windowed: false,
        watch: None,
        play: None,
    };

    let mut it = std::env::args().skip(1).peekable();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--assets" => {
                if let Some(v) = it.next() {
                    args.assets_dir = PathBuf::from(v);
                }
            }
            "--seed" => {
                if let Some(v) = it.next()
                    && let Ok(parsed) = v.parse()
                {
                    args.seed = parsed;
                }
            }
            "--map-size" => {
                if let Some(v) = it.next()
                    && let Ok(parsed) = v.parse::<usize>()
                {
                    args.map_size = Some(match parsed {
                        0..=80 => MapSize::Tiny,
                        81..=108 => MapSize::Small,
                        109..=132 => MapSize::Medium,
                        133..=160 => MapSize::Large,
                        _ => MapSize::Huge,
                    });
                }
            }
            "--watch" => {
                // The address is optional: leave a following flag (`--watch --env 1`) unread.
                let addr = it.next_if(|v| !v.starts_with("--")).unwrap_or_else(|| "127.0.0.1:8765".to_string());
                let env = args.watch.as_ref().map_or(0, |w| w.env);
                let live = args.watch.as_ref().is_none_or(|w| w.live);
                args.watch = Some(watch::WatchCfg { addr, env, live, files: Vec::new() });
            }
            "--replay" => {
                // A replay file, or a folder of them (`eval_fight --replays DIR`).
                if let Some(v) = it.next() {
                    let p = PathBuf::from(v);
                    let mut files: Vec<PathBuf> = if p.is_dir() {
                        std::fs::read_dir(&p)
                            .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).filter(|f| f.extension().is_some_and(|x| x == "json")).collect())
                            .unwrap_or_default()
                    } else {
                        vec![p]
                    };
                    files.sort();
                    args.watch = Some(watch::WatchCfg { addr: String::new(), env: 0, live: false, files });
                }
            }
            "--play" => {
                // A start from `demo_starts`, or a folder of them: played and recorded.
                if let Some(v) = it.next() {
                    let p = PathBuf::from(v);
                    let mut files: Vec<PathBuf> = if p.is_dir() {
                        std::fs::read_dir(&p)
                            .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).filter(|f| f.extension().is_some_and(|x| x == "json")).collect())
                            .unwrap_or_default()
                    } else {
                        vec![p]
                    };
                    files.sort();
                    let out = args.play.take().map_or_else(|| PathBuf::from("demos/played"), |c| c.out);
                    args.play = Some(record::PlayCfg { files, out });
                }
            }
            "--out" => {
                if let Some(v) = it.next() {
                    match &mut args.play {
                        Some(c) => c.out = PathBuf::from(v),
                        None => args.play = Some(record::PlayCfg { files: Vec::new(), out: PathBuf::from(v) }),
                    }
                }
            }
            "--env" => {
                if let Some(v) = it.next()
                    && let Ok(e) = v.parse()
                {
                    match &mut args.watch {
                        Some(w) => w.env = e,
                        None => args.watch = Some(watch::WatchCfg { addr: "127.0.0.1:8765".to_string(), env: e, live: true, files: Vec::new() }),
                    }
                }
            }
            // `--watch`: only finished games, each played whole (not the game in progress).
            "--finished" => match &mut args.watch {
                Some(w) => w.live = false,
                None => args.watch = Some(watch::WatchCfg { addr: "127.0.0.1:8765".to_string(), env: 0, live: false, files: Vec::new() }),
            },
            "--quick-start" => args.quick_start = true,
            "--verify-assets" => args.verify_assets = true,
            "--windowed" => args.windowed = true,
            _ => {}
        }
    }
    args
}

fn verify_graphic_decodes(
    assets: &AoeAssets,
    label: &str,
    gid: i16,
    min_layers: usize,
) -> Result<(), String> {
    let layers = assets.resolve_graphic(gid);
    if layers.len() < min_layers {
        return Err(format!(
            "{label} (gid={gid}) expected >= {min_layers} layers, got {}",
            layers.len()
        ));
    }
    for (li, layer) in layers.iter().enumerate() {
        if layer.is_damage_flame {
            continue;
        }
        let sp = assets
            .decode_slp_frame(layer.slp_id, 0, 0, false)
            .ok_or_else(|| format!("Failed decoding SLP {} for {label}", layer.slp_id))?;
        let non_zero = sp.rgba.chunks_exact(4).filter(|p| p[3] > 0).count();
        if non_zero == 0 {
            return Err(format!("Empty sprite SLP {} for {label}", layer.slp_id));
        }
        if li == 0 {
            println!(
                "  {label:24} (gid={gid:3}, layers={}, slp0={:4}): {}x{} px={non_zero}",
                layers.len(),
                layer.slp_id,
                sp.width,
                sp.height
            );
        }
    }
    Ok(())
}

fn run_verify_assets(assets_dir: &PathBuf, cfg: GameConfig) -> Result<(), String> {
    let assets = AoeAssets::load_from_dir(assets_dir)?;
    println!(
        "Loaded DAT {} | civs={} | graphics={} | terrains={}",
        assets.dat.version,
        assets.dat.civs.len(),
        assets.dat.graphics.len(),
        assets.dat.terrains.len()
    );

    if assets.dat.civs.len() < 17 {
        return Err(format!("Expected 17 civs (Gaia + 16 RoR), got {}", assets.dat.civs.len()));
    }
    for civ_id in CivId::ALL {
        let idx = civ_id.dat_civ_index();
        let name = &assets.dat.civs[idx].name;
        println!("  Civ[{idx:2}] {:12} (dat={name})", civ_id.name());
    }

    // Verify terrain elevation_graphics[0] flat counts & shapes
    for (name, tid, slp_id, want_cnt) in [
        ("Desert", 6u16, 15000u32, 9usize),
        ("Grass", 0u16, 15001u32, 9usize),
        ("Water", 1u16, 15002u32, 4usize),
        ("DeepWater", 22u16, 15003u32, 4usize),
    ] {
        let (start, cnt) = assets.terrain_flat_frames(tid);
        if cnt != want_cnt {
            return Err(format!(
                "Terrain {name} flat frame count mismatch: got {cnt}, expected {want_cnt}"
            ));
        }
        for f in start..(start + cnt) {
            let sp = assets
                .decode_slp_frame(slp_id, f, 0, false)
                .ok_or_else(|| format!("Failed decoding {name} flat frame {f}"))?;
            let px = sp.rgba.chunks_exact(4).filter(|p| p[3] > 0).count();
            if sp.width != 65 || sp.height != 33 || px != 1057 {
                return Err(format!(
                    "{name} flat frame {f} corrupted shape: {}x{} px={px}",
                    sp.width, sp.height
                ));
            }
        }
        println!("  Terrain {name:10} (SLP {slp_id}): verified flat {cnt} frames (all 65x33, 1057px)");
        if matches!(name, "Desert" | "Grass") {
            for elev_idx in 1..=16usize {
                let sf = assets
                    .terrain_slope_frame(tid, elev_idx)
                    .ok_or_else(|| format!("Missing slope frame {elev_idx} for {name}"))?;
                let sp = assets
                    .decode_slp_frame(slp_id, sf, 0, false)
                    .ok_or_else(|| format!("Failed decoding {name} slope[{elev_idx}] frame {sf}"))?;
                if elev_idx == 14 && sp.height != 49 {
                    return Err(format!(
                        "{name} slope[14] height mismatch: got {}, expected 49",
                        sp.height
                    ));
                }
                if elev_idx == 16 && sp.height != 33 {
                    return Err(format!(
                        "{name} slope[16] height mismatch: got {}, expected 33",
                        sp.height
                    ));
                }
            }
            println!("  Terrain {name:10} (SLP {slp_id}): verified slope frames 1..=16 (elev[14] h=49, elev[16] h=33)");
        }
    }

    let mut world = World::new(cfg, Some(&assets.dat));

    // Verify Hill Country zero-water, dense forest coverage, and smooth elevations
    if world.config.map_type == MapType::HillCountry
        && world.map.terrain.iter().any(|t| t.is_water())
    {
        return Err("Hill Country generated water tiles!".to_string());
    }
    let tree_count = world
        .entities
        .iter()
        .filter(|e| e.kind == UnitKind::Tree)
        .count();
    if tree_count < 1200 {
        return Err(format!(
            "Medium Hill Country forest count too low: {tree_count} (expected >= 1200)"
        ));
    }
    println!("  Map HillCountry (Medium): {tree_count} trees generated");

    // Verify Villager Task graphics from empires.dat
    let builder_proc = world.stats.villager_graphics(VillagerRole::Builder).proceeding;
    let lj_proc = world.stats.villager_graphics(VillagerRole::Lumberjack).proceeding;
    let lj_work = world.stats.villager_graphics(VillagerRole::Lumberjack).working;
    let lj_carry = world.stats.villager_graphics(VillagerRole::Lumberjack).carrying;
    let hunt_proc = world.stats.villager_graphics(VillagerRole::Hunter).proceeding;
    let hunt_work = world.stats.villager_graphics(VillagerRole::Hunter).working;
    let hunt_carry = world.stats.villager_graphics(VillagerRole::Hunter).carrying;
    let mine_proc = world.stats.villager_graphics(VillagerRole::Miner).proceeding;
    let mine_carry = world.stats.villager_graphics(VillagerRole::Miner).carrying;
    let farm_proc = world.stats.villager_graphics(VillagerRole::Farmer).proceeding;

    verify_graphic_decodes(&assets, "Builder Hammer (proc)", builder_proc, 1)?;
    verify_graphic_decodes(&assets, "Lumberjack Chop", lj_proc, 1)?;
    verify_graphic_decodes(&assets, "Lumberjack Log", lj_work, 1)?;
    verify_graphic_decodes(&assets, "Lumberjack Carry", lj_carry, 1)?;
    verify_graphic_decodes(&assets, "Hunter Spear", hunt_proc, 1)?;
    verify_graphic_decodes(&assets, "Hunter Butcher", hunt_work, 1)?;
    verify_graphic_decodes(&assets, "Hunter Carry", hunt_carry, 1)?;
    verify_graphic_decodes(&assets, "Miner Pickaxe", mine_proc, 1)?;
    verify_graphic_decodes(&assets, "Miner Carry", mine_carry, 1)?;
    verify_graphic_decodes(&assets, "Farmer Hoe", farm_proc, 1)?;

    // Verify multi-layer buildings, scaffolding, felled tree, and wildlife (Lion/Elephant/Gazelle)
    verify_graphic_decodes(&assets, "Town Center (2 layers)", 598, 2)?;
    verify_graphic_decodes(&assets, "House (layers)", 817, 2)?;
    verify_graphic_decodes(&assets, "Watch Tower (layers)", 826, 2)?;
    verify_graphic_decodes(&assets, "Build Scaffold 3x3", 82, 1)?;
    verify_graphic_decodes(&assets, "Build Scaffold 2x2", 86, 1)?;
    verify_graphic_decodes(&assets, "Felled Tree Log", world.stats.felled_tree_graphic, 1)?;
    verify_graphic_decodes(&assets, "Lion", world.stats.get(UnitKind::Lion).standing_graphic, 1)?;
    verify_graphic_decodes(&assets, "Lion Run", world.stats.get(UnitKind::Lion).running_graphic, 1)?;
    verify_graphic_decodes(&assets, "Elephant", world.stats.get(UnitKind::Elephant).standing_graphic, 1)?;
    verify_graphic_decodes(&assets, "Gazelle", world.stats.get(UnitKind::Gazelle).standing_graphic, 1)?;
    verify_graphic_decodes(&assets, "Gazelle Leap", world.stats.get(UnitKind::Gazelle).running_graphic, 1)?;

    let mut ais: Vec<ScriptedAi> = world
        .players
        .iter()
        .skip(1)
        .filter(|p| !p.is_human)
        .map(|p| ScriptedAi::new(p.id))
        .collect();
    let t0 = Instant::now();
    let ticks = 250u32;
    for _ in 0..ticks {
        let mut cmds = Vec::new();
        for ai in &mut ais {
            cmds.extend(ai.decide(&world));
        }
        world.step(&cmds);
    }
    let elapsed = t0.elapsed().as_secs_f64();
    println!(
        "Simulated {ticks} headless ticks in {:.2} ms ({:.0} TPS) | entities={} | P1 pop={}/{}",
        elapsed * 1000.0,
        ticks as f64 / elapsed.max(1e-6),
        world.entities.len(),
        world.player(PlayerId::PLAYER1).pop,
        world.player(PlayerId::PLAYER1).pop_cap
    );

    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = parse_args();
    let mut config = GameConfig::default();
    config.seed = args.seed;
    println!("game seed = {} (replay with --seed {})", config.seed, config.seed);
    if let Some(ms) = args.map_size {
        config.map_size = ms;
    }

    if args.verify_assets {
        if let Err(err) = run_verify_assets(&args.assets_dir, config) {
            eprintln!("Asset verification FAILED: {err}");
            std::process::exit(1);
        }
        return Ok(());
    }

    let assets = match AoeAssets::load_from_dir(&args.assets_dir) {
        Ok(a) => {
            println!(
                "Loaded AoE1 Rise of Rome assets from {}",
                args.assets_dir.display()
            );
            Some(a)
        }
        Err(err) => {
            eprintln!(
                "Warning: Could not load AoE1 assets from {}: {err}. Using procedural fallback sprites.",
                args.assets_dir.display()
            );
            None
        }
    };

    let start_fullscreen = !args.windowed;
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Age of Empires I: Rise of Rome (Rust)")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([960.0, 600.0])
            .with_fullscreen(start_fullscreen),
        renderer: eframe::Renderer::Wgpu,
        vsync: true,
        ..Default::default()
    };

    if let Some(w) = &args.watch {
        if w.files.is_empty() {
            println!("watching the trainer at {} (env {})", w.addr, w.env);
        } else {
            println!("playing {} replay file(s)", w.files.len());
        }
        // Until the first game arrives: a small map.
        config.map_size = MapSize::Tiny;
    }
    if let Some(p) = &args.play {
        println!("chơi mẫu: {} ván, lưu vào {}", p.files.len(), p.out.display());
        config.map_size = MapSize::Tiny;
    }
    let quick_start = args.quick_start || args.watch.is_some() || args.play.is_some();
    let watch = args.watch;
    let play = args.play;
    eframe::run_native(
        "Age of Empires I: Rise of Rome (Rust)",
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(AoeApp::new(
                cc,
                assets,
                config,
                quick_start,
                start_fullscreen,
                watch,
                play,
            )))
        }),
    )?;
    Ok(())
}
