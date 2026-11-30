//! Hand-written reference policies (baselines and test drivers).

use aoe_core::{Command, EntityId, EntityState, PlayerId, UnitKind, World};

/// Each idle-or-moving military unit of `player` attacks the nearest enemy villager the
/// player can currently see; with none in sight, all units walk to the nearest enemy start
/// position (start positions are public). Fog-honest: uses `shown_to` only.
pub fn greedy_raid(w: &World, player: PlayerId) -> Vec<(PlayerId, Command)> {
    // (id, pos, current attack target, busy moving)
    let mine: Vec<(EntityId, glam::Vec2, Option<EntityId>, bool)> = w
        .entities
        .iter()
        .filter(|e| e.owner == player && e.kind.is_mobile() && e.kind != UnitKind::Villager && !e.is_dying())
        .map(|e| {
            let tgt = match e.state {
                EntityState::AttackUnit(t) => Some(t),
                _ => None,
            };
            (e.id, e.pos, tgt, matches!(e.state, EntityState::Move(_)))
        })
        .collect();
    if mine.is_empty() {
        return Vec::new();
    }
    let prey: Vec<(EntityId, glam::Vec2)> = w
        .entities
        .iter()
        .enumerate()
        .filter(|(i, e)| {
            e.kind == UnitKind::Villager
                && !e.is_dying()
                && !e.owner.is_gaia()
                && w.is_hostile(player, e.owner)
                && w.shown_to(player, *i)
        })
        .map(|(_, e)| (e.id, e.pos))
        .collect();
    let mut out = Vec::new();
    if prey.is_empty() {
        let me = mine[0].1;
        let goal = (1..w.players.len())
            .filter(|&pi| w.is_hostile(player, PlayerId(pi as u8)))
            .filter_map(|pi| w.player_spawns.get(pi - 1).copied())
            .min_by(|a, b| a.distance(me).total_cmp(&b.distance(me)));
        if let Some(g) = goal {
            let far: Vec<EntityId> = mine.iter().filter(|m| m.1.distance(g) > 3.0 && m.2.is_none() && !m.3).map(|m| m.0).collect();
            if !far.is_empty() {
                out.push((player, Command::Move { units: far, target: g }));
            }
        }
        return out;
    }
    for &(id, pos, cur, _) in &mine {
        let best = prey.iter().min_by(|a, b| a.1.distance(pos).total_cmp(&b.1.distance(pos))).unwrap();
        if cur != Some(best.0) {
            out.push((player, Command::AttackUnit { units: vec![id], target: best.0 }));
        }
    }
    out
}
