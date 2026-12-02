//! The game score (`RGE_Victory_Conditions` point entries): what the achievements screen
//! sums per category and the timeline draws over time. The entries are the ones
//! `TRIBE_World::new_game` registers for a standard game (`tworld.cpp:876-900`); each is
//! re-evaluated once a second from the player's attributes, by the rule its `command` names
//! (`victory.cpp:1206-1339`).

use crate::fog::FogState;
use crate::types::{PlayerId, UnitKind};
use crate::world::World;
use serde::{Deserialize, Serialize};

/// Score categories (the entry's `group`).
pub const MILITARY: u8 = 0;
pub const ECONOMY: u8 = 1;
pub const RELIGION: u8 = 2;
pub const TECHNOLOGY: u8 = 3;
/// Survival and wonders (group 4).
pub const SURVIVAL: u8 = 4;

// Player attributes the entries read (`PLAYER_ATTRIBUTE_*`).
const AGE: usize = 6;
const ARTIFACTS: usize = 7;
const RUINS: usize = 14;
const KILLS: usize = 20;
const TECHNOLOGY_COUNT: usize = 21;
const PERCENT_EXPLORED: usize = 22;
const CIVILIAN_POPULATION: usize = 37;
const MILITARY_POPULATION: usize = 40;
const CONVERSIONS: usize = 41;
const WONDERS: usize = 42;
const RAZINGS: usize = 43;
const KILLS_MINUS_LOSSES: usize = 44;
const SURVIVAL_ATTR: usize = 45;
const GOLD_EARNED: usize = 49;
const TEMPLES: usize = 52;
const TRIBUTE_SENT: usize = 53;
const ALL_RUINS: usize = 54;
const ALL_ARTIFACTS: usize = 55;
const N_ATTR: usize = 56;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Rule {
    /// `handle_points_attribute_amount`: `points × ⌊attribute / count⌋`.
    Amount,
    /// `handle_points_attribute_first`: `points` to the first to reach `count`, for good;
    /// nothing, for good, if another player got there first.
    First,
    /// `handle_points_highest_attribute`: `points` while strictly the highest (a tie keeps
    /// what the entry had), at least `count`.
    Highest,
    /// `handle_points_high_attribute_once`: `points` while this player's peak is at least
    /// the highest value any other player has had.
    HighOnce,
    /// `handle_points_high_attribute_amount`: `points × ⌊peak / count⌋`.
    HighAmount,
}

struct Entry {
    group: u8,
    id: u8,
    attr: usize,
    rule: Rule,
    count: i64,
    points: i32,
}

const fn e(group: u8, id: u8, attr: usize, rule: Rule, count: i64, points: i32) -> Entry {
    Entry { group, id, attr, rule, count, points }
}

/// `TRIBE_World::new_game`, in registration order. Entry 8 is only added without full
/// visibility.
const ENTRIES: [Entry; 23] = [
    e(MILITARY, 0, KILLS, Rule::Amount, 2, 1),
    e(MILITARY, 1, RAZINGS, Rule::Amount, 1, 1),
    e(MILITARY, 2, KILLS_MINUS_LOSSES, Rule::Amount, 1, 1),
    e(MILITARY, 3, MILITARY_POPULATION, Rule::HighOnce, 1, 25),
    e(ECONOMY, 4, GOLD_EARNED, Rule::Amount, 100, 1),
    e(ECONOMY, 9, TRIBUTE_SENT, Rule::Amount, 60, 1),
    e(ECONOMY, 5, CIVILIAN_POPULATION, Rule::HighAmount, 1, 1),
    e(ECONOMY, 6, CIVILIAN_POPULATION, Rule::HighOnce, 1, 25),
    e(ECONOMY, 7, PERCENT_EXPLORED, Rule::Amount, 3, 1),
    e(ECONOMY, 8, PERCENT_EXPLORED, Rule::Highest, 1, 25),
    e(RELIGION, 10, CONVERSIONS, Rule::Amount, 1, 2),
    e(RELIGION, 11, CONVERSIONS, Rule::Highest, 1, 25),
    e(RELIGION, 12, RUINS, Rule::Amount, 1, 10),
    e(RELIGION, 13, ARTIFACTS, Rule::Amount, 1, 10),
    e(RELIGION, 14, TEMPLES, Rule::Amount, 1, 3),
    e(RELIGION, 16, ALL_ARTIFACTS, Rule::Amount, 1, 50),
    e(RELIGION, 15, ALL_RUINS, Rule::Amount, 1, 50),
    e(TECHNOLOGY, 17, TECHNOLOGY_COUNT, Rule::Amount, 1, 2),
    e(TECHNOLOGY, 18, TECHNOLOGY_COUNT, Rule::Highest, 1, 50),
    e(TECHNOLOGY, 19, AGE, Rule::First, 3, 25),
    e(TECHNOLOGY, 20, AGE, Rule::First, 4, 25),
    e(SURVIVAL, 22, SURVIVAL_ATTR, Rule::Amount, 1, 100),
    e(SURVIVAL, 23, WONDERS, Rule::Amount, 1, 100),
];

/// One entry's running state (`RGE_Victory_Point_Entry`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PointEntry {
    pub curr_points: i32,
    pub curr_attribute_amount: f32,
    /// `amount`: starts at the entry's count; `HighOnce` raises it to the others' best.
    pub amount: i64,
    /// 0 open, 1 lost for good, 2 won for good (`First`).
    pub state: u8,
}

/// A player's score entries (`victory_point_list`) and total (`tot_victory_points`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Score {
    pub entries: Vec<PointEntry>,
    pub total: i32,
}

impl Score {
    /// Points of one category (`get_victory_points_group`).
    pub fn group(&self, group: u8) -> i32 {
        ENTRIES.iter().zip(&self.entries).filter(|(d, _)| d.group == group).map(|(_, s)| s.curr_points).sum()
    }

    /// Points of the entry with `id` (`get_victory_points_id`).
    pub fn id(&self, id: u8) -> i32 {
        ENTRIES.iter().zip(&self.entries).find(|(d, _)| d.id == id).map_or(0, |(_, s)| s.curr_points)
    }
}

impl World {
    /// The attributes the score reads, for every player (Gaia included, all zero but age).
    fn score_attributes(&self) -> Vec<[f32; N_ATTR]> {
        let n = self.players.len();
        let mut a = vec![[0.0f32; N_ATTR]; n];
        let (held_art, held_ruin) = {
            let mut art = vec![0u32; n];
            let mut ruin = vec![0u32; n];
            for e in self.entities.iter().filter(|e| !e.is_dying() && (e.owner.0 as usize) < n) {
                match e.kind {
                    UnitKind::Artifact => art[e.owner.0 as usize] += 1,
                    UnitKind::Ruins => ruin[e.owner.0 as usize] += 1,
                    _ => {}
                }
            }
            (art, ruin)
        };
        for e in self.entities.iter().filter(|e| !e.is_dying() && !e.is_carcass && e.is_completed() && (e.owner.0 as usize) < n) {
            let o = e.owner.0 as usize;
            if o == 0 {
                continue;
            }
            if e.kind == UnitKind::Villager {
                a[o][CIVILIAN_POPULATION] += 1.0;
            } else if e.kind.is_military() && e.kind != UnitKind::Priest {
                a[o][MILITARY_POPULATION] += 1.0;
            } else if e.kind == UnitKind::Temple {
                a[o][TEMPLES] += 1.0;
            }
        }
        let (w, h) = (self.map.width as i32, self.map.height as i32);
        for (pi, attr) in a.iter_mut().enumerate().skip(1) {
            let p = &self.players[pi];
            let pid = PlayerId(pi as u8);
            // `PLAYER_ATTRIBUTE_CURRENT_AGE`: 1 in the Stone Age … 4 in the Iron Age.
            attr[AGE] = p.age as u8 as f32 + 1.0;
            attr[ARTIFACTS] = held_art[pi] as f32;
            attr[RUINS] = held_ruin[pi] as f32;
            attr[ALL_ARTIFACTS] = (self.artifact_count > 0 && held_art[pi] >= self.artifact_count) as u8 as f32;
            attr[ALL_RUINS] = (self.ruin_count > 0 && held_ruin[pi] >= self.ruin_count) as u8 as f32;
            let s = &p.stats;
            attr[KILLS] = (s.units_killed + s.buildings_destroyed) as f32;
            attr[RAZINGS] = s.buildings_destroyed as f32;
            // `TRIBE_Player::update`: kills − (units ever owned − units now), at least 0.
            attr[KILLS_MINUS_LOSSES] = (attr[KILLS] - s.units_lost as f32).max(0.0);
            attr[CONVERSIONS] = s.converted as f32;
            attr[GOLD_EARNED] = s.gathered.gold;
            let t = s.tribute_sent;
            attr[TRIBUTE_SENT] = t.food + t.wood + t.gold + t.stone;
            attr[SURVIVAL_ATTR] = (!p.defeated) as u8 as f32;
            // Techs done: the DAT's own counter when it keeps one, else the techs researched.
            attr[TECHNOLOGY_COUNT] = match self.tech.get(pi) {
                Some(t) if self.has_tech_tree() && t.attribute(TECHNOLOGY_COUNT) > 0.0 => t.attribute(TECHNOLOGY_COUNT),
                Some(t) => t.tech_state.iter().zip(self.techs()).filter(|&(&st, d)| st == crate::tech::tech_state::DONE && d.research_time > 0).count() as f32,
                None => 0.0,
            };
            attr[PERCENT_EXPLORED] = if self.config.reveal_mode == crate::config::RevealMode::AllVisible {
                100.0
            } else {
                let mut seen = 0usize;
                for y in 0..h {
                    for x in 0..w {
                        if self.fog.state_at(pid, x, y) != FogState::Unexplored {
                            seen += 1;
                        }
                    }
                }
                seen as f32 * 100.0 / (w * h).max(1) as f32
            };
        }
        a
    }

    /// Re-evaluates every player's score entries (`handle_point_condition` for each).
    pub(crate) fn update_scores(&mut self) {
        let attrs = self.score_attributes();
        let full_vis = self.config.reveal_mode == crate::config::RevealMode::AllVisible;
        let n = self.players.len();
        for pi in 1..n {
            let mut sc = std::mem::take(&mut self.players[pi].score);
            if sc.entries.len() != ENTRIES.len() {
                sc.entries = ENTRIES.iter().map(|d| PointEntry { amount: d.count, ..Default::default() }).collect();
            }
            for (d, s) in ENTRIES.iter().zip(sc.entries.iter_mut()) {
                if d.id == 8 && full_vis {
                    continue;
                }
                let mine = attrs[pi][d.attr];
                let new = match d.rule {
                    Rule::Amount => {
                        if s.state != 0 {
                            continue;
                        }
                        let amount = mine as i64;
                        s.curr_attribute_amount = amount as f32;
                        (d.points as i64 * (amount / d.count).max(0)) as i32
                    }
                    Rule::First => {
                        if s.state != 0 {
                            continue;
                        }
                        let amount = mine as i64;
                        s.curr_attribute_amount = amount as f32;
                        if amount < d.count {
                            continue;
                        }
                        // Gaia (player 0) is part of the loop, as in the original.
                        if (0..n).any(|o| o != pi && attrs[o][d.attr] >= d.count as f32) {
                            s.state = 1;
                            continue;
                        }
                        s.state = 2;
                        d.points
                    }
                    Rule::Highest => {
                        let amount = mine as i64;
                        let cur = amount as f32;
                        s.curr_attribute_amount = cur;
                        let mut pts = d.points;
                        if amount < d.count {
                            pts = 0;
                        } else {
                            for o in 1..n {
                                if o == pi {
                                    continue;
                                }
                                if attrs[o][d.attr] > cur {
                                    pts = 0;
                                    break;
                                }
                                if attrs[o][d.attr] == cur {
                                    pts = s.curr_points;
                                }
                            }
                        }
                        pts
                    }
                    Rule::HighOnce => {
                        let amount = mine as i64;
                        if s.curr_attribute_amount < amount as f32 {
                            s.curr_attribute_amount = amount as f32;
                        }
                        for o in 1..n {
                            if o != pi && s.amount as f32 <= attrs[o][d.attr] {
                                s.amount = attrs[o][d.attr] as i64;
                            }
                        }
                        if s.curr_attribute_amount >= s.amount as f32 {
                            d.points
                        } else if amount == s.amount {
                            s.curr_points
                        } else {
                            0
                        }
                    }
                    Rule::HighAmount => {
                        let amount = mine as i64;
                        if s.curr_attribute_amount < amount as f32 {
                            s.curr_attribute_amount = amount as f32;
                        }
                        ((s.curr_attribute_amount / d.count as f32) as i64 * d.points as i64) as i32
                    }
                };
                if new != s.curr_points {
                    sc.total += new - s.curr_points;
                    s.curr_points = new;
                }
            }
            self.players[pi].score = sc;
        }
    }

    /// `pid`'s score total (`get_victory_points`).
    pub fn score(&self, pid: PlayerId) -> i32 {
        self.player(pid).score.total
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::GameConfig;
    use crate::MapSize;

    #[test]
    fn a_new_game_scores_survival_and_its_first_villagers() {
        let mut cfg = GameConfig::default();
        cfg.map_size = MapSize::Tiny;
        let mut w = World::new(cfg, None);
        for _ in 0..40 {
            w.step(&[]);
        }
        let p1 = &w.player(PlayerId(1)).score;
        assert_eq!(p1.group(SURVIVAL), 100);
        let vils = w.entities.iter().filter(|e| e.owner == PlayerId(1) && e.kind == UnitKind::Villager).count() as i32;
        // Peak villagers, plus 25 for the most villagers (all start equal: everyone has it).
        assert_eq!(p1.id(5), vils);
        assert_eq!(p1.id(6), 25);
        assert_eq!(p1.total, p1.entries.iter().map(|e| e.curr_points).sum::<i32>());
    }
}
