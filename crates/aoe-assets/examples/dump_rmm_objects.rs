//! Prints a DAT random map's object table (scale_flag: number of groups scales with area).
//!   cargo run --release -p aoe-assets --example dump_rmm_objects -- [map index, 7 = Hill Country]
fn main() {
    let idx: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(7);
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = aoe_assets::DatFile::load_file(&path).unwrap();
    let m = &dat.random_maps[idx];
    println!("map {idx} (map_id {}): {} objects", m.map_id, m.objects.len());
    for o in &m.objects {
        let name = dat.civs[0].units.get(&(o.obj_id as i16)).map_or("?".to_string(), |u| u.name.clone());
        println!(
            "  {:>4} {:<18} scale {} per_group {} (+-{}) groups {} player {} land {}",
            o.obj_id, name, o.scale_flag, o.object_number_per_group, o.object_number_variance, o.number_of_groups, o.player_id, o.land_id
        );
    }
}
