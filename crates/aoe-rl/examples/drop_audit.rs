//! Where the policy puts Granaries and Storage Pits, and what is brought to each drop site.
use aoe_core::{EntityId, EntityState, UnitKind, World};
use glam::Vec2;
use aoe_rl::entity_ppo::EntityPpo;
use aoe_rl::envs::fight::{DIMS, Game, MASK, OBS, Opponent, heads, start};
use aoe_rl::ppo::PpoConfig;
use burn::tensor::Device;
use rayon::prelude::*;
use std::collections::HashMap;

fn nearest(w: &World, at: Vec2, f: impl Fn(&aoe_core::Entity) -> bool) -> f32 {
    w.entities.iter().filter(|e| f(e)).map(|e| e.pos.distance(at)).fold(f32::INFINITY, f32::min)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let model = args.get(1).cloned().unwrap_or("target/eco_age1.bpk".into());
    let n: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(8);
    let mins: u64 = 15;
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1/data2/empires.dat");
    let dat = aoe_assets::DatFile::load_file(&path).unwrap();
    let out: Vec<String> = (0..n).into_par_iter().map(|i| {
        let seed = 1 + i as u64 * 7;
        let mut ppo = EntityPpo::new(PpoConfig { hidden: 128, ..Default::default() }, DIMS, heads(), Device::flex());
        aoe_rl::envs::fight::load_model(&mut ppo, &model);
        let mut g = Game::new(start(seed, Some(&dat)), seed, Opponent::Policy);
        let (mut o, mut mk) = (vec![0.0; OBS], vec![false; MASK]);
        // drop site id -> (kind, owner, at birth: [bush, tree, gold, stone, hunt, own TC], tick, food, other)
        let mut sites: HashMap<EntityId, (UnitKind, u8, [f32; 6], u64, f32, f32)> = HashMap::new();
        let mut ret: HashMap<EntityId, (EntityId, f32, bool)> = HashMap::new();
        let mut last_tick = u64::MAX;
        while !g.done && g.w.tick < mins * 60 * 30 {
            g.ask_reward();
            g.obs(&mut o, &mut mk);
            let a = ppo.act_probs(&o, &mk, false).0[0];
            g.act(a);
            if g.w.tick == last_tick { continue; }
            last_tick = g.w.tick;
            let w = &g.w;
            for e in &w.entities {
                if matches!(e.kind, UnitKind::Granary | UnitKind::StoragePit | UnitKind::TownCenter) && (e.owner.0 == 1 || e.owner.0 == 2) && !sites.contains_key(&e.id) {
                    let o = e.owner;
                    let d = [
                        nearest(w, e.pos, |x| x.kind == UnitKind::BerryBush && x.resource_left > 0.0),
                        nearest(w, e.pos, |x| x.kind == UnitKind::Tree && x.resource_left > 0.0),
                        nearest(w, e.pos, |x| x.kind == UnitKind::GoldMine),
                        nearest(w, e.pos, |x| x.kind == UnitKind::StoneMine),
                        nearest(w, e.pos, |x| x.kind.is_wildlife() && x.resource_left > 0.0),
                        nearest(w, e.pos, |x| x.kind == UnitKind::TownCenter && x.owner == o && x.id != e.id),
                    ];
                    sites.insert(e.id, (e.kind, o.0, d, w.tick, 0.0, 0.0));
                }
            }
            for e in &w.entities {
                if e.kind != UnitKind::Villager { continue; }
                if let Some((site, amt, food)) = ret.get(&e.id).copied()
                    && e.carry_amount + 0.01 < amt
                    && let Some(s) = sites.get_mut(&site)
                {
                    if food { s.4 += amt - e.carry_amount } else { s.5 += amt - e.carry_amount }
                }
                match e.state {
                    EntityState::ReturnResource { dropoff, .. } if e.carry_amount > 0.0 => {
                        ret.insert(e.id, (dropoff, e.carry_amount, e.carry_type == Some(aoe_core::ResourceType::Food)));
                    }
                    _ => { ret.remove(&e.id); }
                }
            }
        }
        let mut s = format!("=== ván {} (bản đồ {seed}) === chuyến ngắn P1 {:?} P2 {:?}\n", i + 1, g.w.player(aoe_core::PlayerId(1)).stats.short_trips, g.w.player(aoe_core::PlayerId(2)).stats.short_trips);
        let mut v: Vec<_> = sites.values().collect();
        v.sort_by_key(|x| (x.1, x.3));
        for (k, o, d, t, food, other) in v {
            s += &format!("  P{o} {:10} phút {:4.1}  gần nhất: quả {:5.1} cây {:5.1} vàng {:5.1} đá {:5.1} thú {:5.1} TC {:5.1} | nhận: đồ ăn {:5.0}, khác {:5.0}\n",
                format!("{k:?}"), *t as f32 / 1800.0, d[0], d[1], d[2], d[3], d[4], d[5], food, other);
        }
        s
    }).collect();
    for s in out { print!("{s}"); }
}
