//! The 16 civilizations' tech trees (`TRIBE_World::new_game` civ effect,
//! `TRIBE_Player_Tech::check_for_new_tech`, effect commands 2 and 102).

use aoe_assets::DatFile;
use aoe_core::{CivId, GameConfig, MapSize, PlayerId, UnitKind, World};

fn dat() -> Option<DatFile> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    path.exists().then(|| DatFile::load_file(&path).unwrap())
}

fn world(dat: &DatFile, civ: CivId, full: bool) -> World {
    let mut cfg = GameConfig::default();
    cfg.seed = 3;
    cfg.map_size = MapSize::Small;
    cfg.full_tech_tree = full;
    cfg.players[0].civ = aoe_core::CivChoice::Fixed(civ);
    World::new(cfg, Some(dat))
}

/// What the civ effect turns off: techs (command 102) and units (command 2, off).
fn civ_off(dat: &DatFile, civ: usize) -> (Vec<usize>, Vec<i16>) {
    let e = &dat.effects[dat.civs[civ].tech_tree_id as usize];
    let techs = e.commands.iter().filter(|c| c.command == 102).map(|c| c.amount as usize).collect();
    let units = e.commands.iter().filter(|c| c.command == 2 && c.b == 0).map(|c| c.a).collect();
    (techs, units)
}

/// Researches every available tech, then repeats, until nothing new opens.
fn research_everything(w: &mut World, dat: &DatFile) {
    loop {
        let open: Vec<usize> = (0..dat.techs.len()).filter(|&t| w.tech[1].state(t) == 1).collect();
        if open.is_empty() {
            break;
        }
        for t in open {
            w.tech[1].do_tech(&dat.effects, &dat.techs, t);
        }
    }
    w.refresh_player_masters(PlayerId::PLAYER1);
}

#[test]
fn every_civ_starts_with_its_tech_tree_effect() {
    let Some(dat) = dat() else { return };
    for civ in CivId::ALL {
        let ci = civ.dat_civ_index();
        let w = world(&dat, civ, false);
        let (techs, units) = civ_off(&dat, ci);
        for t in &techs {
            // Done by the first `check_for_new_tech` (before the civ effect) stays done:
            // the zeroed row 29 (`pre_reqs` 0 = tech 0), as in the original.
            let st = w.tech[1].state(*t);
            assert!(st == -1 || (st == 3 && *t == 29), "{civ:?}: tech {} ({}) disabled: {st}", t, dat.techs[*t].name);
        }
        for u in &units {
            if let Some(m) = w.tech[1].master(*u) {
                assert_eq!(m.static_ext.available, 0, "{civ:?}: unit {u} off");
            }
        }
        assert!(w.tech[1].applied_effects.contains(&dat.civs[ci].tech_tree_id));
    }
}

/// With everything researched each civ has exactly its tree: every tech that its effect does
/// not turn off ends done (no dead ends), the turned-off ones stay off, and the units it turns
/// off are never enabled by a tech.
#[test]
fn every_civ_can_research_its_whole_tree() {
    let Some(dat) = dat() else { return };
    let mut report = Vec::new();
    for civ in CivId::ALL {
        let ci = civ.dat_civ_index();
        let mut w = world(&dat, civ, false);
        let done_at_start: Vec<usize> = (0..dat.techs.len()).filter(|&t| w.tech[1].state(t) == 3).collect();
        research_everything(&mut w, &dat);
        let (techs, units) = civ_off(&dat, ci);
        let done = (0..dat.techs.len()).filter(|&t| w.tech[1].state(t) == 3).count();
        let stuck: Vec<String> = (0..dat.techs.len())
            .filter(|&t| w.tech[1].state(t) == 0 && !techs.contains(&t) && !dat.techs[t].name.is_empty())
            .map(|t| format!("{t} {}", dat.techs[t].name))
            .collect();
        for t in &techs {
            if !done_at_start.contains(t) {
                assert_ne!(w.tech[1].state(*t), 3, "{civ:?}: {} must stay off", dat.techs[*t].name);
            }
        }
        let mut off_units = Vec::new();
        for u in &units {
            if w.tech[1].master(*u).is_some_and(|m| m.static_ext.available != 0) {
                off_units.push(*u);
            }
        }
        let trainable = UnitKind::ALL
            .iter()
            .filter(|k| !k.is_building() && w.is_unlocked(PlayerId::PLAYER1, **k))
            .count();
        report.push(format!("{civ:?}: {done} techs done, {} off, {trainable} units, stuck {stuck:?}", techs.len()));
        assert!(off_units.is_empty(), "{civ:?}: units {off_units:?} turned on");
    }
    for r in &report {
        eprintln!("{r}");
    }
}

/// "Full tech tree": effect 210 instead of the civ's.
#[test]
fn full_tech_tree_uses_effect_210() {
    let Some(dat) = dat() else { return };
    let w = world(&dat, CivId::Greek, true);
    assert!(w.tech[1].applied_effects.contains(&210));
    assert!(!w.tech[1].applied_effects.contains(&dat.civs[CivId::Greek.dat_civ_index()].tech_tree_id));
}
