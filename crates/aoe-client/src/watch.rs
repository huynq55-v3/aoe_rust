//! `--watch HOST:PORT --env N`: plays the trainer's games (`aoe_core::Replay`, fetched from
//! the stream server's `GET /replay/<env>`) in the game view. The client only watches:
//! the world is rebuilt from the replay's config and stepped with the recorded commands.
//!
//! `--replay PATH`: plays replay files instead (one file, or every `.json` of a folder, e.g.
//! what `eval_fight --lesson ... --replays DIR` wrote), one after the other, round and round;
//! `N` skips to the next.

use aoe_core::Replay;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct WatchCfg {
    pub addr: String,
    pub env: usize,
    /// `--replay`: files to play instead of asking the trainer.
    pub files: Vec<std::path::PathBuf>,
}

/// The replays in `files` (unreadable ones left out, with a line on stderr).
pub fn load_files(files: &[std::path::PathBuf]) -> Vec<Replay> {
    files
        .iter()
        .filter_map(|f| match std::fs::read_to_string(f).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str::<Replay>(&t).map_err(|e| e.to_string())) {
            Ok(r) => Some(r),
            Err(e) => {
                eprintln!("{}: {e}", f.display());
                None
            }
        })
        .collect()
}

/// Latest replay fetched, shared with the poller thread.
pub type Latest = Arc<Mutex<Option<Replay>>>;

/// Polls the trainer every 2 s; keeps the newest finished game.
pub fn start_poller(cfg: &WatchCfg) -> Latest {
    let latest: Latest = Arc::new(Mutex::new(None));
    let (addr, env, out) = (cfg.addr.clone(), cfg.env, Arc::clone(&latest));
    std::thread::spawn(move || {
        let mut have: Option<u64> = None;
        loop {
            if let Some(r) = fetch(&addr, env)
                && have != Some(r.game_id)
            {
                have = Some(r.game_id);
                *out.lock().unwrap() = Some(r);
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
    latest
}

fn fetch(addr: &str, env: usize) -> Option<Replay> {
    let mut s = TcpStream::connect(addr).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(10))).ok()?;
    write!(s, "GET /replay/{env} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n").ok()?;
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).ok()?;
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&buf[..split]).ok()?;
    if !head.starts_with("HTTP/1.1 200") {
        return None;
    }
    serde_json::from_slice(&buf[split + 4..]).ok()
}

/// The replay being played.
pub struct Watching {
    pub rep: Replay,
    pub next: usize,
    pub diverged: Option<u64>,
    /// Seconds since it finished (the next game loads a little after).
    pub done_for: f32,
}

#[cfg(test)]
mod tests {
    /// `REPLAY_FILE=path cargo test -p aoe-client -- --ignored replay_file`: plays a fetched
    /// replay with the client's own asset loading and checks every digest.
    #[test]
    #[ignore]
    fn replay_file_plays_without_diverging() {
        let path = std::env::var("REPLAY_FILE").expect("REPLAY_FILE");
        let rep: aoe_core::Replay = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let root = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("AOE1");
        let assets = aoe_assets::AoeAssets::load_from_dir(&root).unwrap();
        let mut w = aoe_core::World::new(rep.config.clone(), Some(&assets.dat));
        if let Some(s) = &rep.setup {
            w.apply_setup(s);
        }
        let mut next = 0;
        while w.tick < rep.ticks {
            rep.step(&mut w, &mut next).unwrap_or_else(|t| panic!("diverged at tick {t}"));
        }
        eprintln!("game {}: {} ticks, {} commands, {} digests OK ({})", rep.game_id, rep.ticks, rep.cmds.len(), rep.digests.len(), rep.note);
    }
}

