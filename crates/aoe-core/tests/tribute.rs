//! `Command::Tribute` (`TRIBE_Command::do_command_give_attribute`, `tcommand.cpp:453`).

use aoe_core::{CivChoice, CivId, Command, GameConfig, MapSize, PlayerId, ResourceType, World};
use aoe_assets::DatFile;

const P1: PlayerId = PlayerId::PLAYER1;
const P2: PlayerId = PlayerId::PLAYER2;

fn dat() -> Option<DatFile> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    path.exists().then(|| DatFile::load_file(&path).unwrap())
}

fn world(dat: Option<&DatFile>, civ: CivId) -> World {
    let mut cfg = GameConfig::default();
    cfg.seed = 3;
    cfg.map_size = MapSize::Tiny;
    cfg.players[0].civ = CivChoice::Fixed(civ);
    cfg.players[1].civ = CivChoice::Fixed(CivId::Greek);
    World::new(cfg, dat)
}

fn tribute(w: &mut World, to: PlayerId, resource: ResourceType, amount: f32) {
    w.step(&[(P1, Command::Tribute { to, resource, amount })]);
}

#[test]
fn sender_pays_the_fee_on_top() {
    let Some(d) = dat() else { return };
    let mut w = world(Some(&d), CivId::Greek);
    assert_eq!(w.tribute_fee(P1), 0.25);
    w.player_mut(P1).resources.food = 500.0;
    let f2 = w.player(P2).resources.food;
    tribute(&mut w, P2, ResourceType::Food, 100.0);
    assert!((w.player(P1).resources.food - 375.0).abs() < 1e-3, "{}", w.player(P1).resources.food);
    assert!((w.player(P2).resources.food - f2 - 100.0).abs() < 1e-3);
    assert_eq!(w.player(P1).stats.tribute_sent.food, 125.0);
    assert_eq!(w.player(P2).stats.tribute_received.food, 100.0);
}

#[test]
fn short_of_stock_sends_everything_less_the_fee() {
    let Some(d) = dat() else { return };
    let mut w = world(Some(&d), CivId::Greek);
    w.player_mut(P1).resources.wood = 100.0;
    let w2 = w.player(P2).resources.wood;
    let chk = w.check_command(P1, &Command::Tribute { to: P2, resource: ResourceType::Wood, amount: 100.0 }).unwrap();
    assert!(chk.engine && !chk.policy, "engine runs it, the policy mask blocks the lossy case");
    tribute(&mut w, P2, ResourceType::Wood, 100.0);
    assert_eq!(w.player(P1).resources.wood, 0.0);
    assert!((w.player(P2).resources.wood - w2 - 75.0).abs() < 1e-3);
}

#[test]
fn palmyra_and_coinage_have_no_fee() {
    let Some(d) = dat() else { return };
    let w = world(Some(&d), CivId::Palmyra);
    assert_eq!(w.tribute_fee(P1), 0.0);

    let mut w = world(Some(&d), CivId::Greek);
    let coinage = d.techs.iter().position(|t| t.name == "Coinage").unwrap();
    w.tech[1].do_tech(&d.effects, &d.techs, coinage);
    assert_eq!(w.tribute_fee(P1), 0.0);
    w.player_mut(P1).resources.gold = 300.0;
    let g2 = w.player(P2).resources.gold;
    tribute(&mut w, P2, ResourceType::Gold, 200.0);
    assert!((w.player(P1).resources.gold - 100.0).abs() < 1e-3);
    assert!((w.player(P2).resources.gold - g2 - 200.0).abs() < 1e-3);
}

#[test]
fn invalid_tributes_do_nothing() {
    let mut w = world(None, CivId::Greek);
    assert_eq!(w.tribute_fee(P1), 0.25, "no DAT: the DAT's default");
    let r1 = w.player(P1).resources;
    let r2 = w.player(P2).resources;
    for (to, amount) in [(P1, 50.0), (PlayerId::GAIA, 50.0), (PlayerId(7), 50.0), (P2, 0.0), (P2, -10.0), (P2, f32::NAN)] {
        let cmd = Command::Tribute { to, resource: ResourceType::Stone, amount };
        assert!(!w.check_command(P1, &cmd).unwrap().allowed(), "{to:?} {amount}");
        w.step(&[(P1, cmd)]);
    }
    assert_eq!(w.player(P1).resources.stone, r1.stone);
    assert_eq!(w.player(P2).resources.stone, r2.stone);
}
