//! `--play PATH`: a person plays lessons as demonstrations for the policy to learn from by
//! imitation. PATH is a start (a replay with no command, from `demo_starts` in `aoe-rl`) or a
//! folder of them; each is played as P1 from its map and setup, with no AI on the other side
//! (but in the full game), and saved with the orders given to `--out DIR` (default
//! `demos/played`) under the same name once its time is up, or on F9. Starts already saved
//! there are skipped, so the playing can stop and go on later.

use aoe_core::Replay;
use std::path::PathBuf;

pub struct PlayCfg {
    pub files: Vec<PathBuf>,
    pub out: PathBuf,
}

/// The game being played: its start and what is recorded of it.
pub struct Current {
    pub name: String,
    pub start: Replay,
    pub rec: Replay,
}

pub struct Play {
    pub files: Vec<PathBuf>,
    pub out: PathBuf,
    /// Index into `files` of the start playing (or to look at next).
    pub pos: usize,
    pub cur: Option<Current>,
    pub saved: usize,
    pub done: bool,
}

impl Play {
    pub fn new(cfg: PlayCfg) -> Self {
        Play { files: cfg.files, out: cfg.out, pos: 0, cur: None, saved: 0, done: false }
    }

    /// Where a start's game is saved.
    pub fn out_path(&self, name: &str) -> PathBuf {
        self.out.join(name)
    }

    /// The next start not saved yet (from `pos` on), read.
    pub fn next_start(&mut self) -> Option<Current> {
        while self.pos < self.files.len() {
            let f = self.files[self.pos].clone();
            let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if self.out_path(&name).exists() {
                self.pos += 1;
                continue;
            }
            match std::fs::read_to_string(&f).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str::<Replay>(&t).map_err(|e| e.to_string())) {
                Ok(start) => {
                    let mut rec = Replay::new(0, start.config.clone());
                    rec.setup = start.setup.clone();
                    rec.lesson = start.lesson.clone();
                    rec.note = start.note.clone();
                    return Some(Current { name, start, rec });
                }
                Err(e) => {
                    eprintln!("{}: {e}", f.display());
                    self.pos += 1;
                }
            }
        }
        None
    }

    /// Saves the game being played and moves on.
    pub fn save(&mut self) {
        if let Some(c) = self.cur.take() {
            let _ = std::fs::create_dir_all(&self.out);
            let path = self.out_path(&c.name);
            match std::fs::write(&path, serde_json::to_string(&c.rec).unwrap()) {
                Ok(()) => {
                    self.saved += 1;
                    println!("đã lưu {}", path.display());
                }
                Err(e) => eprintln!("{}: {e}", path.display()),
            }
        }
        self.pos += 1;
    }

    /// Leaves the game being played unsaved and moves on.
    pub fn skip(&mut self) {
        self.cur = None;
        self.pos += 1;
    }

    /// How many starts are left to play (the current one included).
    pub fn left(&self) -> usize {
        self.files[self.pos.min(self.files.len())..]
            .iter()
            .filter(|f| f.file_name().is_some_and(|n| !self.out_path(&n.to_string_lossy()).exists()))
            .count()
    }
}
