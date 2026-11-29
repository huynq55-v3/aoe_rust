//! Per-player master objects and effects (`effects.cpp`, `teffects.cpp`, `player.cpp`,
//! `m_*_obj.cpp::modify*`).
//!
//! Every player owns a copy of its civ's master-object table. Effects (civ bonus, later
//! techs) edit that copy, so all stats the simulation reads come from DAT data instead of
//! hard-coded bonuses.

use aoe_assets::{DatEffect, DatFile, DatTech, DatUnit};
use std::collections::{HashMap, HashSet};

/// `PLAYER_ATTRIBUTE_*` indices used by the engine.
pub mod attr {
    pub const FOOD: usize = 0;
    pub const WOOD: usize = 1;
    pub const STONE: usize = 2;
    pub const GOLD: usize = 3;
    pub const TOOL_AGE_TECH: usize = 25;
    pub const CURRENT_AGE: usize = 6;
    pub const BRONZE_AGE_TECH: usize = 23;
    pub const IRON_AGE_TECH: usize = 24;
    pub const FAITH_RECHARGE_RATE: usize = 35;
    /// Food a farm produces before it is used up (`RGE_Action_Make` timer, `act_make.cpp:32`).
    pub const FARM_FOOD: usize = 36;
    pub const TRIBUTE_FEE: usize = 46;
    pub const ALLIED_LOS: usize = 50;
}

/// Master object type (`unit_type` in the DAT): which `modify` overrides exist.
mod mtype {
    pub const ANIMATED: u8 = 20;
    pub const MOVING: u8 = 30;
    pub const ACTION: u8 = 40;
    pub const COMBAT: u8 = 50;
    pub const MISSILE: u8 = 60;
    pub const TRIBE_COMBAT: u8 = 70;
    pub const BUILDING: u8 = 80;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Set,
    Add,
    Mul,
}

#[derive(Debug, Clone, Default)]
pub struct PlayerTech {
    /// `RGE_Player::master_objects`, keyed by unit id.
    pub masters: HashMap<i16, DatUnit>,
    /// `RGE_Player::attributes`.
    pub attributes: Vec<f32>,
    /// Techs disabled by effect command 102 (`TRIBE_Player::tech_abling(.., 0)`).
    pub disabled_techs: HashSet<i16>,
    /// Effects applied so far, in order (for debugging and observation).
    pub applied_effects: Vec<i16>,
    /// `Tech_Player_Tree::state` per DAT tech: -1 disabled, 0 not available, 1 available,
    /// 2 researching, 3 done.
    pub tech_state: Vec<i8>,
    /// `Tech_Player_Tree::research_done` (seconds of research so far).
    pub tech_done: Vec<f32>,
    /// `RGE_Player::modify_tobj(.., flag 17)` also sets the facet of the player's live
    /// buildings of that master (`TRIBE_Building_Object::modify`): `(id, group, facet)`
    /// events for the world to apply, drained by it.
    pub facet_events: Vec<(i16, i16, u8)>,
}

pub mod tech_state {
    pub const DISABLED: i8 = -1;
    pub const UNAVAILABLE: i8 = 0;
    pub const AVAILABLE: i8 = 1;
    pub const RESEARCHING: i8 = 2;
    pub const DONE: i8 = 3;
}

impl PlayerTech {
    /// Copy of civ `civ_index`'s master players table (`RGE_Player::RGE_Player`).
    pub fn new(dat: &DatFile, civ_index: usize) -> Self {
        let civ = &dat.civs[civ_index.min(dat.civs.len() - 1)];
        Self {
            masters: civ.units.clone(),
            attributes: civ.attributes.clone(),
            disabled_techs: HashSet::new(),
            applied_effects: Vec::new(),
            tech_state: vec![0; dat.techs.len()],
            tech_done: vec![0.0; dat.techs.len()],
            facet_events: Vec::new(),
        }
    }

    pub fn state(&self, tech: usize) -> i8 {
        self.tech_state.get(tech).copied().unwrap_or(tech_state::DISABLED)
    }

    /// `TRIBE_Player_Tech::do_tech` + `TRIBE_Tech::do_tech`: mark done, run the effect, then
    /// `check_for_new_tech` (which may chain into more `do_tech`).
    pub fn do_tech(&mut self, effects: &[DatEffect], techs: &[DatTech], id: usize) -> bool {
        let st = self.state(id);
        if !(st < tech_state::DONE && st > tech_state::DISABLED) {
            return false;
        }
        self.tech_state[id] = tech_state::DONE;
        // A zeroed row still runs (effect 0 when its effect field is 0).
        let effect = techs[id].effect;
        if effect >= 0 {
            self.do_effect(effects, effect);
        }
        self.check_for_new_tech(effects, techs);
        true
    }

    /// `TRIBE_Player_Tech::check_for_new_tech` (`tech.cpp:476`), including the original's
    /// quirk: a `pre_reqs` slot of 0 counts as "needs tech 0" (only -1 means none).
    pub fn check_for_new_tech(&mut self, effects: &[DatEffect], techs: &[DatTech]) {
        for i in 0..self.tech_state.len().min(techs.len()) {
            let st = self.tech_state[i];
            if st < tech_state::RESEARCHING && st > tech_state::DISABLED {
                let t = &techs[i];
                let done = t
                    .required_techs
                    .iter()
                    .filter(|&&r| r >= 0 && self.state(r as usize) == tech_state::DONE)
                    .count() as i16;
                if done >= t.required_count {
                    if t.research_time as f32 <= self.tech_done[i] {
                        self.do_tech(effects, techs, i);
                    } else if self.tech_state[i] < tech_state::AVAILABLE {
                        self.tech_state[i] = tech_state::AVAILABLE;
                    }
                } else if self.tech_state[i] > tech_state::UNAVAILABLE {
                    self.tech_state[i] = tech_state::UNAVAILABLE;
                }
            }
        }
    }

    /// `TRIBE_Player_Tech::disable`: not for done techs; `id < 0` disables all.
    pub fn disable(&mut self, id: i16) {
        if id < 0 {
            for st in &mut self.tech_state {
                if *st != tech_state::DONE {
                    *st = tech_state::DISABLED;
                }
            }
        } else if let Some(st) = self.tech_state.get_mut(id as usize)
            && *st != tech_state::DONE
        {
            *st = tech_state::DISABLED;
        }
    }

    /// Paid cost of a tech as (food, wood, stone, gold).
    pub fn tech_cost(techs: &[DatTech], id: usize) -> [f32; 4] {
        let mut c = [0.0; 4];
        for &(res, amount, used) in &techs[id].costs {
            if res >= 0 && (res as usize) < 4 && used != 0 {
                c[res as usize] += amount as f32;
            }
        }
        c
    }

    /// `TRIBE_Player_Tech::research`: add work; returns true when the tech just finished.
    pub fn research(&mut self, effects: &[DatEffect], techs: &[DatTech], id: usize, amount: f32) -> bool {
        if self.state(id) != tech_state::RESEARCHING {
            return false;
        }
        self.tech_done[id] += amount;
        if !(self.tech_done[id] < techs[id].research_time as f32) {
            self.do_tech(effects, techs, id);
            return true;
        }
        false
    }

    /// `TRIBE_Player_Tech::cancel_research` without the refund (the caller refunds).
    pub fn cancel_research(&mut self, id: usize) -> bool {
        if self.state(id) == tech_state::RESEARCHING {
            self.tech_state[id] = tech_state::AVAILABLE;
            self.tech_done[id] = 0.0;
            return true;
        }
        false
    }

    pub fn attribute(&self, index: usize) -> f32 {
        self.attributes.get(index).copied().unwrap_or(0.0)
    }

    pub fn master(&self, id: i16) -> Option<&DatUnit> {
        self.masters.get(&id)
    }

    /// `TRIBE_Effects::do_effect` followed by `RGE_Effects::do_effect`. Running objects are
    /// not touched here; callers refresh live entities from the new stats.
    pub fn do_effect(&mut self, effects: &[DatEffect], effect_id: i16) {
        if effect_id < 0 {
            return;
        }
        let Some(effect) = effects.get(effect_id as usize) else {
            return;
        };
        self.applied_effects.push(effect_id);
        // TRIBE pass: only 102 (disable tech) does anything.
        for c in &effect.commands {
            if c.command == 102 {
                self.disabled_techs.insert(c.amount as i16);
                // `TRIBE_Player::tech_abling(id, 0)`.
                self.disable(c.amount as i16);
            }
        }
        for c in &effect.commands {
            match c.command {
                0 => {
                    if c.c == 17 {
                        self.facet_events.push((c.a, c.b, c.amount as i32 as u8));
                    }
                    self.modify_tobj(c.a, c.b, c.amount, c.c, Op::Set)
                }
                4 => self.modify_tobj(c.a, c.b, c.amount, c.c, Op::Add),
                5 => self.modify_tobj(c.a, c.b, c.amount, c.c, Op::Mul),
                1 => {
                    let a = c.a;
                    if a > -1 && (a as usize) < self.attributes.len() {
                        if c.b == 0 {
                            self.attributes[a as usize] = c.amount;
                        } else {
                            self.attributes[a as usize] += c.amount;
                        }
                    }
                }
                2 => {
                    if c.a > -1
                        && let Some(m) = self.masters.get_mut(&c.a)
                    {
                        m.static_ext.available = c.b as u8;
                    }
                }
                3 => self.copy_obj(c.a, c.b),
                // 6 (resource multiply) has no case in the shipped game; 101 is a no-op.
                _ => {}
            }
        }
    }

    /// `RGE_Player::modify_tobj*`: a unit id, or every master of class `group` when `id < 0`.
    fn modify_tobj(&mut self, id: i16, group: i16, amount: f32, attribute: i16, op: Op) {
        let flag = attribute as u8;
        if id >= 0 {
            if let Some(m) = self.masters.get_mut(&id) {
                modify_master(m, amount, flag, op);
            }
        } else if group >= 0 {
            for m in self.masters.values_mut() {
                if m.class == group {
                    modify_master(m, amount, flag, op);
                }
            }
        }
    }

    /// `RGE_Player::copy_obj` / `RGE_Master_Static_Object::copy_obj`: `dest` becomes a copy
    /// of `source` but keeps its id and availability.
    fn copy_obj(&mut self, dest: i16, source: i16) {
        let Some(src) = self.masters.get(&source).cloned() else {
            return;
        };
        let Some(d) = self.masters.get_mut(&dest) else {
            return;
        };
        let (id, available, hide) = (d.id, d.static_ext.available, d.static_ext.hide_in_scenario_editor);
        *d = src;
        d.id = id;
        d.static_ext.available = available;
        d.static_ext.hide_in_scenario_editor = hide;
    }
}

/// Virtual `modify` / `modify_delta` / `modify_percent` chain of the master class
/// (`TRIBE_Master_Building_Object` → `TRIBE_Master_Combat_Object` → `RGE_Master_Missile_Object`
/// → `RGE_Master_Combat_Object` → `RGE_Master_Action_Object` → `RGE_Master_Moving_Object`
/// → `RGE_Master_Animated_Object` → `RGE_Master_Static_Object`), including the original's
/// quirks.
fn modify_master(m: &mut DatUnit, amount: f32, flag: u8, op: Op) {
    let t = m.unit_type;
    if t == mtype::BUILDING && flag == 17 {
        if let Some(b) = m.building_ext.as_mut() {
            match op {
                Op::Set => b.building_facet = amount as i16,
                Op::Add => b.building_facet += amount as i16,
                Op::Mul => {}
            }
        }
        if op != Op::Mul {
            return;
        }
    }
    if t >= mtype::TRIBE_COMBAT && tribe_combat_modify(m, amount, flag, op) {
        return;
    }
    if t == mtype::MISSILE
        && flag == 19
        && let Some(me) = m.missile_ext.as_mut()
    {
        // Every op sets it, then falls through to the combat chain.
        me.targetting_type = amount as i32 as u8;
    }
    if t >= mtype::COMBAT && combat_modify(m, amount, flag, op) {
        return;
    }
    if t >= mtype::ACTION && flag == 13 {
        m.moving_ext.work_rate = apply(m.moving_ext.work_rate, amount, op);
        return;
    }
    if t >= mtype::MOVING && flag == 6 {
        m.moving_ext.turn_speed = apply(m.moving_ext.turn_speed, amount, op);
        return;
    }
    if t >= mtype::ANIMATED && flag == 5 {
        m.speed = apply(m.speed, amount, op);
        return;
    }
    static_modify(m, amount, flag, op);
}

fn apply(v: f32, amount: f32, op: Op) -> f32 {
    match op {
        Op::Set => amount,
        Op::Add => (amount as f64 + v as f64) as f32,
        Op::Mul => (amount as f64 * v as f64) as f32,
    }
}

fn static_modify(m: &mut DatUnit, amount: f32, flag: u8, op: Op) {
    match flag {
        0 => {
            m.hp = match op {
                Op::Set => amount as i32 as i16,
                Op::Add => m.hp.wrapping_add(amount as i32 as i16),
                Op::Mul => (m.hp as f32 * amount) as i16,
            }
        }
        1 => m.los = apply(m.los, amount, op),
        2 => {
            m.static_ext.obj_max = match op {
                Op::Set => amount as i32 as u8,
                Op::Add => m.static_ext.obj_max.wrapping_add(amount as i32 as u8),
                Op::Mul => (m.static_ext.obj_max as f32 * amount) as u8,
            }
        }
        3 => m.collision_size.0 = apply(m.collision_size.0, amount, op),
        4 => m.collision_size.1 = apply(m.collision_size.1, amount, op),
        14 => {
            m.resource_capacity = match op {
                Op::Set => amount as i32 as i16,
                Op::Add => m.resource_capacity.wrapping_add(amount as i32 as i16),
                Op::Mul => (m.resource_capacity as f32 * amount) as i16,
            }
        }
        _ => {}
    }
}

/// `RGE_Master_Combat_Object::modify*`. Returns true when the flag was handled here.
fn combat_modify(m: &mut DatUnit, amount: f32, flag: u8, op: Op) -> bool {
    match flag {
        8 | 9 => {
            let list = if flag == 8 { &mut m.armors } else { &mut m.attacks };
            let packed = amount as i32;
            let key = ((packed >> 8) & 0xff) as usize;
            let value = (packed & 0xff) as i16;
            match op {
                // Set uses the high byte as an *index* into the list.
                Op::Set => {
                    if key < list.len() {
                        list[key].1 = value;
                    }
                }
                // Add finds the entry by class (type); the low byte is unsigned.
                Op::Add => {
                    if let Some(e) = list.iter_mut().find(|e| e.0 as usize == key) {
                        e.1 = e.1.wrapping_add(value);
                    }
                }
                Op::Mul => {}
            }
            true
        }
        6 => {
            // Set is not handled here and falls through to the moving object.
            if op == Op::Set {
                return false;
            }
            m.moving_ext.turn_speed = apply(m.moving_ext.turn_speed, amount, op);
            true
        }
        10 => {
            m.reload_time = apply(m.reload_time, amount, op);
            true
        }
        11 => {
            m.combat_ext.base_hit_chance = match op {
                Op::Set => amount as i16,
                Op::Add => m.combat_ext.base_hit_chance.wrapping_add(amount as i32 as i16),
                Op::Mul => (m.combat_ext.base_hit_chance as f32 * amount) as i16,
            };
            true
        }
        12 => {
            m.max_range = apply(m.max_range, amount, op);
            true
        }
        15 => {
            m.combat_ext.base_armor = match op {
                Op::Set => amount as i32 as u8,
                Op::Add => m.combat_ext.base_armor.wrapping_add(amount as i32 as u8),
                // Shipped bug: multiplies missile_id instead of base_armor.
                Op::Mul => (m.combat_ext.missile_id as f32 * amount) as i32 as u8,
            };
            true
        }
        16 => {
            m.combat_ext.missile_id = match op {
                Op::Set => amount as i32 as u8 as i16,
                Op::Add => m.combat_ext.missile_id.wrapping_add(amount as i32 as i16),
                Op::Mul => (m.combat_ext.missile_id as f32 * amount) as i16,
            };
            true
        }
        18 => {
            // Every op assigns.
            m.combat_ext.defense_terrain_bonus = amount as i32 as i16;
            true
        }
        _ => false,
    }
}

/// `TRIBE_Master_Combat_Object::modify*` (100 = cost, 101 = special set). Returns true when
/// handled.
fn tribe_combat_modify(m: &mut DatUnit, amount: f32, flag: u8, op: Op) -> bool {
    match (flag, op) {
        (100, _) => {
            for cost in m.costs.iter_mut().filter(|c| c.paid != 0) {
                cost.amount = match op {
                    Op::Set => amount as i32 as i16,
                    Op::Add => cost.amount.wrapping_add(amount as i16),
                    Op::Mul => (cost.amount as f32 * amount) as i16,
                };
            }
            true
        }
        (101, Op::Set) => {
            for cost in m.costs.iter_mut().filter(|c| c.paid == 0) {
                cost.amount = (-amount) as i32 as i16;
            }
            for s in m.resource_storages.iter_mut() {
                match s.resource_type {
                    4 => s.amount = amount,
                    11 | 19 => s.amount = -amount,
                    _ => {}
                }
            }
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dat() -> Option<DatFile> {
        let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default())
            .join("AOE1/data2/empires.dat");
        path.exists().then(|| DatFile::load_file(&path).unwrap())
    }

    fn civ_tech(dat: &DatFile, civ: usize) -> PlayerTech {
        let mut t = PlayerTech::new(dat, civ);
        t.do_effect(&dat.effects, dat.civs[civ].tech_tree_id);
        t
    }

    #[test]
    fn civ_bonuses_come_from_dat_effects() {
        let Some(dat) = dat() else { return };
        // Assyrian (4): class Civilian speed += 0.2, archers reload = 1.1.
        let a = civ_tech(&dat, 4);
        assert!((a.master(83).unwrap().speed - 1.3).abs() < 1e-5);
        assert!((a.master(123).unwrap().speed - 1.3).abs() < 1e-5);
        assert!((a.master(4).unwrap().reload_time - 1.1).abs() < 1e-5);
        // Sumerian (8): villagers +15 HP, farms +250 food.
        let s = civ_tech(&dat, 8);
        assert_eq!(s.master(83).unwrap().hp, 40);
        assert_eq!(s.attribute(attr::FARM_FOOD), 500.0);
        // Hittite (6): archers +1 pierce attack.
        let h = civ_tech(&dat, 6);
        assert_eq!(h.master(4).unwrap().attacks.iter().find(|a| a.0 == 3).unwrap().1, 4);
        // Shang (10): villagers cost 35 food; the unpaid pop entry is untouched.
        let sh = civ_tech(&dat, 10);
        let c = sh.master(83).unwrap().costs;
        assert_eq!((c[0].resource_type, c[0].amount), (0, 35));
        assert_eq!((c[2].resource_type, c[2].amount), (4, 1));
        // Egyptian has no Phalanx-only techs disabled check here; just that it disables some.
        assert!(!civ_tech(&dat, 1).disabled_techs.is_empty());
        // Unmodified civ table stays as loaded.
        assert_eq!(PlayerTech::new(&dat, 4).master(83).unwrap().speed, 1.1);
    }
}
