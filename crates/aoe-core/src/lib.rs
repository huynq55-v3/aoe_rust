pub mod ai;
pub mod command;
pub mod config;
pub mod fog;
pub mod map;
pub mod pathfinding;
pub mod replay;
pub mod prof;
pub mod rmm;
pub mod score;
pub mod sim;
pub mod tech;
pub mod types;
pub mod world;

pub use ai::ScriptedAi;
pub use replay::{Replay, WorldSetup};
pub use command::{Command, Observation, ObservedEntity};
pub use config::{
    CivChoice, CivId, GameConfig, MapSize, MapType, PlayerSlot, ResourceLevel, RevealMode,
};
pub use fog::{FogOfWar, FogState};
pub use map::{TerrainKind, TileMap};
pub use sim::{AiSchedule, MsvcRand, Notify, SimClock, SimConfig};
pub use pathfinding::{ObstructionMap, PathingSystem, SpatialGrid, ZoneMap, find_path};
pub use types::{
    Age, EntityId, PlayerId, ResourceType, Resources, TICK_DT, TICK_RATE, UnitKind, UnitStats,
    UnitStatsTable, VillagerAction, VillagerRole, VillagerTaskGraphics,
};
pub use world::{
    Check, Entity, EntityState, GatherPhase, MovePhase, PlayerState, PlayerStats, Projectile, TrainJob, TrainJobKind,
    World,
};

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec2;

    #[test]
    fn hill_country_has_zero_water_and_smooth_elevations() {
        let cfg = GameConfig::default();
        let world = World::new(cfg, None);
        assert!(
            world.map.terrain.iter().all(|t| !t.is_water()),
            "Hill Country must have zero water tiles"
        );
        let w = world.map.width;
        let h = world.map.height;
        for y in 0..h {
            for x in 0..w {
                let hn = world.map.vertex_height(x as i32, y as i32) as i32;
                let he = world.map.vertex_height(x as i32 + 1, y as i32) as i32;
                let hs = world.map.vertex_height(x as i32 + 1, y as i32 + 1) as i32;
                let hw = world.map.vertex_height(x as i32, y as i32 + 1) as i32;
                assert!((hn - he).abs() <= 1 && (he - hs).abs() <= 1 && (hs - hw).abs() <= 1);
                let base = hn.min(he).min(hs).min(hw);
                let pat = (hn > base, he > base, hs > base, hw > base);
                assert!(
                    pat != (true, false, true, false) && pat != (false, true, false, true),
                    "No saddle tiles allowed"
                );
            }
        }
        assert!(world.entities.iter().any(|e| e.kind == UnitKind::Lion));
        assert!(world.entities.iter().any(|e| e.kind == UnitKind::Elephant));
        assert!(world.entities.iter().any(|e| e.kind == UnitKind::Gazelle));
        let tree_count = world
            .entities
            .iter()
            .filter(|e| e.kind == UnitKind::Tree)
            .count();
        assert!(
            tree_count >= 1200,
            "Medium Hill Country map should have dense forests (>= 1200 trees, got {tree_count})"
        );
    }

    #[test]
    fn solo_player_sandbox_never_ends_prematurely() {
        let cfg = GameConfig::solo(CivChoice::Fixed(CivId::Assyrian), 77);
        let mut world = World::new(cfg, None);
        for _ in 0..200 {
            world.step(&[]);
        }
        assert_eq!(world.winner, None);
        assert_eq!(world.player(PlayerId::PLAYER1).civ, CivId::Assyrian);
    }

    #[test]
    fn deterministic_simulation_over_200_ticks() {
        let mut w1 = World::new_skirmish(96, 96, 12345, None);
        let mut w2 = World::new_skirmish(96, 96, 12345, None);
        let mut ai1 = ScriptedAi::new(PlayerId::PLAYER2);
        let mut ai2 = ScriptedAi::new(PlayerId::PLAYER2);

        for _ in 0..200 {
            let c1 = ai1.decide(&w1);
            let c2 = ai2.decide(&w2);
            w1.step(&c1);
            w2.step(&c2);
        }

        assert_eq!(w1.entities.len(), w2.entities.len());
        for (a, b) in w1.entities.iter().zip(w2.entities.iter()) {
            assert_eq!(a.id, b.id);
            assert_eq!(a.pos, b.pos);
            assert_eq!(a.hp, b.hp);
        }
    }

    #[test]
    fn pathfinding_routes_around_obstacles_and_water() {
        let mut map = TileMap::new(16, 16);
        for y in 2..14 {
            map.set_blocked(8, y, true);
        }
        let path = find_path(&map, Vec2::new(4.5, 8.5), Vec2::new(12.5, 8.5), 900);
        assert!(!path.is_empty(), "A* should find route around wall");
        for wp in &path {
            assert!(map.is_walkable(wp.x as i32, wp.y as i32));
        }
        assert!(path.last().unwrap().distance(Vec2::new(12.5, 8.5)) < 0.5);
    }

    #[test]
    fn tree_must_be_felled_before_gathering_wood() {
        let mut world = World::new(GameConfig::solo(CivChoice::Fixed(CivId::Phoenician), 9), None);
        let v_id = world
            .entities
            .iter()
            .find(|e| e.owner == PlayerId::PLAYER1 && e.kind == UnitKind::Villager)
            .unwrap()
            .id;
        let tree_id = world
            .entities
            .iter()
            .filter(|e| e.owner == PlayerId::GAIA && e.kind == UnitKind::Tree)
            .min_by(|a, b| {
                a.pos
                    .distance(world.p1_spawn)
                    .total_cmp(&b.pos.distance(world.p1_spawn))
            })
            .unwrap()
            .id;
        let init_wood = world.player(PlayerId::PLAYER1).resources.wood;

        world.step(&[(
            PlayerId::PLAYER1,
            Command::Gather {
                units: vec![v_id],
                target: tree_id,
            },
        )]);

        for _ in 0..1200 {
            world.step(&[]);
        }

        assert!(
            world.entity(tree_id).is_none_or(|t| t.is_felled),
            "Tree should be felled first"
        );
        assert!(
            world.player(PlayerId::PLAYER1).resources.wood > init_wood,
            "Villager should harvest and deposit wood after felling"
        );
    }

    #[test]
    fn deer_pushing_elephant_luring_lion_aggro_and_carcass_decay() {
        let mut world = World::new(GameConfig::solo(CivChoice::Fixed(CivId::Persian), 15), None);
        let base = world.p1_spawn + Vec2::new(4.0, 0.0);

        // 0. Undisturbed Gazelle and Elephant stand still (no random idle wandering)
        let quiet_gaz_pos = world.p1_spawn + Vec2::new(14.0, -14.0);
        let quiet_ele_pos = world.p1_spawn + Vec2::new(-14.0, -14.0);
        let quiet_gaz = world.spawn_entity(
            PlayerId::GAIA,
            UnitKind::Gazelle,
            quiet_gaz_pos,
            0,
            1.0,
            (quiet_gaz_pos.x as i32, quiet_gaz_pos.y as i32),
        );
        let quiet_ele = world.spawn_entity(
            PlayerId::GAIA,
            UnitKind::Elephant,
            quiet_ele_pos,
            0,
            1.0,
            (quiet_ele_pos.x as i32, quiet_ele_pos.y as i32),
        );
        for _ in 0..120 {
            world.step(&[]);
        }
        assert!(
            world.entity(quiet_gaz).unwrap().pos.distance(quiet_gaz_pos) < 0.01,
            "Undisturbed Gazelle should not randomly wander"
        );
        assert!(
            world.entity(quiet_ele).unwrap().pos.distance(quiet_ele_pos) < 0.01,
            "Undisturbed Elephant should not randomly wander"
        );

        // 1. Deer pushing: Villager approaches Gazelle -> Gazelle flees without attack
        let gaz_id = world.spawn_entity(
            PlayerId::GAIA,
            UnitKind::Gazelle,
            base + Vec2::new(1.5, 0.0),
            0,
            1.0,
            (base.x as i32, base.y as i32),
        );
        let gaz_start = world.entity(gaz_id).unwrap().pos;
        world.spawn_entity(
            PlayerId::PLAYER1,
            UnitKind::Villager,
            base,
            0,
            1.0,
            (base.x as i32, base.y as i32),
        );
        for _ in 0..30 {
            world.step(&[]);
        }
        assert!(
            world.entity(gaz_id).unwrap().pos.distance(gaz_start) > 0.3,
            "Gazelle should flee when unit approaches (deer pushing)"
        );

        // 2. Elephant luring: Villager shoots Elephant -> Elephant aggros onto attacker
        let ele_pos = world.p1_spawn + Vec2::new(-5.0, 0.0);
        let ele_id = world.spawn_entity(
            PlayerId::GAIA,
            UnitKind::Elephant,
            ele_pos,
            0,
            1.0,
            (ele_pos.x as i32, ele_pos.y as i32),
        );
        let vil_id = world
            .entities
            .iter()
            .find(|e| e.owner == PlayerId::PLAYER1 && e.kind == UnitKind::Villager)
            .unwrap()
            .id;
        world.step(&[(
            PlayerId::PLAYER1,
            Command::Gather {
                units: vec![vil_id],
                target: ele_id,
            },
        )]);
        for _ in 0..225 {
            world.step(&[]);
            if world
                .entity(ele_id)
                .is_some_and(|e| e.wildlife_aggro.is_some())
            {
                break;
            }
        }
        assert_eq!(
            world.entity(ele_id).unwrap().wildlife_aggro,
            Some(vil_id),
            "Elephant must aggro onto attacking villager"
        );

        // 3. Lion proactive aggro
        let lion_pos = world.p1_spawn + Vec2::new(0.0, 6.0);
        let lion_id = world.spawn_entity(
            PlayerId::GAIA,
            UnitKind::Lion,
            lion_pos,
            0,
            1.0,
            (lion_pos.x as i32, lion_pos.y as i32),
        );
        let scout_id = world.spawn_entity(
            PlayerId::PLAYER1,
            UnitKind::Scout,
            lion_pos + Vec2::new(2.0, 0.0),
            0,
            1.0,
            (lion_pos.x as i32, lion_pos.y as i32),
        );
        for _ in 0..15 {
            world.step(&[]);
        }
        assert_eq!(
            world.entity(lion_id).unwrap().wildlife_aggro,
            Some(scout_id),
            "Lion must proactively aggro nearby unit"
        );

        // 4. Carcass decay
        let dead_pos = world.p1_spawn + Vec2::new(0.0, -5.0);
        let dead_gaz = world.spawn_entity(
            PlayerId::GAIA,
            UnitKind::Gazelle,
            dead_pos,
            0,
            1.0,
            (dead_pos.x as i32, dead_pos.y as i32),
        );
        if let Some(i) = world.entity_index(dead_gaz) {
            world.entities[i].is_carcass = true;
            world.entities[i].hp = 0.0;
        }
        let init_meat = world.entity(dead_gaz).unwrap().resource_left;
        for _ in 0..60 {
            world.step(&[]);
        }
        assert!(
            world.entity(dead_gaz).unwrap().resource_left < init_meat,
            "Carcass meat should decay over time"
        );

        // 5. Depleting carcass transitions fresh carcass -> skeleton corpse
        if let Some(i) = world.entity_index(dead_gaz) {
            world.entities[i].resource_left = 0.05;
        }
        for _ in 0..10 {
            world.step(&[]);
        }
        let skeleton = world.entity(dead_gaz).unwrap();
        assert!(
            !skeleton.is_carcass && skeleton.is_skeleton_corpse,
            "Zero-meat carcass must transition to skeleton corpse"
        );
    }

    #[test]
    fn terrain_slope_indices_14_and_16_match_slp_geometry() {
        let mut map = TileMap::new(16, 16);
        let vw = map.width + 1;
        // Tile (5, 5): N=(5,5), E=(6,5), S=(6,6), W=(5,6)
        // elev[14]: N, E, W raised; S low -> (1, 1, 0, 1)
        map.vertex_elev[5 * vw + 5] = 1;
        map.vertex_elev[5 * vw + 6] = 1;
        map.vertex_elev[6 * vw + 6] = 0;
        map.vertex_elev[6 * vw + 5] = 1;
        assert_eq!(map.tile_slope_info(5, 5).1, 14);

        // Tile (9, 5): elev[16]: N, S, W raised; E low -> (1, 0, 1, 1)
        map.vertex_elev[5 * vw + 9] = 1;
        map.vertex_elev[5 * vw + 10] = 0;
        map.vertex_elev[6 * vw + 10] = 1;
        map.vertex_elev[6 * vw + 9] = 1;
        assert_eq!(map.tile_slope_info(9, 5).1, 16);
    }

    #[test]
    fn manual_dropoff_to_town_center_and_auto_resume_gathering() {
        let mut world = World::new(GameConfig::solo(CivChoice::Fixed(CivId::Phoenician), 11), None);
        let tc_id = world
            .entities
            .iter()
            .find(|e| e.owner == PlayerId::PLAYER1 && e.kind == UnitKind::TownCenter)
            .unwrap()
            .id;
        let vil_id = world
            .entities
            .iter()
            .find(|e| e.owner == PlayerId::PLAYER1 && e.kind == UnitKind::Villager)
            .unwrap()
            .id;
        let tree_id = world
            .entities
            .iter()
            .filter(|e| e.owner == PlayerId::GAIA && e.kind == UnitKind::Tree)
            .min_by(|a, b| {
                a.pos
                    .distance(world.p1_spawn)
                    .total_cmp(&b.pos.distance(world.p1_spawn))
            })
            .unwrap()
            .id;
        let tree_pos = world.entity(tree_id).unwrap().pos;

        if let Some(vi) = world.entity_index(vil_id) {
            world.entities[vi].carry_type = Some(ResourceType::Wood);
            world.entities[vi].carry_amount = 4.0;
            world.entities[vi].carry_from_hunt = false;
            world.entities[vi].state = EntityState::Gather {
                target: tree_id,
                kind: UnitKind::Tree,
                last_pos: tree_pos,
            };
        }
        let init_wood = world.player(PlayerId::PLAYER1).resources.wood;

        world.step(&[(
            PlayerId::PLAYER1,
            Command::DropOff {
                units: vec![vil_id],
                dropoff: tc_id,
            },
        )]);

        for _ in 0..300 {
            world.step(&[]);
            if world.player(PlayerId::PLAYER1).resources.wood > init_wood {
                break;
            }
        }
        assert!(
            world.player(PlayerId::PLAYER1).resources.wood >= init_wood + 4.0 - 0.01,
            "Manual DropOff should deposit carried wood at Town Center"
        );
        let resumed = world.entity(vil_id).is_some_and(|v| {
            matches!(
                v.state,
                EntityState::Gather { target, .. } if target == tree_id
            )
        });
        assert!(resumed, "Villager should automatically resume gathering after manual drop-off");
    }

    #[test]
    fn build_house_increases_pop_cap_and_trains_unit() {
        let mut world = World::new_skirmish(96, 96, 9, None);
        let v_id = world
            .entities
            .iter()
            .find(|e| e.owner == PlayerId::PLAYER1 && e.kind == UnitKind::Villager)
            .unwrap()
            .id;
        let tc_id = world
            .entities
            .iter()
            .find(|e| e.owner == PlayerId::PLAYER1 && e.kind == UnitKind::TownCenter)
            .unwrap()
            .id;
        let spot = world
            .find_build_spot_near(PlayerId::PLAYER1, UnitKind::House, world.p1_spawn, 3, 8)
            .unwrap();
        let initial_cap = world.player(PlayerId::PLAYER1).pop_cap;

        world.step(&[
            (
                PlayerId::PLAYER1,
                Command::Build {
                    builders: vec![v_id],
                    kind: UnitKind::House,
                    tile: spot,
                },
            ),
            (
                PlayerId::PLAYER1,
                Command::Train {
                    building: tc_id,
                    kind: UnitKind::Villager,
                },
            ),
        ]);

        for _ in 0..900 {
            world.step(&[]);
        }

        assert_eq!(world.player(PlayerId::PLAYER1).pop_cap, initial_cap + 4);
        assert!(world.player(PlayerId::PLAYER1).pop >= 4);
    }

    #[test]
    fn headless_skirmish_2000_ticks_stable() {
        let mut world = World::new_skirmish(96, 96, 42, None);
        let mut ai1 = ScriptedAi::new(PlayerId::PLAYER1);
        let mut ai2 = ScriptedAi::new(PlayerId::PLAYER2);
        for _ in 0..2000 {
            let mut cmds = ai1.decide(&world);
            cmds.extend(ai2.decide(&world));
            world.step(&cmds);
        }
        assert_eq!(world.tick, 2000);
        assert!(world.player(PlayerId::PLAYER1).pop >= 3 || world.winner.is_some());
    }

    #[test]
    fn genie_astar_compresses_collinear_steps_and_routes_around_walls() {
        let open = TileMap::new(32, 32);
        let goal = Vec2::new(19.5, 5.5);
        let open_path = find_path(&open, Vec2::new(4.5, 5.5), goal, 900);
        assert_eq!(
            open_path.len(),
            1,
            "Straight horizontal move compresses collinear tiles to 1 final waypoint"
        );
        assert!(open_path[0].distance(goal) < 1e-4);

        let mut walled = TileMap::new(24, 24);
        for y in 6..18 {
            walled.set_blocked(10, y, true);
        }
        let wall_goal = Vec2::new(15.5, 11.5);
        let wall_path = find_path(&walled, Vec2::new(5.5, 11.5), wall_goal, 900);
        assert!(!wall_path.is_empty());
        for wp in &wall_path {
            assert!(walled.is_walkable(wp.x as i32, wp.y as i32));
        }
        assert!(wall_path.last().unwrap().distance(wall_goal) < 1e-4);
    }

    #[test]
    fn genie_sealed_diagonal_enclosure_cannot_be_crossed() {
        let mut world = World::new(GameConfig::solo(CivChoice::Fixed(CivId::Greek), 21), None);
        world.retain_entities(|_| false);
        let (cx, cy) = (20i32, 20i32);
        for dy in -4i32..=4 {
            for dx in -4i32..=4 {
                let d = dx.abs() + dy.abs();
                world.map.set_blocked(cx + dx, cy + dy, d == 3);
            }
        }
        let start = Vec2::new(cx as f32 + 1.97, cy as f32 + 1.97);
        let u = world.spawn_entity(
            PlayerId::PLAYER1,
            UnitKind::Clubman,
            start,
            0,
            1.0,
            (cx + 1, cy + 1),
        );
        world.step(&[(
            PlayerId::PLAYER1,
            Command::Move {
                units: vec![u],
                target: Vec2::new(cx as f32 + 10.5, cy as f32 + 10.5),
            },
        )]);
        for _ in 0..400 {
            world.step(&[]);
        }
        let p = world.entity(u).unwrap().pos;
        let manhattan = (p.x.floor() as i32 - cx).abs() + (p.y.floor() as i32 - cy).abs();
        assert!(
            manhattan < 3,
            "Unit escaped sealed diagonal diamond to {p:?} (manhattan {manhattan})"
        );
    }

    #[test]
    fn idle_ally_does_not_get_pushed_aside_mover_routes_around() {
        let mut world = World::new(GameConfig::solo(CivChoice::Fixed(CivId::Greek), 31), None);
        for y in 36..=44 {
            for x in 34..=46 {
                world.map.set_blocked(x, y, false);
            }
        }
        world.retain_entities(|e| {
            !(e.pos.x >= 34.0 && e.pos.x <= 46.0 && e.pos.y >= 36.0 && e.pos.y <= 44.0)
        });
        let idle_start = Vec2::new(40.5, 40.5);
        let idle_vil = world.spawn_entity(
            PlayerId::PLAYER1,
            UnitKind::Villager,
            idle_start,
            0,
            1.0,
            (40, 40),
        );
        let mover = world.spawn_entity(
            PlayerId::PLAYER1,
            UnitKind::Clubman,
            Vec2::new(37.5, 40.5),
            0,
            1.0,
            (37, 40),
        );
        let target = Vec2::new(43.5, 40.5);
        world.step(&[(
            PlayerId::PLAYER1,
            Command::Move {
                units: vec![mover],
                target,
            },
        )]);
        for _ in 0..250 {
            world.step(&[]);
        }
        let vil_pos = world.entity(idle_vil).unwrap().pos;
        let mover_pos = world.entity(mover).unwrap().pos;
        assert!(
            vil_pos.distance(idle_start) < 1e-4,
            "Idle ally must stay stationary (no SC2 push-aside), moved to {vil_pos:?}"
        );
        assert!(
            mover_pos.distance(target) < 0.9,
            "Moving ally should route around idle blocker to target, ended at {mover_pos:?}"
        );
    }

    #[test]
    fn group_move_preserves_offsets_within_8_tiles_and_converges_beyond_8() {
        let mut world = World::new(GameConfig::solo(CivChoice::Fixed(CivId::Roman), 55), None);
        for y in 8..42 {
            for x in 8..42 {
                world.map.set_blocked(x, y, false);
            }
        }
        world.retain_entities(|e| {
            !(e.pos.x >= 8.0 && e.pos.x <= 42.0 && e.pos.y >= 8.0 && e.pos.y <= 42.0)
        });

        // Bounding box <= 8.0 tiles: preserve offsets relative to centroid
        let u0 = world.spawn_entity(
            PlayerId::PLAYER1,
            UnitKind::Clubman,
            Vec2::new(12.5, 12.5),
            0,
            1.0,
            (12, 12),
        );
        let u1 = world.spawn_entity(
            PlayerId::PLAYER1,
            UnitKind::Clubman,
            Vec2::new(16.5, 12.5),
            0,
            1.0,
            (16, 12),
        );
        world.step(&[(
            PlayerId::PLAYER1,
            Command::Move {
                units: vec![u0, u1],
                target: Vec2::new(26.5, 22.5),
            },
        )]);
        for _ in 0..500 {
            world.step(&[]);
        }
        let p0 = world.entity(u0).unwrap().pos;
        let p1 = world.entity(u1).unwrap().pos;
        assert!(
            (p1.x - p0.x) > 3.0,
            "Tight group (<= 8 tiles) should preserve relative offset, got {p0:?} vs {p1:?}"
        );

        // Bounding box > 8.0 tiles: converge on the click target
        let w0 = world.spawn_entity(
            PlayerId::PLAYER1,
            UnitKind::Clubman,
            Vec2::new(12.5, 32.5),
            0,
            1.0,
            (12, 32),
        );
        let w1 = world.spawn_entity(
            PlayerId::PLAYER1,
            UnitKind::Clubman,
            Vec2::new(22.5, 32.5),
            0,
            1.0,
            (22, 32),
        );
        let converge = Vec2::new(34.5, 32.5);
        world.step(&[(
            PlayerId::PLAYER1,
            Command::Move {
                units: vec![w0, w1],
                target: converge,
            },
        )]);
        for _ in 0..600 {
            world.step(&[]);
        }
        let q0 = world.entity(w0).unwrap().pos;
        let q1 = world.entity(w1).unwrap().pos;
        assert!(
            q0.distance(q1) < 2.0 && q0.distance(converge) < 1.5 && q1.distance(converge) < 1.5,
            "Wide group (> 8 tiles) should converge on target {converge:?}, got {q0:?} and {q1:?}"
        );
    }
}
