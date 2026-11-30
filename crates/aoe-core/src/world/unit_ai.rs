//! `UnitAIModule` (`aiuaimod.cpp`) and the tribe modules (`taiuaimd.cpp`) for the
//! player's units: the visible-unit lists (`vis_unit.cpp`), `bestUnitToAttack`, the idle
//! search, the attacked reaction (`processNotify`), `askForHelp` and running away.
//!
//! Notifies other than `UNIT_AI_NOTIFY_ATTACKED` are not sent by the simulation. The end of
//! a game action is read from the entity state at the next AI update instead
//! (`ACTION_COMPLETED` / `ACTION_FAILED`).

use super::*;
use crate::sim::{
    AI_ACTION_ATTACK, AI_ACTION_BUILD, AI_ACTION_CONVERT, AI_ACTION_GATHER, AI_ACTION_HEAL, AI_ACTION_HUNT,
    AI_ACTION_MOVE, AI_ACTION_REPAIR, AI_ORDER_ATTACK, AI_ORDER_GATHER, AI_ORDER_HUNT, AI_ORDER_MOVE,
    AI_ORDER_REPAIR, QueuedOrder,
};

/// `Visible_Unit_Manager::Build_Distance_Table` from `NormalLOS` (`visible.cpp`):
/// `[dy * 16 + dx]` = the smallest line-of-sight radius that covers the offset.
pub(super) const LOS_DISTANCE: [u8; 256] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
    1, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
    2, 2, 3, 4, 5, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
    3, 3, 4, 4, 5, 6, 7, 8, 9, 10, 10, 11, 12, 13, 14, 15,
    4, 4, 5, 5, 6, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16,
    5, 5, 5, 6, 6, 7, 8, 9, 9, 10, 11, 12, 13, 14, 15, 16,
    6, 6, 6, 7, 7, 8, 9, 9, 10, 11, 12, 13, 13, 14, 15, 16,
    7, 7, 7, 8, 8, 9, 9, 10, 11, 11, 12, 13, 14, 15, 16, 255,
    8, 8, 8, 9, 9, 9, 10, 11, 11, 12, 13, 14, 14, 15, 16, 255,
    9, 9, 9, 10, 10, 10, 11, 11, 12, 13, 14, 14, 15, 16, 255, 255,
    10, 10, 10, 10, 11, 11, 12, 12, 13, 14, 14, 15, 16, 16, 255, 255,
    11, 11, 11, 11, 12, 12, 13, 13, 14, 14, 15, 16, 16, 255, 255, 255,
    12, 12, 12, 12, 13, 13, 13, 14, 14, 15, 16, 16, 255, 255, 255, 255,
    13, 13, 13, 13, 14, 14, 14, 15, 15, 16, 16, 255, 255, 255, 255, 255,
    14, 14, 14, 14, 15, 15, 15, 16, 16, 255, 255, 255, 255, 255, 255, 255,
    15, 15, 15, 15, 16, 16, 16, 255, 255, 255, 255, 255, 255, 255, 255, 255,
];

// `object_group` values (`m_s_obj.h`).
pub(super) const G_ARTIFACT: i16 = 1;
pub(super) const G_TRADE_BOAT: i16 = 2;
pub(super) const G_BUILDING: i16 = 3;
pub(super) const G_CIVILIAN: i16 = 4;
pub(super) const G_HUNTED: i16 = 9;
pub(super) const G_PREDATOR: i16 = 10;
pub(super) const G_PRIEST: i16 = 0x12;
pub(super) const G_TRANSPORT_BOAT: i16 = 0x14;
pub(super) const G_FISHING_BOAT: i16 = 0x15;
pub(super) const G_WALL: i16 = 0x1B;
const GROUPS: usize = 64;

/// `TribeSoldierUnitAIModule::importantObjects`.
const SOLDIER_GROUPS: [i16; 21] = [
    0, 3, 4, 0x1A, 0x18, 6, 0x23, 0x19, 0x11, 0x0C, 0x17, 0x24, 0x1C, 0x12, 0x0D, 0x1B, 0x16, 0x14, 0x02, 0x15, 0x27,
];
/// `TribePriestUnitAIModule::importantObjects`.
const PRIEST_GROUPS: [i16; 17] = [3, 0, 4, 0x1A, 0x18, 6, 0x19, 0x11, 10, 0x0C, 0x23, 0x17, 0x24, 0x1C, 0x12, 0x0D, 0x27];
/// `TribeCivilianUnitAIModule::importantObjects`.
const CIVILIAN_GROUPS: [i16; 11] = [3, 7, 8, 9, 10, 0x0F, 0x11, 0x12, 0x20, 0x21, 0x1B];

const MASTER_CATAPULT1: i16 = 35;
const MASTER_CATAPULT2: i16 = 36;
const MASTER_SCOUT: i16 = 299;
const MASTER_BUILDER: i16 = 118;
const MASTER_WONDER: i16 = 276;
const TOWER_MASTERS: [i16; 3] = [79, 199, 69];

/// One `VISIBLE_UNIT_REC`: the tile is where the object was when the player last
/// started or stopped seeing it.
#[derive(Debug, Clone, Copy)]
pub(super) struct VisRec {
    pub id: EntityId,
    pub owner: u8,
    pub x: u8,
    pub y: u8,
}

/// `Visible_Unit_Manager::PlayerDataPtrs`: per player, per object group, the objects it
/// sees.
#[derive(Debug, Clone, Default)]
pub(super) struct VisUnits {
    lists: Vec<Vec<Vec<VisRec>>>,
}

impl VisUnits {
    fn list(&mut self, player: usize, group: usize) -> &mut Vec<VisRec> {
        if self.lists.len() <= player {
            self.lists.resize_with(player + 1, || vec![Vec::new(); GROUPS]);
        }
        &mut self.lists[player][group]
    }

    fn get(&self, player: usize, group: usize) -> &[VisRec] {
        self.lists.get(player).and_then(|l| l.get(group)).map_or(&[], |v| v.as_slice())
    }
}

/// The unit AI module an object gets (`TRIBE_Combat_Object::initUnitAI`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AiModule {
    Soldier,
    Tower,
    Building,
    Civilian,
    Priest,
    Wildlife,
    Other,
}

/// `UnitAIModule::processIdle` results.
const IDLE_NOTHING: i32 = 5;
const IDLE_TASKED: i32 = 6;

impl World {
    // ------------------------------------------------------------ objects

    /// The live master of an object.
    pub(super) fn emaster(&self, idx: usize) -> Option<&aoe_assets::DatUnit> {
        let e = &self.entities[idx];
        self.tech.get(e.owner.0 as usize)?.master(Self::master_id(e))
    }

    /// `master_obj->object_group` (a fallback by kind without a DAT).
    pub(super) fn egroup(&self, idx: usize) -> i16 {
        if let Some(m) = self.emaster(idx) {
            return m.class;
        }
        let k = self.entities[idx].kind;
        if k == UnitKind::Villager {
            G_CIVILIAN
        } else if k == UnitKind::Priest {
            G_PRIEST
        } else if k.is_wall() {
            G_WALL
        } else if k.is_building() {
            G_BUILDING
        } else if k.is_artifact() {
            G_ARTIFACT
        } else if k.is_wildlife() {
            G_HUNTED
        } else if k.is_military() {
            6
        } else {
            -1
        }
    }

    /// Objects that are `RGE_Combat_Object`s (and so keep visible-unit records).
    fn is_combat_object(&self, idx: usize) -> bool {
        match self.emaster(idx) {
            Some(m) => m.unit_type >= 50 && m.unit_type != 60,
            None => {
                let k = self.entities[idx].kind;
                k.is_mobile() || k.is_building()
            }
        }
    }

    pub(super) fn ai_module(&self, idx: usize) -> AiModule {
        let e = &self.entities[idx];
        if e.kind == UnitKind::WatchTower {
            return AiModule::Tower;
        }
        if e.kind.is_building() {
            return AiModule::Building;
        }
        if !e.kind.is_mobile() || e.kind.is_artifact() {
            return AiModule::Other;
        }
        match self.egroup(idx) {
            G_CIVILIAN => AiModule::Civilian,
            G_PRIEST => AiModule::Priest,
            G_HUNTED | G_PREDATOR => AiModule::Wildlife,
            G_FISHING_BOAT | G_TRADE_BOAT | G_TRANSPORT_BOAT => AiModule::Other,
            _ if e.kind.is_wildlife() => AiModule::Wildlife,
            _ => AiModule::Soldier,
        }
    }

    /// `idleTimeoutValue` of the module.
    fn base_idle_timeout(module: AiModule) -> u32 {
        match module {
            AiModule::Soldier => 1500,
            _ => 3000,
        }
    }

    fn computer_player(&self, p: PlayerId) -> bool {
        !p.is_gaia() && !self.player(p).is_human
    }

    fn weapon_range(&self, idx: usize) -> f32 {
        let e = &self.entities[idx];
        self.stats_for(e.owner).get(e.kind).range
    }

    fn min_weapon_range(&self, idx: usize) -> f32 {
        let e = &self.entities[idx];
        self.stats_for(e.owner).get(e.kind).min_range
    }

    fn eradius(&self, idx: usize) -> f32 {
        let e = &self.entities[idx];
        self.stats_for(e.owner).get(e.kind).radius
    }

    /// `RGE_Static_Object::distance_to_object`: the gap between the two boxes.
    pub(super) fn distance_to_object(&self, a: usize, b: usize) -> f32 {
        let (pa, pb) = (self.entities[a].pos, self.entities[b].pos);
        let (ra, rb) = (self.eradius(a), self.eradius(b));
        let x = ((pb.x - pa.x).abs() - ra - rb).max(0.0);
        let y = ((pb.y - pa.y).abs() - ra - rb).max(0.0);
        (x * x + y * y).sqrt()
    }

    /// `RGE_Combat_Object::inAttackRange`.
    fn in_attack_range(&self, a: usize, b: usize) -> bool {
        let r = self.eradius(a);
        let reach = self.weapon_range(a) + (2.0 * r * r).sqrt() + 0.3;
        self.distance_to_object(a, b) <= reach
    }

    /// `RGE_Combat_Object::damageCapability()`: the sum of the positive weapon values.
    fn damage_capability(&self, idx: usize) -> f32 {
        self.emaster(idx).map_or(0.0, |m| {
            m.attacks.iter().filter(|a| a.1 > 0).map(|a| a.1 as f32).sum()
        })
    }

    /// `target->master_obj->calc_base_damage_ability(attacker master)`.
    fn base_damage_ability(&self, target: usize, attacker: usize) -> f32 {
        let (Some(tm), Some(am)) = (self.emaster(target), self.emaster(attacker)) else {
            return 1.0;
        };
        let mut total = 0.0f32;
        if tm.unit_type >= 50 {
            let base = tm.combat_ext.base_armor as i32;
            for &(class, value) in &am.attacks {
                let mut armor = base;
                for a in &tm.armors {
                    if a.0 == class {
                        armor = a.1 as i32;
                    }
                }
                let d = value as f32 - armor as f32;
                if d > 0.0 {
                    total += d;
                }
            }
        } else {
            for &(_, value) in &am.attacks {
                if value > 0 {
                    total += value as f32;
                }
            }
        }
        total.max(1.0).trunc()
    }

    /// `RGE_Combat_Object::damageCapability(attacker)`: what `attacker` would take off `target`
    /// with one hit.
    fn damage_against(&self, attacker: usize, target: usize) -> f32 {
        let e = &self.entities[attacker];
        self.calc_damage(e.owner, Self::master_id(e), target, Some(e.id)).unwrap_or(0.0)
    }

    // ------------------------------------------------------------ visible units

    /// The players that see `(x, y)` now (the low bits of `unified_map_offsets`). The AI's
    /// sight is real line of sight even when the map is shown all visible.
    fn sight_mask(&self, x: i32, y: i32) -> u16 {
        self.fog.seen_bits(x, y)
    }

    /// `visibleStatus` with `mutualVisibleMask`: the player or an ally sees the tile.
    fn mutually_visible(&self, owner: PlayerId, x: i32, y: i32) -> bool {
        let mask = self.sight_mask(x, y);
        (1..self.players.len().min(16))
            .any(|p| mask & (1 << p) != 0 && self.is_ally(owner, PlayerId(p as u8)))
    }

    /// `RGE_Combat_Object::update` → `Visible_Unit_Manager::Update_Unit_Info`: when the
    /// sight bits of the object's tile change, it is added to the lists of the players that
    /// start seeing it (at its tile now) and removed from those that stop. A player that
    /// keeps seeing it keeps the tile it was added at.
    pub(super) fn update_vis_record(&mut self, idx: usize) {
        if !self.is_combat_object(idx) {
            return;
        }
        let (pos, id, owner) = {
            let e = &self.entities[idx];
            (e.pos, e.id, e.owner)
        };
        let (x, y) = (pos.x as i32, pos.y as i32);
        let new = self.sight_mask(x, y);
        let old = std::mem::replace(&mut self.entities[idx].vis_unified, new);
        let changed = new ^ old;
        if changed == 0 {
            return;
        }
        let group = self.egroup(idx);
        if !(0..GROUPS as i16).contains(&group) {
            return;
        }
        for p in 0..self.players.len().min(16) {
            if changed & (1 << p) == 0 {
                continue;
            }
            let list = self.vis_units.list(p, group as usize);
            if new & (1 << p) != 0 {
                list.push(VisRec { id, owner: owner.0, x: x.clamp(0, 255) as u8, y: y.clamp(0, 255) as u8 });
            } else if let Some(i) = list.iter().position(|r| r.id == id) {
                list.swap_remove(i);
            }
        }
    }

    /// `~RGE_Combat_Object`: the object leaves every list.
    pub(super) fn remove_vis_records(&mut self, idx: usize) {
        let mask = std::mem::take(&mut self.entities[idx].vis_unified);
        if mask == 0 {
            return;
        }
        let id = self.entities[idx].id;
        let group = self.egroup(idx);
        if !(0..GROUPS as i16).contains(&group) {
            return;
        }
        for p in 0..16 {
            if mask & (1 << p) != 0 {
                let list = self.vis_units.list(p, group as usize);
                if let Some(i) = list.iter().position(|r| r.id == id) {
                    list.swap_remove(i);
                }
            }
        }
    }

    /// `unitDiplomacy` of `viewer` for objects of `owner`: 0 Gaia, 1 self, 2 ally,
    /// 4 enemy (no neutral stance here).
    fn diplomacy_list(&self, viewer: PlayerId, owner: PlayerId) -> usize {
        if owner.is_gaia() {
            0
        } else if owner == viewer {
            1
        } else if self.is_ally(viewer, owner) {
            2
        } else {
            4
        }
    }

    /// `UnitAIModule::search` → `Visible_Unit_Manager::GetVisibleUnits`: the objects of the
    /// module's important groups the owner sees within the unit's line of sight (by record
    /// tile, at most 15), sorted into diplomacy lists, each with its table distance.
    fn search(&self, idx: usize, module: AiModule) -> [Vec<(EntityId, i32)>; 5] {
        let mut out: [Vec<(EntityId, i32)>; 5] = Default::default();
        let groups: &[i16] = match module {
            AiModule::Soldier | AiModule::Tower | AiModule::Building => &SOLDIER_GROUPS,
            AiModule::Civilian => &CIVILIAN_GROUPS,
            AiModule::Priest => &PRIEST_GROUPS,
            _ => return out,
        };
        let e = &self.entities[idx];
        let mut range = self.stats_for(e.owner).get(e.kind).los as i32;
        if Self::master_id(e) == MASTER_BUILDER {
            range += range;
        }
        let los = range.min(15);
        let (px, py) = (e.pos.x as i32, e.pos.y as i32);
        let viewer = e.owner;
        for &g in groups {
            for r in self.vis_units.get(viewer.0 as usize, g as usize) {
                let (dx, dy) = ((r.x as i32 - px).abs(), (r.y as i32 - py).abs());
                if dx > los || dy > los {
                    continue;
                }
                let d = LOS_DISTANCE[((dy & 15) * 16 + (dx & 15)) as usize] as i32;
                if d > los {
                    continue;
                }
                let list = self.diplomacy_list(viewer, PlayerId(r.owner));
                if out[list].len() < 0x100 {
                    out[list].push((r.id, d));
                }
            }
        }
        out
    }

    // ------------------------------------------------------------ targets

    /// `TribePriestUnitAIModule::canConvert`: full faith, and not a town center, wall,
    /// artifact, wonder or flag; priests and buildings need their player attributes.
    pub(super) fn can_convert(&self, idx: usize, t_idx: usize) -> bool {
        let e = &self.entities[idx];
        if e.faith < 100.0 || Self::master_id(&self.entities[t_idx]) == MASTER_WONDER {
            return false;
        }
        self.convert_blocker(e.owner, e.faith, t_idx).is_none()
    }

    /// `canAttackUnit` of the unit's module.
    fn can_attack(&self, idx: usize, module: AiModule, t_idx: usize) -> bool {
        if module == AiModule::Priest {
            self.can_convert(idx, t_idx)
        } else {
            self.can_attack_unit(module, t_idx)
        }
    }

    /// `canAttackUnit` of the module.
    fn can_attack_unit(&self, module: AiModule, t_idx: usize) -> bool {
        match module {
            AiModule::Soldier | AiModule::Civilian | AiModule::Tower => self.egroup(t_idx) != G_ARTIFACT,
            AiModule::Priest => false,
            _ => false,
        }
    }

    /// `canAttackUnitAtNeutrality` of the module (list 3).
    fn can_attack_at_neutrality(module: AiModule, group: i16) -> bool {
        match module {
            AiModule::Tower => !matches!(group, G_BUILDING | G_WALL | G_CIVILIAN | G_FISHING_BOAT | G_TRADE_BOAT),
            AiModule::Soldier => !matches!(
                group,
                G_BUILDING | G_WALL | G_CIVILIAN | G_FISHING_BOAT | G_TRADE_BOAT | G_TRANSPORT_BOAT
            ),
            _ => false,
        }
    }

    /// `object_state <= ACTIVE` for a target.
    fn ai_target_alive(&self, t_idx: usize) -> bool {
        let t = &self.entities[t_idx];
        !t.is_dying() && !t.is_carcass && t.hp > 0.0
    }

    /// The common filter of both `bestUnitToAttack` loops.
    fn bua_valid(&self, idx: usize, module: AiModule, t_idx: usize, list: usize, walls: bool) -> bool {
        let me = &self.entities[idx];
        let t = &self.entities[t_idx];
        if !self.ai_target_alive(t_idx) || self.is_ally(me.owner, t.owner) {
            return false;
        }
        let g = self.egroup(t_idx);
        if !walls && g == G_WALL {
            return false;
        }
        let mid = Self::master_id(me);
        if g == G_BUILDING && t.hp <= 1.0 && (mid == MASTER_CATAPULT1 || mid == MASTER_CATAPULT2) {
            return false;
        }
        self.can_attack(idx, module, t_idx) && (list != 3 || Self::can_attack_at_neutrality(module, g))
    }

    /// `UnitAIModule::bestUnitToAttack(allowWallAttacks, quickCheck)`.
    pub(super) fn best_unit_to_attack(&mut self, idx: usize, allow_walls: bool, quick: bool) -> Option<EntityId> {
        let module = self.ai_module(idx);
        let lists = self.search(idx, module);
        let los = {
            let e = &self.entities[idx];
            self.stats_for(e.owner).get(e.kind).los
        };
        // Not the easy-difficulty single-player reaction distance.
        let modifier = (los as i32) * 2;
        let cur = self.entities[idx].ai.target;
        let cur_idx = cur.and_then(|t| self.entity_index(t));
        let walls = allow_walls && cur_idx.is_some_and(|t| self.egroup(t) == G_WALL);
        let min_range = self.min_weapon_range(idx);
        let range = self.weapon_range(idx);

        let mut best: Option<EntityId> = None;
        let mut best_score = 0.0f32;
        let mut cur_is_building = false;
        let mut damaging = 0i32;
        let mut threats = 0i32;
        let mut non_current = 0i32;
        let mut enemy_distance = 100_000.0f32;
        let mut closest: Option<EntityId> = None;

        for list in (2..=4).rev() {
            for &(tid, d) in &lists[list] {
                let Some(ti) = self.entity_index(tid) else { continue };
                if !self.bua_valid(idx, module, ti, list, walls) {
                    continue;
                }
                let distance = self.distance_to_object(idx, ti);
                if min_range <= distance && modifier >= d {
                    if Some(tid) != cur {
                        non_current += 1;
                    }
                    let g = self.egroup(ti);
                    if g != G_BUILDING {
                        damaging += 1;
                    }
                    if self.damage_capability(ti) > 0.0 {
                        threats += 1;
                    }
                    if g != G_BUILDING {
                        if distance < range + 1.0 {
                            // closestEnemyDistance: counted, not read.
                        }
                        if distance < enemy_distance {
                            enemy_distance = distance;
                            closest = Some(tid);
                        }
                    }
                }
            }
        }

        let attacking = self.entities[idx].ai.action == AI_ACTION_ATTACK;
        'current: {
            let (Some(cid), Some(ci), false, true) = (cur, cur_idx, quick, attacking) else { break 'current };
            if non_current != 0 {
                let tp = self.entities[ci].pos;
                if !self.mutually_visible(self.entities[idx].owner, tp.x as i32, tp.y as i32) {
                    break 'current;
                }
                if !self.in_attack_range(idx, ci) && !self.can_path(idx, cid, range) {
                    break 'current;
                }
            }
            let t = &self.entities[ci];
            if t.is_dying() || t.is_carcass || self.is_ally(self.entities[idx].owner, t.owner) {
                break 'current;
            }
            if Self::master_id(t) == MASTER_WONDER {
                return Some(cid);
            }
            best = Some(cid);
            let mut score = self.damage_capability(ci) * 50.0 + self.base_damage_ability(ci, idx) * 100.0;
            let hp = self.entities[ci].hp;
            if hp > 0.0 {
                score /= hp;
            }
            let distance = self.distance_to_object(ci, idx);
            if damaging < 2 {
                if distance != 0.0 {
                    score /= distance;
                }
            } else if distance != 0.0 {
                score /= damaging as f32 * distance * 0.5;
            }
            best_score = score;
            if self.egroup(ci) != G_BUILDING {
                damaging += 1;
                cur_is_building = false;
            } else {
                cur_is_building = true;
            }
            if self.damage_capability(ci) > 0.0 {
                threats += 1;
            }
        }

        if damaging > 1
            && let Some(c) = closest
            && let Some(ci) = self.entity_index(c)
            && (self.in_attack_range(idx, ci) || self.can_path(idx, c, range))
        {
            return Some(c);
        }

        for list in (2..=4).rev() {
            for &(tid, d) in &lists[list] {
                let Some(ti) = self.entity_index(tid) else { continue };
                if !self.bua_valid(idx, module, ti, list, walls) {
                    continue;
                }
                let distance = self.distance_to_object(idx, ti);
                if !(min_range <= distance && modifier >= d) {
                    continue;
                }
                let in_range = self.in_attack_range(idx, ti);
                if quick && !in_range {
                    continue;
                }
                if !quick && !in_range && !self.can_path(idx, tid, range) {
                    continue;
                }
                let threat = self.damage_capability(ti) * 50.0;
                if threats > 0 && threat == 0.0 {
                    continue;
                }
                let mut score = self.base_damage_ability(ti, idx) * 100.0 + threat;
                let hp = self.entities[ti].hp;
                if hp > 0.0 {
                    score /= hp;
                }
                if d != 0 {
                    score /= d as f32;
                }
                if damaging > 1 {
                    score /= (d * d * d) as f32;
                }
                let g = self.egroup(ti);
                if best.is_none() || cur_is_building || g != G_BUILDING {
                    if best.is_none() || (cur_is_building && g != G_BUILDING) || score > best_score {
                        best = Some(tid);
                        cur_is_building = g == G_BUILDING;
                        best_score = score;
                    }
                }
            }
        }
        best
    }

    // ------------------------------------------------------------ tasks

    /// The unit AI action of the entity's running game action (-1: none) and its target.
    fn game_action(&self, idx: usize) -> (i32, Option<EntityId>) {
        let e = &self.entities[idx];
        if e.kind == UnitKind::WatchTower {
            // The tower's attack action lives in its AI fields (`tower_fire`).
            return if e.ai.action == AI_ACTION_ATTACK { (AI_ACTION_ATTACK, e.ai.target) } else { (-1, None) };
        }
        match &e.state {
            EntityState::Idle | EntityState::Dying => (-1, None),
            EntityState::Move(_) | EntityState::AttackMove(_) => (AI_ACTION_MOVE, None),
            EntityState::AttackUnit(t) => (AI_ACTION_ATTACK, Some(*t)),
            EntityState::AttackGround { .. } => (AI_ACTION_ATTACK, None),
            EntityState::Gather { target, kind, .. } => {
                let hunting = kind.is_wildlife()
                    && self.entity(*target).is_some_and(|t| !t.is_carcass && !t.is_dying());
                (if hunting { AI_ACTION_HUNT } else { AI_ACTION_GATHER }, Some(*target))
            }
            EntityState::ReturnResource { .. } => (AI_ACTION_GATHER, e.ai.target),
            EntityState::Build(t) => {
                let repair = self.entity(*t).is_some_and(|b| b.is_completed());
                (if repair { AI_ACTION_REPAIR } else { AI_ACTION_BUILD }, Some(*t))
            }
            EntityState::Convert(t) => (AI_ACTION_CONVERT, Some(*t)),
            EntityState::Heal(t) => (AI_ACTION_HEAL, Some(*t)),
        }
    }

    /// `RGE_Action_Object::work2` / `move_to` with a unit AI: a player's command sets the
    /// order, action and target from the task it started (`setTaskedByPlayer` empties the
    /// notify queue). `Stop` is `RGE_Combat_Object::stop` → `stopObject(1)`.
    pub(super) fn ai_tasked_by_player(&mut self, player: PlayerId, cmd: &Command) {
        let (units, stop): (&[EntityId], bool) = match cmd {
            Command::Move { units, .. }
            | Command::AttackMove { units, .. }
            | Command::AttackUnit { units, .. }
            | Command::Gather { units, .. }
            | Command::DropOff { units, .. }
            | Command::Heal { units, .. }
            | Command::AttackGround { units, .. } => (units, false),
            Command::Build { builders, .. }
            | Command::RepairOrBuild { builders, .. }
            | Command::BuildWall { builders, .. } => (builders, false),
            Command::Stop { units } => (units, true),
            _ => return,
        };
        for &uid in units {
            let Some(idx) = self.entity_index(uid) else { continue };
            // A player's command only tasks that player's own units (an id list naming
            // someone else's units used to stop or re-task them).
            if self.entities[idx].owner != player
                || !self.entities[idx].kind.is_mobile()
                || self.entities[idx].is_dying()
            {
                continue;
            }
            if stop {
                self.ai_stop_object(idx, true);
                continue;
            }
            let (action, target) = self.game_action(idx);
            if action == -1 {
                continue;
            }
            let pos = match (target.and_then(|t| self.entity(t)), &self.entities[idx].state) {
                (Some(t), _) => t.pos,
                (None, EntityState::Move(p) | EntityState::AttackMove(p)) => *p,
                (None, EntityState::AttackGround { pos, .. }) => *pos,
                _ => self.entities[idx].pos,
            };
            let ai = &mut self.entities[idx].ai;
            ai.order = action + 100;
            ai.action = action;
            ai.last_target_set(target, pos);
            ai.stop_after_kill = false;
            self.entities[idx].notify.clear();
        }
    }

    /// `UnitAIModule::stopObject(checkOrderAndAction)`.
    fn ai_stop_object(&mut self, idx: usize, check: bool) {
        let ai = &mut self.entities[idx].ai;
        if !check || ai.action + 100 == ai.order {
            ai.last_order = ai.order;
            ai.order = -1;
        }
        ai.action = -1;
        self.ai_stop_action(idx);
    }

    /// `objectValue->stopAction()`: the running game action ends.
    fn ai_stop_action(&mut self, idx: usize) {
        if matches!(self.entities[idx].state, EntityState::Dying) || !self.entities[idx].kind.is_mobile() {
            return;
        }
        self.stop_moving(idx);
        let e = &mut self.entities[idx];
        e.state = EntityState::Idle;
        e.attack_engaged = false;
        e.fight_t = None;
        e.swing = None;
        if e.kind == UnitKind::Villager {
            e.villager_action = VillagerAction::Idle;
        }
    }

    /// `UnitAIModule::removeCurrentTarget`.
    fn ai_remove_target(&mut self, idx: usize) {
        let ai = &mut self.entities[idx].ai;
        ai.target = None;
        ai.target_pos = Vec2::new(-1.0, -1.0);
    }

    /// `UnitAIModule::attackObject(target, 1)` (the civilian module hunts animals).
    pub(super) fn ai_attack_object(&mut self, idx: usize, target: EntityId) -> bool {
        let Some(ti) = self.entity_index(target) else { return false };
        let module = self.ai_module(idx);
        if !self.can_attack(idx, module, ti) {
            return false;
        }
        let owner = self.entities[idx].owner;
        let tpos = self.entities[ti].pos;
        if module == AiModule::Civilian && matches!(self.egroup(ti), G_HUNTED | G_PREDATOR) {
            return self.ai_hunt_object(idx, target);
        }
        if module == AiModule::Priest {
            self.start_convert(idx, target);
            if !matches!(self.entities[idx].state, EntityState::Convert(_)) {
                return false;
            }
            let ai = &mut self.entities[idx].ai;
            ai.action = AI_ACTION_CONVERT;
            ai.last_target_set(Some(target), tpos);
            return true;
        }
        self.attack_flare(idx, target);
        if module == AiModule::Tower {
            // A new `RGE_Action_Attack` (`target_x` -1: the first check measures range).
            self.entities[idx].action_pos = Vec2::new(-1.0, -1.0);
            let ai = &mut self.entities[idx].ai;
            ai.action = AI_ACTION_ATTACK;
            ai.last_target_set(Some(target), tpos);
            return true;
        }
        // `RGE_Combat_Object::attack`: a new attack action.
        let kind = self.entities[idx].kind;
        let range = self.stats_for(owner).get(kind).range.max(0.4);
        let e = &mut self.entities[idx];
        e.state = EntityState::AttackUnit(target);
        e.stuck_ticks = 0;
        e.attack_engaged = false;
        e.swing = None;
        e.fight_t = None;
        self.start_move_to(idx, tpos, Some(target), range);
        let ai = &mut self.entities[idx].ai;
        ai.action = AI_ACTION_ATTACK;
        ai.last_target_set(Some(target), tpos);
        true
    }

    /// `UnitAIModule::huntObject` / `gatherObject`: the villager's gather task on `target`.
    fn ai_hunt_object(&mut self, idx: usize, target: EntityId) -> bool {
        let (owner, id) = (self.entities[idx].owner, self.entities[idx].id);
        self.apply_command(owner, &Command::Gather { units: vec![id], target });
        let (action, t) = self.game_action(idx);
        if t != Some(target) {
            return false;
        }
        let tpos = self.entity(target).map_or(self.entities[idx].pos, |t| t.pos);
        let ai = &mut self.entities[idx].ai;
        ai.action = action;
        ai.last_target_set(Some(target), tpos);
        true
    }

    /// `UnitAIModule::moveTo(x, y, z, range, 1)`.
    fn ai_move_to(&mut self, idx: usize, goal: Vec2) -> bool {
        if !self.entities[idx].kind.is_mobile() || self.stats_for(self.entities[idx].owner).get(self.entities[idx].kind).speed <= 0.0 {
            return false;
        }
        let goal = self.clamp_world(goal);
        let e = &mut self.entities[idx];
        e.state = EntityState::Move(goal);
        e.stuck_ticks = 0;
        e.attack_engaged = false;
        e.fight_t = None;
        e.swing = None;
        if e.kind == UnitKind::Villager {
            e.villager_action = VillagerAction::Walking;
        }
        self.start_move_to(idx, goal, None, 0.4);
        let ai = &mut self.entities[idx].ai;
        ai.action = AI_ACTION_MOVE;
        ai.last_target_set(None, goal);
        true
    }

    /// `UnitAIModule::evasiveMoveTo`: up to five random steps (0–3 tiles per axis) until
    /// the point is passable, then a move there.
    fn ai_evasive_move_to(&mut self, idx: usize, mut x: f32, mut y: f32) -> bool {
        let (w, h) = (self.map.width as f32, self.map.height as f32);
        let clamp = |v: f32, size: f32| if v < 0.0 { 0.0 } else if v >= size { size - 1.0 } else { v };
        x = clamp(x, w);
        y = clamp(y, h);
        let mut rng = crate::sim::MsvcRand::new(self.ai_seed_for(idx));
        for _ in 0..5 {
            if self.map.is_walkable(x as i32, y as i32) {
                break;
            }
            if rng.rand() % 2 != 0 {
                x += (rng.rand() % 4) as f32;
            } else {
                x -= (rng.rand() % 4) as f32;
            }
            if rng.rand() % 2 != 0 {
                y += (rng.rand() % 4) as f32;
            } else {
                y -= (rng.rand() % 4) as f32;
            }
            x = clamp(x, w);
            y = clamp(y, h);
        }
        self.ai_move_to(idx, Vec2::new(x, y))
    }

    /// `UnitAIModule::runAwayFromAttackers(1)`: four times the unit's speed straight away
    /// from the sum of the directions to its attackers.
    fn ai_run_away(&mut self, idx: usize) -> bool {
        let pos = self.entities[idx].pos;
        let mut d = Vec2::ZERO;
        for a in self.entities[idx].ai.attackers.clone() {
            if let Some(ae) = self.entity(a) {
                d += ae.pos - pos;
            }
        }
        let len = d.length();
        if len <= 0.0 {
            return false;
        }
        let speed = self.stats_for(self.entities[idx].owner).get(self.entities[idx].kind).speed;
        let away = pos - d / len * (speed * 4.0);
        self.ai_evasive_move_to(idx, away.x, away.y)
    }

    /// `UnitAIModule::askForHelp`: own or allied idle units with a unit AI (not artifacts,
    /// buildings, villagers, fishing / transport boats, priests or walls) within 3 tiles
    /// in the caller's visible lists are ordered to attack.
    fn ai_ask_for_help(&mut self, idx: usize, attacker: EntityId) {
        if self.entity_index(attacker).is_none() {
            return;
        }
        let module = self.ai_module(idx);
        let lists = self.search(idx, module);
        let me = self.entities[idx].id;
        let owner = self.entities[idx].owner;
        for list in 1..=2 {
            for &(oid, _) in &lists[list] {
                if oid == me {
                    continue;
                }
                let Some(oi) = self.entity_index(oid) else { continue };
                let o = &self.entities[oi];
                if !o.kind.is_mobile() || o.is_dying() || o.is_carcass {
                    continue;
                }
                let g = self.egroup(oi);
                if matches!(g, G_ARTIFACT | G_BUILDING | G_CIVILIAN | G_FISHING_BOAT | G_PRIEST | G_TRANSPORT_BOAT | G_WALL) {
                    continue;
                }
                if !(o.owner == owner || self.is_ally(o.owner, owner)) {
                    continue;
                }
                if self.distance_to_object(idx, oi) > 3.0 {
                    continue;
                }
                let oa = &self.entities[oi].ai;
                if oa.action != -1 || oa.order != -1 || !oa.queue.is_empty() {
                    continue;
                }
                // `order(ATTACK, immediate)`: stop, then `processOrder` → `attackObject`.
                self.ai_remove_target(oi);
                self.ai_stop_object(oi, true);
                self.entities[oi].notify.clear();
                if self.ai_attack_object(oi, attacker) {
                    self.entities[oi].ai.order = AI_ORDER_ATTACK;
                }
            }
        }
    }

    // ------------------------------------------------------------ update

    /// `UnitAIModule::update(uTime)` for a player's unit (wildlife keeps its own AI).
    pub(super) fn unit_ai_update(&mut self, idx: usize, ut_ms: u32, buf: &mut Vec<usize>) {
        let module = self.ai_module(idx);
        if module == AiModule::Wildlife || module == AiModule::Other {
            let notes = std::mem::take(&mut self.entities[idx].notify);
            if module == AiModule::Wildlife {
                for n in notes {
                    match n {
                        Notify::Attacked { attacker } => self.ai_on_attacked(idx, attacker, buf),
                    }
                }
                self.ai_wildlife(idx, ut_ms, buf);
            }
            return;
        }
        if module == AiModule::Building {
            // `TribeBuildingUnitAIModule::processNotify`: a hit building records the attacker
            // and (a human player's) calls for help; it does nothing else.
            self.ai_drop_stale_attacker(idx);
            let notes = std::mem::take(&mut self.entities[idx].notify);
            for n in notes {
                match n {
                    Notify::Attacked { attacker } => self.ai_record_attacker(idx, attacker),
                }
            }
            return;
        }
        if self.entities[idx].ai.idle_timeout == 0 {
            // `setAdjustedIdleTimeout`: rand % (timeout / 2) + timeout * 3 / 4.
            let t = Self::base_idle_timeout(module);
            let r = crate::sim::MsvcRand::new(self.ai_seed_for(idx)).rand() as u32;
            self.entities[idx].ai.idle_timeout = r % (t >> 1) + ((t * 3) >> 2);
        }
        // A game action started outside the unit AI (a gather loop's next target, a
        // return trip) is what the unit is doing now.
        let (gact, gtarget) = self.game_action(idx);
        if gact != -1 {
            let tpos = gtarget.and_then(|t| self.entity(t)).map(|t| t.pos);
            let ai = &mut self.entities[idx].ai;
            ai.action = gact;
            if gtarget.is_some() && ai.target != gtarget {
                ai.last_target_set(gtarget, tpos.unwrap_or(ai.target_pos));
            }
        }

        // The current target is gone or dead.
        if let Some(t) = self.entities[idx].ai.target {
            match self.entity_index(t) {
                None => {
                    self.entities[idx].ai.target = None;
                    if self.entities[idx].ai.action == AI_ACTION_ATTACK {
                        self.ai_remove_target(idx);
                        self.ai_stop_object(idx, true);
                        self.entities[idx].ai.idle_timer = Self::base_idle_timeout(module);
                    }
                }
                Some(ti) => {
                    let action = self.entities[idx].ai.action;
                    let requires_live = self.entities[idx].ai.stop_after_kill
                        || matches!(action, AI_ACTION_ATTACK | AI_ACTION_HEAL | AI_ACTION_CONVERT | AI_ACTION_REPAIR);
                    if !self.ai_target_alive(ti) && requires_live {
                        self.entities[idx].ai.stop_after_kill = false;
                        if action == AI_ACTION_ATTACK {
                            let r = self.ai_process_idle(idx, module, false);
                            let order = self.entities[idx].ai.order;
                            if r == IDLE_NOTHING {
                                // The fallback walks to where the target was when the
                                // attack began (`currentTargetX/Y` are not refreshed).
                                let goal = self.entities[idx].ai.target_pos;
                                if self.ai_move_to(idx, goal) {
                                    let ai = &mut self.entities[idx].ai;
                                    ai.last_order = order;
                                    ai.order = -1;
                                } else {
                                    self.ai_remove_target(idx);
                                    self.ai_stop_object(idx, true);
                                }
                            } else {
                                let ai = &mut self.entities[idx].ai;
                                ai.last_order = order;
                                ai.order = -1;
                            }
                        } else {
                            self.ai_remove_target(idx);
                            self.ai_stop_object(idx, true);
                        }
                    }
                }
            }
        }

        self.ai_drop_stale_attacker(idx);

        self.entities[idx].ai.idle_timer = self.entities[idx].ai.idle_timer.saturating_add(ut_ms);

        let notes = std::mem::take(&mut self.entities[idx].notify);
        for n in notes {
            let r = match n {
                Notify::Attacked { attacker } => match module {
                    AiModule::Civilian => self.ai_civilian_attacked(idx, attacker),
                    _ => self.ai_base_attacked(idx, module, attacker),
                },
            };
            if r == 3 {
                break;
            }
        }

        // The game action ended: `ACTION_COMPLETED` / `ACTION_FAILED` for it.
        let (gact, _) = self.game_action(idx);
        let action = self.entities[idx].ai.action;
        if gact == -1 && action != -1 {
            let order = self.entities[idx].ai.order;
            if module != AiModule::Civilian && order == AI_ORDER_ATTACK && action == AI_ACTION_ATTACK {
                if self.ai_process_idle(idx, module, false) == IDLE_NOTHING {
                    let human = !self.computer_player(self.entities[idx].owner);
                    let goal = self.entities[idx].ai.target_pos;
                    if !human && self.ai_move_to(idx, goal) {
                        let ai = &mut self.entities[idx].ai;
                        ai.last_order = order;
                        ai.order = -1;
                    } else {
                        self.ai_remove_target(idx);
                        self.ai_stop_object(idx, true);
                    }
                }
            } else {
                self.ai_remove_target(idx);
                self.ai_stop_object(idx, true);
            }
        }

        // Queued orders run when there is no action (`processOrder`; the loop skips the
        // order after a removed one, as in the original).
        if self.entities[idx].ai.action == -1 && self.game_action(idx).0 == -1 {
            let mut i = 0;
            while i < self.entities[idx].ai.queue.len() {
                let o = self.entities[idx].ai.queue.remove(i);
                if self.ai_process_order(idx, o) {
                    break;
                }
                i += 1;
            }
        }

        let ai = &self.entities[idx].ai;
        let busy = ai.action != -1 || ai.target.is_some();
        if ai.idle_timer > ai.idle_timeout {
            self.entities[idx].ai.idle_timer = 0;
            if !busy {
                self.ai_process_idle(idx, module, true);
            }
        } else if busy {
            self.entities[idx].ai.idle_timer = 0;
        }
    }

    /// The tower's `RGE_Action_Attack::ready_to_attack`: `None` when the action fails
    /// (state 13: hidden, closer than the minimum range, or out of range — a tower cannot
    /// move), `Some(false)` to wait (a dying target), `Some(true)` to fire. Range is measured
    /// only after the target moved more than 0.5 since the last check.
    pub(super) fn tower_ready(&mut self, idx: usize) -> Option<bool> {
        let t = self.entities[idx].ai.target?;
        let Some(ti) = self.entity_index(t) else { return Some(false) };
        if !self.ai_target_alive(ti) {
            return Some(false);
        }
        let owner = self.entities[idx].owner;
        if self.attack_target_hidden(owner, ti) {
            return None;
        }
        let tp = self.entities[ti].pos;
        let last = self.entities[idx].action_pos;
        if (tp.x - last.x).abs() <= 0.5 && (tp.y - last.y).abs() <= 0.5 {
            return Some(true);
        }
        let d = self.distance_to_object(idx, ti);
        if d < self.min_weapon_range(idx) {
            return None;
        }
        let r = self.eradius(idx);
        if d <= (2.0 * r * r).sqrt() + self.weapon_range(idx) + 0.3 {
            self.entities[idx].action_pos = tp;
            return Some(true);
        }
        None
    }

    /// `ACTION_FAILED` for the tower's attack: `removeCurrentTarget`, `stopObject(1)`.
    pub(super) fn tower_attack_failed(&mut self, idx: usize) {
        self.ai_remove_target(idx);
        self.ai_stop_object(idx, true);
    }

    /// `attackingUnitsValue`: the first attacker that is gone, dead or no longer targeting
    /// this object is dropped (one per update).
    fn ai_drop_stale_attacker(&mut self, idx: usize) {
        let me = self.entities[idx].id;
        let attackers = self.entities[idx].ai.attackers.clone();
        for (i, a) in attackers.iter().enumerate() {
            let keep = self.entity_index(*a).is_some_and(|ai| {
                let ae = &self.entities[ai];
                (ae.kind.is_mobile() || ae.kind == UnitKind::WatchTower) && !ae.is_dying() && ae.ai.target == Some(me)
            });
            if !keep {
                self.entities[idx].ai.attackers.remove(i);
                break;
            }
        }
    }

    /// `UnitAIModule::processOrder` for the orders the simulation queues.
    fn ai_process_order(&mut self, idx: usize, o: QueuedOrder) -> bool {
        let ok = match o.order {
            AI_ORDER_ATTACK => o.target.is_some_and(|t| self.ai_attack_object(idx, t)),
            AI_ORDER_GATHER | AI_ORDER_HUNT => o.target.is_some_and(|t| self.ai_hunt_object(idx, t)),
            AI_ORDER_MOVE => self.ai_move_to(idx, o.pos),
            AI_ORDER_REPAIR | crate::sim::AI_ORDER_BUILD => o.target.is_some_and(|t| {
                let (owner, id) = (self.entities[idx].owner, self.entities[idx].id);
                self.apply_command(owner, &Command::RepairOrBuild { builders: vec![id], target: t });
                self.game_action(idx).1 == Some(t)
            }),
            _ => false,
        };
        if ok {
            self.entities[idx].ai.order = o.order;
        }
        ok
    }

    /// `processIdle(doSearch)` of the module.
    fn ai_process_idle(&mut self, idx: usize, module: AiModule, _do_search: bool) -> i32 {
        match module {
            AiModule::Soldier => {
                let e = &self.entities[idx];
                let owner = e.owner;
                if owner.is_gaia() {
                    return IDLE_NOTHING;
                }
                // A player's scout does not look for fights.
                if !self.computer_player(owner) && Self::master_id(e) == MASTER_SCOUT {
                    return IDLE_NOTHING;
                }
                if self.config.bronze_age_combat_only && self.player(owner).age < Age::Bronze {
                    return IDLE_NOTHING;
                }
                if let Some(t) = self.best_unit_to_attack(idx, true, false)
                    && self.ai_attack_object(idx, t)
                {
                    return IDLE_TASKED;
                }
                IDLE_NOTHING
            }
            AiModule::Priest => self.ai_priest_idle(idx),
            AiModule::Tower => {
                let owner = self.entities[idx].owner;
                if self.config.bronze_age_combat_only && self.player(owner).age < Age::Bronze {
                    return IDLE_NOTHING;
                }
                if let Some(t) = self.best_unit_to_attack(idx, true, false)
                    && self.ai_attack_object(idx, t)
                {
                    return IDLE_TASKED;
                }
                IDLE_NOTHING
            }
            _ => IDLE_NOTHING,
        }
    }

    /// Records an attacker (`attackingUnitsValue`), asking for help first when it is new
    /// and the unit belongs to a human player. Returns whether it was new.
    fn ai_record_attacker(&mut self, idx: usize, attacker: EntityId) {
        let known = self.entities[idx].ai.attackers.contains(&attacker);
        if !known {
            if !self.computer_player(self.entities[idx].owner) && self.entities[idx].ai.target != Some(attacker) {
                self.ai_ask_for_help(idx, attacker);
            }
            self.entities[idx].ai.attackers.push(attacker);
        }
    }

    /// `UnitAIModule::processNotify(UNIT_AI_NOTIFY_ATTACKED)`.
    fn ai_base_attacked(&mut self, idx: usize, module: AiModule, attacker: EntityId) -> i32 {
        self.ai_record_attacker(idx, attacker);
        let owner = self.entities[idx].owner;
        let computer = self.computer_player(owner);
        let order = self.entities[idx].ai.order;
        if order != -1 && !computer {
            return 2;
        }
        let Some(a_idx) = self.entity_index(attacker) else { return 2 };
        if self.entities[a_idx].owner == owner {
            return 2;
        }
        if self.entities[idx].ai.action == AI_ACTION_HEAL && self.ai_run_away(idx) {
            return 3;
        }
        let range = self.weapon_range(idx);
        let reachable = |w: &mut World| w.in_attack_range(idx, a_idx) || w.can_path(idx, attacker, range);
        if let Some(ti) = self.entities[idx].ai.target.and_then(|t| self.entity_index(t)) {
            let g = self.egroup(ti);
            let tm = Self::master_id(&self.entities[ti]);
            if matches!(g, G_BUILDING | G_WALL) && !TOWER_MASTERS.contains(&tm) && !computer {
                if !self.can_attack(idx, module, a_idx) || !reachable(self) {
                    self.ai_run_away(idx);
                    return 3;
                }
                self.ai_attack_object(idx, attacker);
                return 3;
            }
            if !computer || tm == MASTER_WONDER {
                return 2;
            }
            // A computer player's unit takes the attacker when it can kill it faster.
            let target_dc = self.damage_capability(ti);
            let own = if target_dc != 0.0 { self.damage_against(idx, ti) } else { 0.0 };
            if self.can_attack(idx, module, a_idx) && own == 0.0 && reachable(self) {
                self.ai_attack_object(idx, attacker);
            }
            let kill = |w: &World, t: usize| {
                let d = w.damage_against(idx, t);
                if d > 0.0 { w.entities[t].hp / d } else { 25_000.0 }
            };
            let (kt, ka) = (kill(self, ti), kill(self, a_idx));
            if self.can_attack(idx, module, a_idx) && ka < kt && reachable(self) {
                self.ai_attack_object(idx, attacker);
            }
            return 2;
        }
        if self.can_attack(idx, module, a_idx) && reachable(self) {
            if self.ai_attack_object(idx, attacker) && self.entities[idx].ai.order != AI_ORDER_ATTACK {
                self.entities[idx].ai.order = -1;
            }
            return 3;
        }
        if self.entities[idx].ai.action != AI_ACTION_MOVE {
            self.ai_run_away(idx);
        }
        3
    }

    /// `TribeCivilianUnitAIModule::processNotify(UNIT_AI_NOTIFY_ATTACKED)`: a villager
    /// fights back against an animal and runs from anything else, then goes back to its
    /// order. Moving, attacking, repairing (and hunting a predator that bites) go on.
    fn ai_civilian_attacked(&mut self, idx: usize, attacker: EntityId) -> i32 {
        let Some(a_idx) = self.entity_index(attacker) else { return 2 };
        self.ai_record_attacker(idx, attacker);
        let e = &self.entities[idx];
        let speed = e.vel.length();
        let order = e.ai.order;
        let attacker_gaia = self.entities[a_idx].owner.is_gaia();
        if order == AI_ORDER_MOVE && speed > 0.0 {
            return 2;
        }
        if order == AI_ORDER_ATTACK || order == AI_ORDER_REPAIR {
            return 2;
        }
        if order == AI_ORDER_HUNT
            && attacker_gaia
            && e.ai.target.and_then(|t| self.entity_index(t)).is_some_and(|t| self.egroup(t) == G_PREDATOR)
            && e.attack_engaged
        {
            return 2;
        }
        let queued = QueuedOrder { order, target: e.ai.target, pos: e.ai.target_pos };
        if attacker_gaia {
            if order != -1 {
                self.entities[idx].ai.queue.push(queued);
                self.entities[idx].ai.order = AI_ORDER_ATTACK;
                self.ai_attack_object(idx, attacker);
                self.entities[idx].ai.stop_after_kill = true;
                return 3;
            }
            self.ai_attack_object(idx, attacker);
            return 3;
        }
        if self.entities[idx].ai.action == AI_ACTION_MOVE && speed != 0.0 {
            return 3;
        }
        self.entities[idx].ai.queue.push(queued);
        self.ai_stop_object(idx, true);
        self.ai_run_away(idx);
        3
    }
}

impl World {
    /// `TribePriestUnitAIModule::processIdle`: a human player's priest waits. A computer
    /// player's converts what `bestUnitToAttack` picks, else heals now and then.
    fn ai_priest_idle(&mut self, idx: usize) -> i32 {
        if !self.computer_player(self.entities[idx].owner) {
            return IDLE_NOTHING;
        }
        if let Some(t) = self.best_unit_to_attack(idx, true, false)
            && self.ai_attack_object(idx, t)
        {
            return IDLE_TASKED;
        }
        let enemies = self.search(idx, AiModule::Priest)[4].len() as i32;
        let r = crate::sim::MsvcRand::new(self.ai_seed_for(idx)).rand() % (enemies + 2);
        if enemies > 0 && r > enemies
            && let Some(t) = self.best_unit_to_heal(idx, true)
        {
            self.start_heal(idx, t);
            let pos = self.entity(t).map_or(Vec2::ZERO, |e| e.pos);
            let ai = &mut self.entities[idx].ai;
            ai.action = AI_ACTION_HEAL;
            ai.last_target_set(Some(t), pos);
            return IDLE_TASKED;
        }
        IDLE_NOTHING
    }

    /// `TribePriestUnitAIModule::bestUnitToHeal(idleHeal)`: in the priest's own list, then
    /// its allies' (Gaia's priests also neutral and enemy), a wounded non-building unit the
    /// priest can reach — within 4 (table distance) unless idle-healing, within 2 for
    /// Gaia — with the smallest `max_hp - hp / distance` (the original precedence).
    pub(super) fn best_unit_to_heal(&mut self, idx: usize, idle_heal: bool) -> Option<EntityId> {
        let lists = self.search(idx, AiModule::Priest);
        let me = self.entities[idx].id;
        let gaia = self.entities[idx].owner.is_gaia();
        let max_list = if gaia { 4 } else { 2 };
        for list in 1..=max_list {
            let mut best: Option<(EntityId, f32)> = None;
            for &(uid, d) in &lists[list] {
                if uid == me {
                    continue;
                }
                let Some(ui) = self.entity_index(uid) else { continue };
                if self.egroup(ui) == G_BUILDING {
                    continue;
                }
                let u = &self.entities[ui];
                if (u.max_hp as i32 as f32) <= u.hp || u.is_dying() || u.is_carcass {
                    continue;
                }
                if !idle_heal && d > 4 {
                    continue;
                }
                if gaia && d > 2 {
                    continue;
                }
                if !self.can_path(idx, uid, 1.0) {
                    continue;
                }
                let u = &self.entities[ui];
                let need = u.max_hp as i32 as f32 - u.hp / d as f32;
                if best.is_none_or(|(_, n)| need < n) {
                    best = Some((uid, need));
                }
            }
            if let Some((id, _)) = best {
                return Some(id);
            }
        }
        None
    }
}

impl crate::sim::UnitAi {
    /// `setCurrentTarget(o, x, y, z)`.
    pub(super) fn last_target_set(&mut self, target: Option<EntityId>, pos: Vec2) {
        self.target = target;
        self.target_pos = pos;
    }
}
