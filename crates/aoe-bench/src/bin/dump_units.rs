//! Dumps every unit, villager and animal master object from `empires.dat` to Markdown.
//!
//!   cargo run --release --bin dump_units -- [path/to/empires.dat] [out.md]

use aoe_assets::{DatFile, DatTask, DatUnit};
use std::collections::BTreeMap;
use std::fmt::Write;

fn class_name(c: i16) -> &'static str {
    match c {
        0 => "Archer",
        1 => "Artifact",
        2 => "TradeBoat",
        3 => "Building",
        4 => "Civilian",
        5 => "Fish",
        6 => "Infantry",
        7 => "Forage",
        8 => "StoneSource",
        9 => "HuntedAnimal",
        10 => "Predator",
        11 => "Misc(11)",
        12 => "Cavalry",
        13 => "SiegeWeapon",
        14 => "Terrain",
        15 => "Tree",
        16 => "TreeStump",
        18 => "Priest",
        20 => "TransportBoat",
        21 => "FishingBoat",
        22 => "WarBoat",
        23 => "ChariotArcher",
        24 => "WarElephant",
        25 => "Hero",
        26 => "ElephantArcher",
        27 => "Wall",
        28 => "Phalanx",
        29 => "TrainedLion",
        30 => "Flag",
        32 => "GoldSource",
        34 => "Cliff",
        35 => "Chariot",
        36 => "HorseArcher",
        37 => "Doppleganger",
        39 => "Slinger",
        _ => "?",
    }
}

fn attr_name(a: i16) -> String {
    match a {
        -1 => "-".into(),
        0 => "Food".into(),
        1 => "Wood".into(),
        2 => "Stone".into(),
        3 => "Gold".into(),
        4 => "PopHeadroom".into(),
        11 => "Population".into(),
        32 => "PopLimit".into(),
        15 => "Food(thịt, attr15)".into(),
        16 => "Food(hái/ruộng, attr16)".into(),
        17 => "Food(cá, attr17)".into(),
        34 => "Faith".into(),
        _ => format!("attr{a}"),
    }
}

fn action_name(a: i16) -> String {
    match a {
        1 => "Move".into(),
        3 => "Enter".into(),
        4 => "Explore".into(),
        5 => "Gather".into(),
        7 => "Graze".into(),
        8 => "Missile".into(),
        9 => "Attack".into(),
        10 => "Bird".into(),
        12 => "Transport".into(),
        20 => "RunAway".into(),
        21 => "Make".into(),
        101 => "Build".into(),
        102 => "MakeObject".into(),
        103 => "MakeTech".into(),
        104 => "Convert".into(),
        105 => "Heal".into(),
        106 => "Repair".into(),
        107 => "Artifact".into(),
        108 => "DiscoveryArtifact".into(),
        109 => "Explore(109)".into(),
        110 => "Hunt".into(),
        111 => "Trade".into(),
        120 => "Wonder".into(),
        _ => format!("action{a}"),
    }
}

fn pairs(v: &[(i16, i16)]) -> String {
    if v.is_empty() {
        return "-".into();
    }
    v.iter().map(|(t, a)| format!("{t}:{a}")).collect::<Vec<_>>().join(" ")
}

fn cost(u: &DatUnit) -> String {
    let c: Vec<String> = u
        .costs
        .iter()
        .filter(|c| c.resource_type >= 0 && c.amount != 0)
        .map(|c| format!("{} {}", c.amount, attr_name(c.resource_type)))
        .collect();
    if c.is_empty() { "-".into() } else { c.join(", ") }
}

fn walk_mult(dat: &DatFile, u: &DatUnit) -> f32 {
    dat.graphics.get(&(u.walking_graphic as u16)).map_or(1.0, |g| {
        if g.speed_mult > 0.0 { g.speed_mult } else { 1.0 }
    })
}

fn task_line(t: &DatTask) -> String {
    format!(
        "| {} | {} | {} | {} | {} / {} / {} / {} | {} | {} | {} | {} |",
        action_name(t.action_type),
        if t.class_id >= 0 { format!("{} ({})", class_name(t.class_id), t.class_id) } else { "-".into() },
        t.unit_id,
        t.terrain_id,
        attr_name(t.attribute_types[0]),
        attr_name(t.attribute_types[1]),
        attr_name(t.attribute_types[2]),
        attr_name(t.attribute_types[3]),
        t.work_val1,
        t.work_val2,
        t.work_range,
        t.is_default,
    )
}

/// Fields compared across civilisations.
fn signature(u: &DatUnit) -> String {
    format!(
        "hp={} los={} speed={} coll={:?} range={} reload={} atk={} arm={} base_armor={} cost={} train={} work_rate={} search={} cap={} tasks={:?}",
        u.hp,
        u.los,
        u.speed,
        u.collision_size,
        u.max_range,
        u.reload_time,
        pairs(&u.attacks),
        pairs(&u.armors),
        u.combat_ext.base_armor,
        cost(u),
        u.train_time,
        u.moving_ext.work_rate,
        u.moving_ext.search_radius,
        u.resource_capacity,
        u.tasks.iter().map(|t| (t.action_type, t.class_id, t.unit_id, t.work_val1, t.work_range)).collect::<Vec<_>>()
    )
}

fn main() {
    let mut args = std::env::args().skip(1);
    let dat_path = args.next().unwrap_or_else(|| {
        format!("{}/AOE1/data2/empires.dat", std::env::var("HOME").unwrap_or_default())
    });
    let out_path = args.next().unwrap_or_else(|| "docs/UNIT_METADATA.md".into());
    let dat = DatFile::load_file(std::path::Path::new(&dat_path)).expect("load empires.dat");
    let base = dat.civs.get(1).expect("civ 1");

    let is_creature = |u: &DatUnit| matches!(u.unit_type, 40 | 50 | 70);
    let mut units: Vec<&DatUnit> = base.units.values().filter(|u| is_creature(u)).collect();
    units.sort_by_key(|u| u.id);
    // Gaia-only creatures (animals placed for Gaia) that civ 1 might not carry.
    if let Some(gaia) = dat.civs.first() {
        for u in gaia.units.values().filter(|u| is_creature(u)) {
            if !base.units.contains_key(&u.id) {
                units.push(u);
            }
        }
        units.sort_by_key(|u| u.id);
    }
    let lookup = |id: i16| base.units.get(&id).or_else(|| dat.civs[0].units.get(&id));

    let mut o = String::new();
    writeln!(o, "# Metadata unit AoE1 (Rise of Rome) từ `empires.dat`\n").unwrap();
    writeln!(o, "Sinh tự động bởi `cargo run --release --bin dump_units` từ `{dat_path}` (version `{}`).", dat.version).unwrap();
    writeln!(o, "Tên trường theo decomp (`m_s_obj.cpp`, `m_mo_obj.cpp`, `m_ac_obj.cpp`, `m_co_obj.cpp`, `m_mi_obj.cpp`, `tm_co_ob.cpp`, `task.cpp`).\n").unwrap();
    writeln!(o, "## Cách đọc\n").unwrap();
    writeln!(o, "- Số liệu lấy từ bảng unit của civ 1 ({}). Unit chỉ có ở Gaia (civ 0) được bổ sung từ bảng Gaia.", base.name).unwrap();
    writeln!(o, "- **Khác biệt giữa các civ không nằm trong bảng unit**: ở cuối file có so sánh, các bảng unit của mọi civ giống nhau. Bonus civ (tốc độ, tốc độ khai thác, HP, tầm nhìn...) được áp lúc bắt đầu game bằng effect của civ (`tworld.cpp` `effects->do_effect(tribe_effect)`), nằm ở phần tech/effect của DAT mà parser chưa đọc.").unwrap();
    writeln!(o, "- `speed`: ô/giây của master. Tốc độ thực khi đi = `speed × speed_mult` của sprite đi bộ (`RGE_Moving_Object::maximumSpeed`), rồi nhân hệ số địa hình/dốc.").unwrap();
    writeln!(o, "- `los`: tầm nhìn; game dùng `(int)los` và bảng hình dạng LOS (`visible.cpp`).").unwrap();
    writeln!(o, "- `coll`: `radius_x × radius_y × radius_z` (nửa kích thước hộp va chạm). `radius_z > 0` thì unit chiếm obstruction map.").unwrap();
    writeln!(o, "- `atk`/`arm`: cặp `class:value`. Class 3 = pierce, 4 = melee (`TRIBE_Combat_Object::get_pierce_armor/get_armor`). Armor class không có trong danh sách dùng `base_armor`.").unwrap();
    writeln!(o, "- `reload`: `speed_of_attack` (giây). `hit%`: `base_hit_chance`. `fire@`: `fire_missile_at_frame`.").unwrap();
    writeln!(o, "- Task `Gather`: tốc độ = `work_val1 × work_rate` đơn vị/giây (`act_gath.cpp` state 7), nhân modifier attribute thứ 2 nếu có; `work_range` là tầm làm việc.\n").unwrap();

    let groups: [(&str, fn(&DatUnit) -> bool); 4] = [
        ("Dân (Civilian, class 4)", |u| u.class == 4),
        ("Thú vật (class 9, 10)", |u| matches!(u.class, 9 | 10)),
        ("Quân và các unit khác", |u| !matches!(u.class, 4 | 9 | 10)),
        ("", |_| false),
    ];
    for (title, pred) in groups.iter().filter(|g| !g.0.is_empty()) {
        writeln!(o, "## {title}\n").unwrap();
        writeln!(o, "| id | tên | type | class | avail | hp | speed | ×walk | los | coll | atk | arm | base | range (min) | reload | hit% | missile | fire@ | blast | work_rate | search | carry | decay | cost | train s | từ | turn | terrain |").unwrap();
        writeln!(o, "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|").unwrap();
        for u in units.iter().filter(|u| pred(u)) {
            let c = &u.combat_ext;
            let m = &u.moving_ext;
            writeln!(
                o,
                "| {} | {} | {} | {} ({}) | {} | {} | {} | {} | {} | {}×{}×{} | {} | {} | {} | {} ({}) | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                u.id, u.name, u.unit_type, class_name(u.class), u.class, u.static_ext.available, u.hp, u.speed,
                walk_mult(&dat, u), u.los, u.collision_size.0, u.collision_size.1, u.static_ext.radius_z,
                pairs(&u.attacks), pairs(&u.armors), c.base_armor, u.max_range, c.minimum_weapon_range,
                u.reload_time, c.base_hit_chance, c.missile_id, c.fire_missile_at_frame, c.area_effect_range,
                m.work_rate, m.search_radius, u.resource_capacity, u.resource_decay, cost(u), u.train_time,
                u.train_location, m.turn_speed, u.static_ext.terrain,
            ).unwrap();
        }
        writeln!(o).unwrap();
    }

    writeln!(o, "## Task của từng unit\n").unwrap();
    writeln!(o, "Cột `unit` là master **mục tiêu** cụ thể của task (vd 102 = mỏ đá), `-1` thì task áp theo class. Villager chuyển sang master tương ứng (Forager, Lumberjack...) khi nhận task. Attribute: đọc / modifier / trả về / phụ.\n").unwrap();
    for u in &units {
        if u.tasks.is_empty() {
            continue;
        }
        let m = &u.moving_ext;
        writeln!(o, "### {} ({}) — work_rate {}, drop_site {} / {}, default_task {}\n", u.name, u.id, m.work_rate, m.drop_site, m.backup_drop_site, m.default_task).unwrap();
        writeln!(o, "| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |").unwrap();
        writeln!(o, "|---|---|---|---|---|---|---|---|---|").unwrap();
        for t in &u.tasks {
            writeln!(o, "{}", task_line(t)).unwrap();
        }
        let gathers: Vec<String> = u
            .tasks
            .iter()
            .filter(|t| matches!(t.action_type, 5 | 110) && t.attribute_types[0] >= 0)
            .map(|t| {
                let target = if t.unit_id >= 0 {
                    lookup(t.unit_id).map_or(format!("unit {}", t.unit_id), |w| format!("{} ({})", w.name, w.id))
                } else {
                    format!("class {}", class_name(t.class_id))
                };
                format!("{} {:.3}/s từ {}", attr_name(t.attribute_types[0]), t.work_val1 * m.work_rate, target)
            })
            .collect();
        if !gathers.is_empty() {
            writeln!(o, "\nTốc độ khai thác cơ bản (work_val1 × work_rate, chưa có tech/civ bonus): {}", gathers.join("; ")).unwrap();
        }
        writeln!(o).unwrap();
    }

    // Missiles used by the units above.
    let mut missiles: BTreeMap<i16, &DatUnit> = BTreeMap::new();
    for u in &units {
        if u.combat_ext.missile_id >= 0
            && let Some(mu) = lookup(u.combat_ext.missile_id)
        {
            missiles.insert(mu.id, mu);
        }
    }
    writeln!(o, "## Missile\n").unwrap();
    writeln!(o, "| id | tên | speed | coll | atk | range | blast | missile_type | targetting | hit_info | die_info | ballistics |").unwrap();
    writeln!(o, "|---|---|---|---|---|---|---|---|---|---|---|---|").unwrap();
    for mu in missiles.values() {
        let me = mu.missile_ext.clone().unwrap_or_default();
        writeln!(
            o,
            "| {} | {} | {} | {}×{}×{} | {} | {} | {} | {} | {} | {} | {} | {} |",
            mu.id, mu.name, mu.speed, mu.collision_size.0, mu.collision_size.1, mu.static_ext.radius_z,
            pairs(&mu.attacks), mu.max_range, mu.combat_ext.area_effect_range, me.missile_type,
            me.targetting_type, me.missile_hit_info, me.missile_die_info, me.ballistics_ratio
        )
        .unwrap();
    }
    writeln!(o).unwrap();

    // Death objects (carcasses with food etc.).
    writeln!(o, "## Object sinh ra khi chết (xác, ...)\n").unwrap();
    writeln!(o, "| unit | → id | tên | tài nguyên giữ | thối (attribute_rot)/s |").unwrap();
    writeln!(o, "|---|---|---|---|---|").unwrap();
    for u in &units {
        let d = u.static_ext.death_spawn_obj_id;
        if d < 0 {
            continue;
        }
        if let Some(du) = lookup(d) {
            let held: Vec<String> = du
                .resource_storages
                .iter()
                .filter(|r| r.resource_type >= 0 && r.amount != 0.0)
                .map(|r| format!("{} {}", r.amount, attr_name(r.resource_type)))
                .collect();
            writeln!(o, "| {} ({}) | {} | {} | {} | {} |", u.name, u.id, du.id, du.name, if held.is_empty() { "-".into() } else { held.join(", ") }, du.resource_decay).unwrap();
        }
    }
    writeln!(o).unwrap();

    // Per-civ comparison.
    writeln!(o, "## So sánh giữa các civ\n").unwrap();
    let mut diffs = 0;
    for civ in dat.civs.iter().skip(2) {
        for u in &units {
            let Some(cu) = civ.units.get(&u.id) else { continue };
            if signature(cu) != signature(u) {
                diffs += 1;
                writeln!(o, "- {} ({}): {} khác civ 1\n  - civ 1: `{}`\n  - {}: `{}`", u.name, u.id, civ.name, signature(u), civ.name, signature(cu)).unwrap();
            }
        }
    }
    if diffs == 0 {
        writeln!(
            o,
            "Bảng unit của {} civ ({}) **giống hệt nhau** ở mọi trường so sánh (hp, los, speed, va chạm, tầm, reload, attack, armor, cost, train time, work_rate, search_radius, sức chở, task). Mọi khác biệt giữa civ đến từ effect.",
            dat.civs.len() - 1,
            dat.civs.iter().skip(1).map(|c| c.name.as_str()).collect::<Vec<_>>().join(", ")
        )
        .unwrap();
    }

    std::fs::write(&out_path, o).expect("write output");
    println!("wrote {out_path}: {} units, {} missiles", units.len(), missiles.len());
}
