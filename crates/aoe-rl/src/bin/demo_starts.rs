//! Writes the starts of lessons for a person to play in the game client as demonstrations
//! (`aoe-client --play DIR`), which `train_fight --demos` then learns from by imitation.
//!
//!   cargo run --release -p aoe-rl --bin demo_starts -- [--n 5] [--out demos/starts] [--lessons all|herd,hunt]
//!
//! Each file is a replay with no command yet: the map (config), the lesson's edits to it
//! (setup), the lesson, its rules (note) and its length (ticks; the full game: 20 minutes).

use aoe_core::Replay;
use aoe_rl::envs::fight::start;
use aoe_rl::envs::lessons::{LESSONS, Lesson};
use aoe_rl::rng::Rng;

fn arg<T: std::str::FromStr>(args: &[String], name: &str, def: T) -> T {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(def)
}

/// The full game's demonstration: at most this long (the player saves earlier with F9).
const FULL_TICKS: u64 = 20 * 60 * 30;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: u64 = arg(&args, "--n", 5);
    let out: std::path::PathBuf = arg(&args, "--out", "demos/starts".to_string()).into();
    let which: String = arg(&args, "--lessons", "all".to_string());
    let lessons: Vec<Lesson> = if which == "all" {
        LESSONS.to_vec()
    } else {
        which.split(',').map(|l| Lesson::parse(l.trim()).unwrap_or_else(|| panic!("--lessons: no lesson {l}"))).collect()
    };
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    let dat = path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap());
    if dat.is_none() {
        eprintln!("no DAT at {}: the client plays with its DAT, the starts would not match", path.display());
        std::process::exit(1);
    }
    std::fs::create_dir_all(&out).expect("--out: cannot create the folder");
    let mut made = 0;
    for lesson in lessons {
        for k in 0..n {
            // Maps the training does not use (it takes 1..=64 by default).
            let seed = 1000 + 37 * k + lesson.index() as u64;
            let base = start(seed, dat.as_ref());
            let mut w = base.clone();
            lesson.setup(&mut w, &mut Rng::new(seed.wrapping_mul(0x2545_F491_4F6C_DD1D)));
            let mut r = Replay::new(0, w.config.clone());
            r.setup = (lesson != Lesson::Full).then(|| w.setup_since(&base));
            r.lesson = lesson.tag().to_string();
            r.note = lesson.brief().to_string();
            r.ticks = if lesson == Lesson::Full { FULL_TICKS } else { lesson.ticks() };
            let file = out.join(format!("{}_{:02}.json", lesson.tag(), k + 1));
            std::fs::write(&file, serde_json::to_string(&r).unwrap()).expect("cannot write");
            made += 1;
        }
    }
    println!("{made} ván mẫu trong {}; chơi: cargo run --release -p aoe-client -- --play {}", out.display(), out.display());
}
