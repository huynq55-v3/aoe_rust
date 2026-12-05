use crate::command::Command;
use crate::types::{Age, EntityId, PlayerId, UnitKind};
use crate::world::{EntityState, World};
use glam::Vec2;

/// Deterministic built-in opponent AI issuing standard `Command` actions for an AI player.
#[derive(Debug, Clone)]
pub struct ScriptedAi {
    pub player: PlayerId,
    pub target_villagers: usize,
    pub wave_size: usize,
}

impl ScriptedAi {
    pub fn new(player: PlayerId) -> Self {
        Self {
            player,
            target_villagers: 16,
            wave_size: 5,
        }
    }

    pub fn decide(&mut self, world: &World) -> Vec<(PlayerId, Command)> {
        if world.tick % 15 != 0 || world.winner.is_some() {
            return Vec::new();
        }
        let mut cmds = Vec::new();
        let p = world.player(self.player);
        let res = p.resources;
        let max_pop = world.config.pop_limit;

        let mut tc_id: Option<EntityId> = None;
        let mut tc_pos = world
            .player_spawns
            .get((self.player.0 as usize).saturating_sub(1))
            .copied()
            .unwrap_or(world.p1_spawn);
        let mut villagers = Vec::new();
        let mut idle_villagers = Vec::new();
        let mut gatherers_food = 0usize;
        let mut gatherers_wood = 0usize;
        let mut gatherers_mineral = 0usize;

        let mut barracks = Vec::new();
        let mut ranges = Vec::new();
        let mut stables = Vec::new();
        let mut has_granary = false;
        let mut has_storage = false;
        let mut has_market = false;
        let mut has_building_under_construction = false;

        let mut idle_military = Vec::new();

        for e in &world.entities {
            if e.owner != self.player || e.is_dying() {
                continue;
            }
            if e.kind.is_building() && !e.is_completed() {
                has_building_under_construction = true;
            }
            match e.kind {
                UnitKind::TownCenter => {
                    tc_id = Some(e.id);
                    tc_pos = e.pos;
                }
                UnitKind::Granary => has_granary = true,
                UnitKind::StoragePit => has_storage = true,
                UnitKind::Market if e.is_completed() => has_market = true,
                UnitKind::Barracks if e.is_completed() => barracks.push(e.id),
                UnitKind::ArcheryRange if e.is_completed() => ranges.push(e.id),
                UnitKind::Stable if e.is_completed() => stables.push(e.id),
                UnitKind::Villager => {
                    villagers.push(e.id);
                    match e.state {
                        EntityState::Idle => idle_villagers.push(e.id),
                        EntityState::Gather { kind, .. }
                        | EntityState::ReturnResource {
                            res_kind: Some(kind),
                            ..
                        } => match kind {
                            UnitKind::Tree => gatherers_wood += 1,
                            UnitKind::GoldMine | UnitKind::StoneMine => gatherers_mineral += 1,
                            _ => gatherers_food += 1,
                        },
                        _ => {}
                    }
                }
                k if k.is_military() => {
                    if matches!(e.state, EntityState::Idle) {
                        idle_military.push(e.id);
                    }
                }
                _ => {}
            }
        }

        // 1. Train villagers up to target_villagers or advance Age
        if let Some(tc) = tc_id
            && let Some(tc_ent) = world.entity(tc)
            && tc_ent.train_queue.is_empty()
        {
            if villagers.len() < self.target_villagers
                && p.pop < p.pop_cap
                && res.can_afford(world.unit_cost(p.id, UnitKind::Villager))
            {
                cmds.push((
                    self.player,
                    Command::Train {
                        building: tc,
                        kind: UnitKind::Villager,
                    },
                ));
            } else if world.can_advance_age(self.player).is_ok() {
                cmds.push((self.player, Command::AdvanceAge { town_center: tc }));
            }
        }

        // 2. Assign idle villagers (50% food / 35% wood / 15% gold-stone)
        if !idle_villagers.is_empty() {
            for vid in idle_villagers {
                let vpos = world.entity(vid).map(|v| v.pos).unwrap_or(tc_pos);
                let total = (gatherers_food + gatherers_wood + gatherers_mineral + 1) as f32;
                let want_wood = (gatherers_wood as f32) / total < 0.35;
                let want_mineral = (gatherers_mineral as f32) / total < 0.15;

                let target = if want_wood {
                    find_closest_gaia(world, self.player, vpos, &[UnitKind::Tree], 45.0)
                } else if want_mineral && res.food > 150.0 {
                    find_closest_gaia(world, self.player, vpos, &[UnitKind::GoldMine, UnitKind::StoneMine], 45.0)
                } else {
                    find_closest_gaia(
                        world,
                        self.player,
                        vpos,
                        &[UnitKind::BerryBush, UnitKind::Gazelle],
                        45.0,
                    )
                    .or_else(|| find_closest_gaia(world, self.player, vpos, &[UnitKind::Tree], 45.0))
                }
                // Only explored resources count: when none of the wanted kind is known, any food
                // or wood the bot has seen.
                .or_else(|| find_closest_gaia(world, self.player, vpos, &[UnitKind::BerryBush, UnitKind::Gazelle, UnitKind::Tree], 45.0));

                if let Some(tid) = target {
                    if let Some(tk) = world.entity(tid).map(|e| e.kind) {
                        match tk {
                            UnitKind::Tree => gatherers_wood += 1,
                            UnitKind::GoldMine | UnitKind::StoneMine => gatherers_mineral += 1,
                            _ => gatherers_food += 1,
                        }
                    }
                    cmds.push((
                        self.player,
                        Command::Gather {
                            units: vec![vid],
                            target: tid,
                        },
                    ));
                } else if let Some(to) = nearest_unexplored(world, self.player, vpos, vid.0 as f32 * 2.399) {
                    // Nothing known to gather: go and look (each villager its own way).
                    cmds.push((self.player, Command::Move { units: vec![vid], target: to }));
                }
            }
        }

        // 3. Build houses, economy, Market (for Farms), and military buildings
        if !has_building_under_construction && !villagers.is_empty() {
            let builder = villagers[0];
            let need_house = p.pop + 1 >= p.pop_cap && p.pop_cap < max_pop;
            let next_bld = if need_house {
                Some(UnitKind::House)
            } else if !has_granary {
                Some(UnitKind::Granary)
            } else if !has_storage {
                Some(UnitKind::StoragePit)
            } else if barracks.is_empty() {
                Some(UnitKind::Barracks)
            } else if p.age >= Age::Tool && !has_market {
                Some(UnitKind::Market)
            } else if p.age >= Age::Tool && ranges.is_empty() {
                Some(UnitKind::ArcheryRange)
            } else if p.age >= Age::Tool && stables.is_empty() {
                Some(UnitKind::Stable)
            } else if has_market
                && gatherers_food < 5
                && find_closest_gaia(world, self.player, tc_pos, &[UnitKind::BerryBush], 18.0).is_none()
            {
                Some(UnitKind::Farm)
            } else {
                None
            };

            if let Some(bk) = next_bld
                && world.can_build(self.player, bk).is_ok()
                && let Some(tile) = world.find_build_spot_near(self.player, bk, tc_pos, 3, 12)
            {
                cmds.push((
                    self.player,
                    Command::Build {
                        builders: vec![builder],
                        kind: bk,
                        tile,
                    },
                ));
            }
        }

        // 4. Train military units
        if p.pop < p.pop_cap {
            if let Some(&br) = barracks.first()
                && world.entity(br).is_some_and(|b| b.train_queue.len() < 2)
            {
                let unit = if p.age >= Age::Tool
                    && res.can_afford(world.unit_cost(p.id, UnitKind::Axeman))
                {
                    Some(UnitKind::Axeman)
                } else if res.can_afford(world.unit_cost(p.id, UnitKind::Clubman)) {
                    Some(UnitKind::Clubman)
                } else {
                    None
                };
                if let Some(uk) = unit {
                    cmds.push((
                        self.player,
                        Command::Train {
                            building: br,
                            kind: uk,
                        },
                    ));
                }
            }
            if let Some(&ar) = ranges.first()
                && world.entity(ar).is_some_and(|b| b.train_queue.len() < 2)
            {
                let unit = if p.age >= Age::Bronze
                    && res.can_afford(world.unit_cost(p.id, UnitKind::ChariotArcher))
                {
                    Some(UnitKind::ChariotArcher)
                } else if res.can_afford(world.unit_cost(p.id, UnitKind::Bowman)) {
                    Some(UnitKind::Bowman)
                } else {
                    None
                };
                if let Some(uk) = unit {
                    cmds.push((
                        self.player,
                        Command::Train {
                            building: ar,
                            kind: uk,
                        },
                    ));
                }
            }
            if let Some(&st_id) = stables.first()
                && world.entity(st_id).is_some_and(|b| b.train_queue.len() < 2)
                && res.can_afford(world.unit_cost(p.id, UnitKind::Scout))
                && p.age == Age::Tool
            {
                cmds.push((
                    self.player,
                    Command::Train {
                        building: st_id,
                        kind: UnitKind::Scout,
                    },
                ));
            }
        }

        // 5. Launch attack waves once wave_size idle military gathered
        let allow_attack = !world.config.bronze_age_combat_only || p.age >= Age::Bronze;
        if allow_attack && idle_military.len() >= self.wave_size {
            if let Some(target) = world
                .entities
                .iter()
                .find(|e| world.is_hostile(self.player, e.owner) && !e.is_dying())
                .map(|e| e.pos)
            {
                cmds.push((
                    self.player,
                    Command::AttackMove {
                        units: idle_military,
                        target,
                    },
                ));
            }
        }

        cmds
    }
}

/// The nearest walkable unexplored tile around `from` (rings 6 to 60 tiles out), each ring
/// searched from angle `start` (radians) so that villagers sent to look spread out.
fn nearest_unexplored(world: &World, player: PlayerId, from: Vec2, start: f32) -> Option<Vec2> {
    for r in (6..=60).step_by(3) {
        let n = (r * 2).max(12);
        for k in 0..n {
            let a = start + k as f32 * std::f32::consts::TAU / n as f32;
            let p = from + Vec2::new(a.cos(), a.sin()) * r as f32;
            let (x, y) = (p.x as i32, p.y as i32);
            if world.map.is_walkable(x, y) && world.fog.state_at(player, x, y) == crate::fog::FogState::Unexplored {
                return Some(Vec2::new(x as f32 + 0.5, y as f32 + 0.5));
            }
        }
    }
    None
}

/// The closest resource of `kinds` within `max_dist` that `player` has explored: the bot does
/// not send villagers to resources under the black (unexplored) fog.
fn find_closest_gaia(
    world: &World,
    player: PlayerId,
    from: Vec2,
    kinds: &[UnitKind],
    max_dist: f32,
) -> Option<EntityId> {
    let mut best: Option<(EntityId, f32)> = None;
    for e in &world.entities {
        if !e.owner.is_gaia() || e.is_dying() || e.resource_left <= 0.0 {
            continue;
        }
        if !kinds.contains(&e.kind) {
            continue;
        }
        if world.fog.state_at(player, e.pos.x as i32, e.pos.y as i32) == crate::fog::FogState::Unexplored {
            continue;
        }
        let d = from.distance(e.pos);
        if d <= max_dist && best.is_none_or(|(_, bd)| d < bd) {
            best = Some((e.id, d));
        }
    }
    best.map(|(id, _)| id)
}
