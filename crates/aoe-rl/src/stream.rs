//! Live training + replay HTTP/SSE server (pure `std`, zero extra dependencies).
//!
//! Serves an interactive dashboard on `http://127.0.0.1:<port>/` and pushes live
//! `status`, `meta`, `frame`, and `metrics` events over `GET /events`.

use crate::skills::P1;
use crate::skills::age::AgeUp;
use aoe_core::{Age, Entity, EntityState, FogState, UnitKind, World};
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

const INDEX_HTML: &str = include_str!("stream.html");
const MAX_METRICS: usize = 500;
const MAX_EVENTS: usize = 4096;
/// How many envs the live page shows (env ids `0..STREAM_ENVS`).
pub const STREAM_ENVS: usize = 8;

#[derive(Debug, Clone)]
pub struct DecisionInfo {
    pub t: u32,
    pub act: usize,
    pub cell: Option<(f32, f32)>,
    pub script: Option<usize>,
    pub val: f32,
    pub probs: Vec<f32>,
    pub mask: Vec<bool>,
}

#[derive(Default)]
struct State {
    seq: u64,
    phase: String,
    latest_status: String,
    /// Latest `meta` / `frame` event per env (catch-up for a new viewer).
    metas: Vec<String>,
    frames: Vec<String>,
    metrics_history: VecDeque<String>,
    events: VecDeque<(u64, String)>,
    /// Latest finished game per env as a `Replay` JSON (for `aoe-client --watch`).
    replays: Vec<String>,
    /// The game being played per env, as recorded so far (for `aoe-client --watch`, live).
    live: Vec<String>,
    /// Names of the two headline metrics (`score50`, `done50`) on the page, when not LênĐời2's.
    labels: Option<(String, String)>,
}

/// What a frame shows besides the world: a label per own unit, log lines, age-up times.
pub struct FrameInfo<'a> {
    pub job: &'a dyn Fn(&Entity) -> &'static str,
    pub log: &'a [String],
    pub tool: Option<u64>,
    pub clicked: Option<u64>,
}

pub struct StreamHub {
    port: u16,
    clients: AtomicUsize,
    state: Mutex<State>,
    cond: Condvar,
}

struct ClientGuard<'a>(&'a StreamHub);

impl Drop for ClientGuard<'_> {
    fn drop(&mut self) {
        self.0.clients.fetch_sub(1, Ordering::Relaxed);
    }
}

fn finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

fn finite64(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

fn kind_tag(k: UnitKind) -> Option<&'static str> {
    Some(match k {
        UnitKind::Gazelle => "gazelle",
        UnitKind::Elephant => "elephant",
        UnitKind::Lion => "lion",
        UnitKind::BerryBush => "bush",
        UnitKind::TownCenter => "tc",
        UnitKind::House => "house",
        UnitKind::Granary => "granary",
        UnitKind::StoragePit => "pit",
        UnitKind::Barracks => "barracks",
        _ => return None,
    })
}

impl StreamHub {
    pub fn start(port: u16) -> std::io::Result<Arc<Self>> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let actual_port = listener.local_addr()?.port();
        let hub = Arc::new(Self {
            port: actual_port,
            clients: AtomicUsize::new(0),
            state: Mutex::new(State::default()),
            cond: Condvar::new(),
        });
        let bg = Arc::clone(&hub);
        thread::spawn(move || {
            for conn in listener.incoming() {
                let Ok(stream) = conn else { continue };
                let c = Arc::clone(&bg);
                thread::spawn(move || c.handle_client(stream));
            }
        });
        Ok(hub)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn has_clients(&self) -> bool {
        self.clients.load(Ordering::Relaxed) > 0
    }

    fn emit_event(st: &mut State, sse: String) {
        st.seq += 1;
        let seq = st.seq;
        st.events.push_back((seq, sse));
        while st.events.len() > MAX_EVENTS {
            st.events.pop_front();
        }
    }

    pub fn push_status(&self, phase: &str, elapsed_s: f64, detail: &str) {
        let payload = format!(
            "event: status\ndata: {{\"phase\":\"{}\",\"elapsed_s\":{:.1},\"detail\":\"{}\"}}\n\n",
            json_escape(phase),
            finite64(elapsed_s),
            json_escape(detail)
        );
        let mut st = self.state.lock().unwrap();
        st.phase = phase.to_string();
        st.latest_status = payload.clone();
        Self::emit_event(&mut st, payload);
        self.cond.notify_all();
    }

    fn set_slot(v: &mut Vec<String>, env: usize, payload: String) {
        if v.len() <= env {
            v.resize(env + 1, String::new());
        }
        v[env] = payload;
    }

    pub fn push_meta(&self, env: usize, game_id: u64, seed: u64, target_vils: usize, base_s: Option<f32>, w: &World) {
        let (mw, mh) = (w.map.width, w.map.height);
        let mut grid = String::with_capacity(mw * mh);
        for y in 0..mh as i32 {
            for x in 0..mw as i32 {
                let water = w.map.terrain[y as usize * mw + x as usize].is_water();
                let tree = w.entities.iter().any(|e| e.kind == UnitKind::Tree && e.pos.x as i32 == x && e.pos.y as i32 == y);
                grid.push(if water { '~' } else if tree { 'T' } else if w.map.is_walkable(x, y) { '.' } else { '#' });
            }
        }
        let enemy: Vec<String> = w
            .entities
            .iter()
            .filter(|e| e.kind == UnitKind::TownCenter && e.owner != P1)
            .map(|e| format!("[{:.1},{:.1}]", e.pos.x, e.pos.y))
            .collect();
        let base_json = base_s.filter(|b| b.is_finite()).map_or("null".to_string(), |b| format!("{b:.1}"));
        let payload = format!(
            "event: meta\ndata: {{\"env\":{env},\"game_id\":{game_id},\"seed\":{seed},\"target_vils\":{target_vils},\"base\":{base_json},\"w\":{mw},\"h\":{mh},\"grid\":\"{grid}\",\"enemy\":[{}]}}\n\n",
            enemy.join(",")
        );
        let mut st = self.state.lock().unwrap();
        Self::set_slot(&mut st.metas, env, payload.clone());
        Self::set_slot(&mut st.frames, env, String::new());
        Self::emit_event(&mut st, payload);
        self.cond.notify_all();
    }

    /// Stores env `env`'s latest finished game for `GET /replay/<env>`.
    pub fn push_replay(&self, env: usize, rep: &aoe_core::Replay) {
        let Ok(json) = serde_json::to_string(rep) else { return };
        let mut st = self.state.lock().unwrap();
        Self::set_slot(&mut st.replays, env, json);
    }

    /// Stores env `env`'s game in progress (recorded so far) for `GET /live/<env>`.
    pub fn push_live(&self, env: usize, rep: &aoe_core::Replay) {
        let Ok(json) = serde_json::to_string(rep) else { return };
        let mut st = self.state.lock().unwrap();
        Self::set_slot(&mut st.live, env, json);
    }

    /// Names the page's two headline metrics (e.g. win / draw shares instead of LênĐời2's).
    pub fn set_labels(&self, score: &str, done: &str) {
        self.state.lock().unwrap().labels = Some((score.to_string(), done.to_string()));
    }

    /// One game-second frame of env `env` of LênĐời2 (`sk`'s jobs, log and age-up times).
    #[allow(clippy::too_many_arguments)]
    pub fn push_frame(
        &self,
        env: usize,
        game_id: u64,
        w: &World,
        sk: &AgeUp,
        log_from: usize,
        decision: Option<&DecisionInfo>,
        with_fog: bool,
    ) {
        if !self.has_clients() {
            return;
        }
        let job = |e: &Entity| sk.job_of(e.id);
        let info = FrameInfo { job: &job, log: sk.log.get(log_from..).unwrap_or(&[]), tool: sk.tool_at, clicked: sk.clicked_at };
        self.push_frame_with(env, game_id, w, &info, decision, with_fog);
    }

    /// One game-second frame of env `env` (P1's view; other players drawn as the enemy);
    /// `with_fog` sends the fog map (the page keeps the last one).
    pub fn push_frame_with(&self, env: usize, game_id: u64, w: &World, info: &FrameInfo, decision: Option<&DecisionInfo>, with_fog: bool) {
        if !self.has_clients() {
            return;
        }
        let (mw, mh) = (w.map.width as i32, w.map.height as i32);
        let mut fog = String::with_capacity(if with_fog { (mw * mh) as usize } else { 0 });
        for y in (0..mh).filter(|_| with_fog) {
            for x in 0..mw {
                let b = match w.view_state(P1, x, y) {
                    FogState::Unexplored => b'0',
                    FogState::Explored => b'1',
                    FogState::Visible => b'2',
                };
                fog.push(b as char);
            }
        }
        let mut idle_vils = 0usize;
        let (mut vils1, mut vils2) = (0usize, 0usize);
        // Side 0's units by job; the other side's villagers as "enemy", soldiers as "enemymil".
        let units: Vec<String> = w
            .entities
            .iter()
            .filter(|e| !e.owner.is_gaia() && e.kind.is_mobile() && !e.is_dying() && e.hp > 0.0)
            .map(|e| {
                let mine = e.owner == P1;
                let vil = e.kind == UnitKind::Villager;
                if mine && vil {
                    vils1 += 1;
                    if matches!(e.state, EntityState::Idle) {
                        idle_vils += 1;
                    }
                } else if vil {
                    vils2 += 1;
                }
                format!(
                    "[{:.2},{:.2},\"{}\",{:.0},{:.2},{}]",
                    e.pos.x,
                    e.pos.y,
                    if mine {
                        (info.job)(e)
                    } else if vil {
                        "enemy"
                    } else {
                        "enemymil"
                    },
                    e.carry_amount,
                    e.hp / e.max_hp.max(1.0),
                    e.id.0
                )
            })
            .collect();
        let things: Vec<String> = w
            .entities
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.is_dying() && (e.owner.is_gaia() || e.kind.is_building()))
            .filter(|(i, e)| !e.owner.is_gaia() || w.shown_to(P1, *i))
            .filter(|(_, e)| !(e.kind == UnitKind::BerryBush && e.resource_left <= 0.0))
            .filter_map(|(_, e)| {
                let k = kind_tag(e.kind)?;
                let k = if e.is_carcass {
                    "carcass"
                } else if !e.owner.is_gaia() && e.owner != P1 {
                    "enemy"
                } else {
                    k
                };
                Some(format!(
                    "[\"{k}\",{:.2},{:.2},{},{}]",
                    e.pos.x,
                    e.pos.y,
                    if e.is_completed() || !e.kind.is_building() { 1 } else { 0 },
                    e.id.0
                ))
            })
            .collect();
        let logs: Vec<String> = info
            .log
            .iter()
            .filter(|l| !l.contains('['))
            .map(|l| format!("\"{}\"", json_escape(l)))
            .collect();
        let act_json = match decision {
            Some(d) => {
                let script = d.script.map_or("null".to_string(), |s| s.to_string());
                let cell = d.cell.map_or("null".to_string(), |(x, y)| format!("[{:.1},{:.1}]", finite(x), finite(y)));
                let probs: Vec<String> = d.probs.iter().map(|&p| format!("{:.4}", finite(p))).collect();
                let mask: Vec<&str> = d.mask.iter().map(|&b| if b { "true" } else { "false" }).collect();
                format!(
                    "{{\"t\":{},\"pick\":{},\"cell\":{cell},\"script\":{script},\"val\":{:.4},\"probs\":[{}],\"mask\":[{}]}}",
                    d.t,
                    d.act,
                    finite(d.val),
                    probs.join(","),
                    mask.join(",")
                )
            }
            None => "null".to_string(),
        };
        let p = w.player(P1);
        let r = p.resources;
        let p2 = w.players.iter().find(|q| !q.id.is_gaia() && q.id != P1);
        let p2_json = p2.map_or("null".to_string(), |q| format!("[{:.0},{:.0},{vils2}]", q.resources.food, q.resources.wood));
        let age = if p.age == Age::Tool { 2 } else if p.researching_age.is_some() { 1 } else { 0 };
        let tool = info.tool.map_or("null".to_string(), |t| (t / 30).to_string());
        let clicked = info.clicked.map_or("null".to_string(), |t| (t / 30).to_string());
        let fog_json = if with_fog { format!("\"{fog}\"") } else { "null".to_string() };
        let payload = format!(
            "event: frame\ndata: {{\"env\":{env},\"game_id\":{game_id},\"t\":{},\"food\":{:.0},\"wood\":{:.0},\"pop\":{},\"cap\":{},\"age\":{age},\"tool\":{tool},\"clicked\":{clicked},\"vils_alive\":{vils1},\"p2\":{p2_json},\"idle\":{idle_vils},\"u\":[{}],\"o\":[{}],\"fog\":{fog_json},\"log\":[{}],\"act\":{act_json}}}\n\n",
            w.tick / 30,
            r.food,
            r.wood,
            p.pop,
            p.pop_cap,
            units.join(","),
            things.join(","),
            logs.join(",")
        );
        let mut st = self.state.lock().unwrap();
        // Keep a fog map for the catch-up frame: a frame without one keeps the slot's old fog.
        let keep = !with_fog && st.frames.get(env).is_some_and(|f| !f.is_empty());
        if !keep {
            Self::set_slot(&mut st.frames, env, payload.clone());
        }
        Self::emit_event(&mut st, payload);
        self.cond.notify_all();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn push_metrics(
        &self,
        upd: usize,
        samples: usize,
        secs: f64,
        episodes: usize,
        score50: f32,
        done50: f32,
        ent: f32,
        kl: f32,
        clip: f32,
        ev: f32,
        value_only: bool,
    ) {
        let mut st = self.state.lock().unwrap();
        let labels = st.labels.as_ref().map_or("null".to_string(), |(a, b)| format!("[\"{}\",\"{}\"]", json_escape(a), json_escape(b)));
        let payload = format!(
            "event: metrics\ndata: {{\"labels\":{labels},\"upd\":{upd},\"samples\":{samples},\"secs\":{:.1},\"episodes\":{episodes},\"score50\":{:.4},\"done50\":{:.4},\"ent\":{:.4},\"kl\":{:.5},\"clip\":{:.4},\"ev\":{:.4},\"value_only\":{value_only}}}\n\n",
            finite64(secs),
            finite(score50),
            finite(done50),
            finite(ent),
            finite(kl),
            finite(clip),
            finite(ev)
        );
        st.metrics_history.push_back(payload.clone());
        while st.metrics_history.len() > MAX_METRICS {
            st.metrics_history.pop_front();
        }
        Self::emit_event(&mut st, payload);
        self.cond.notify_all();
    }

    fn handle_client(&self, mut stream: TcpStream) {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let mut buf = [0u8; 2048];
        let Ok(n) = stream.read(&mut buf) else { return };
        if n == 0 {
            return;
        }
        let req = String::from_utf8_lossy(&buf[..n]);
        let first_line = req.lines().next().unwrap_or("");
        let mut parts = first_line.split_whitespace();
        let method = parts.next().unwrap_or("");
        let path = parts.next().unwrap_or("");
        if method != "GET" {
            let _ = stream.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return;
        }
        match path {
            "/" | "/index.html" => {
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    INDEX_HTML.len()
                );
                let _ = stream.write_all(hdr.as_bytes());
                let _ = stream.write_all(INDEX_HTML.as_bytes());
            }
            "/health" => {
                let (seq, phase) = {
                    let st = self.state.lock().unwrap();
                    (st.seq, st.phase.clone())
                };
                let clients = self.clients.load(Ordering::Relaxed);
                let body = format!(
                    "{{\"ok\":true,\"clients\":{clients},\"seq\":{seq},\"phase\":\"{}\"}}",
                    json_escape(&phase)
                );
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(hdr.as_bytes());
                let _ = stream.write_all(body.as_bytes());
            }
            "/events" => self.serve_sse(stream),
            p if p.starts_with("/replay/") || p.starts_with("/live/") => {
                let live = p.starts_with("/live/");
                let body = p[if live { "/live/".len() } else { "/replay/".len() }..].parse::<usize>().ok().and_then(|env| {
                    let st = self.state.lock().unwrap();
                    let slots = if live { &st.live } else { &st.replays };
                    slots.get(env).filter(|r| !r.is_empty()).cloned()
                });
                match body {
                    Some(b) => {
                        let hdr = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", b.len());
                        let _ = stream.write_all(hdr.as_bytes());
                        let _ = stream.write_all(b.as_bytes());
                    }
                    None => {
                        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                }
            }
            _ => {
                let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
        }
    }

    fn serve_sse(&self, mut stream: TcpStream) {
        let headers = b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\nAccess-Control-Allow-Origin: *\r\n\r\n";
        if stream.write_all(headers).is_err() || stream.flush().is_err() {
            return;
        }
        self.clients.fetch_add(1, Ordering::Relaxed);
        let _guard = ClientGuard(self);

        let (mut last_seq, catchup) = {
            let st = self.state.lock().unwrap();
            let mut init = Vec::new();
            if !st.latest_status.is_empty() {
                init.push(st.latest_status.clone());
            }
            init.extend(st.metas.iter().filter(|m| !m.is_empty()).cloned());
            for m in &st.metrics_history {
                init.push(m.clone());
            }
            init.extend(st.frames.iter().filter(|f| !f.is_empty()).cloned());
            (st.seq, init)
        };

        for msg in catchup {
            if stream.write_all(msg.as_bytes()).is_err() {
                return;
            }
        }
        if stream.flush().is_err() {
            return;
        }

        loop {
            let pending: Vec<String> = {
                let mut st = self.state.lock().unwrap();
                if st.seq <= last_seq {
                    let (locked, _) = self.cond.wait_timeout(st, Duration::from_secs(10)).unwrap();
                    st = locked;
                }
                let mut batch = Vec::new();
                for (seq, ev) in &st.events {
                    if *seq > last_seq {
                        batch.push(ev.clone());
                    }
                }
                last_seq = st.seq;
                batch
            };
            if pending.is_empty() {
                if stream.write_all(b": ping\n\n").is_err() || stream.flush().is_err() {
                    return;
                }
                continue;
            }
            for msg in pending {
                if stream.write_all(msg.as_bytes()).is_err() {
                    return;
                }
            }
            if stream.flush().is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn http_get(port: u16, path: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        write!(s, "GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    #[test]
    fn stream_serves_index_health_and_sse() {
        let hub = StreamHub::start(0).unwrap();
        let port = hub.port();
        assert!(!hub.has_clients());

        let idx = http_get(port, "/");
        assert!(idx.starts_with("HTTP/1.1 200 OK"), "{idx}");
        assert!(idx.contains("<title>AoE1 RL Live Stream</title>"));

        let health = http_get(port, "/health");
        assert!(health.starts_with("HTTP/1.1 200 OK"), "{health}");
        assert!(health.contains("\"ok\":true"));

        let mut sse = TcpStream::connect(("127.0.0.1", port)).unwrap();
        sse.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        write!(sse, "GET /events HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();

        let mut buf = [0u8; 4096];
        let mut collected = String::new();
        // Wait for header + catchup registration before emitting live events.
        let n = sse.read(&mut buf).unwrap();
        collected.push_str(&String::from_utf8_lossy(&buf[..n]));
        assert!(collected.contains("text/event-stream"), "{collected}");

        for _ in 0..20 {
            if hub.has_clients() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(hub.has_clients());

        hub.push_status("PPO", 12.5, "upd 1");
        hub.push_metrics(1, 1024, 12.5, 4, 0.25, 1.0, 0.5, 0.001, 0.02, 0.4, false);

        for _ in 0..10 {
            if collected.contains("event: status") && collected.contains("event: metrics") {
                break;
            }
            let k = sse.read(&mut buf).unwrap();
            if k == 0 {
                break;
            }
            collected.push_str(&String::from_utf8_lossy(&buf[..k]));
        }
        assert!(collected.contains("event: status"), "{collected}");
        assert!(collected.contains("\"phase\":\"PPO\""), "{collected}");
        assert!(collected.contains("event: metrics"), "{collected}");
        assert!(collected.contains("\"upd\":1"), "{collected}");

        drop(sse);
        for _ in 0..20 {
            if !hub.has_clients() {
                break;
            }
            hub.push_status("Closing", 13.0, "eof probe");
            thread::sleep(Duration::from_millis(15));
        }
        assert!(!hub.has_clients());
    }
}
