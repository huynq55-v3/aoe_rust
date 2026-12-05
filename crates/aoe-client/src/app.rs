use crate::atlas::{AtlasKey, AtlasRegion, SpriteAtlas};
use crate::icons;
use crate::iso::{
    Camera, ELEV_PX, angle_to_facet_n, angle_to_slp_facet_hysteresis, diamond_edge_pan_dir, lerp_angle,
    screen_to_world_elev, visible_tile_bounds, world_to_iso, world_to_screen_elev,
};
use crate::renderer::{BatchDraw, SpriteBatchCallback, SpriteInstance, WgpuSpriteRenderer};
use aoe_assets::AoeAssets;
use aoe_core::{
    CivChoice, CivId, Command, Entity, EntityId, EntityState, FogState, GameConfig, MapSize,
    MapType, PlayerId, RevealMode, ScriptedAi, TileMap, TrainJobKind, UnitKind,
    VillagerAction, VillagerRole, World,
};
use egui::{Color32, Pos2, Rect, Sense, Stroke, Vec2 as EguiVec2};
use glam::Vec2;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Instant;

const PLAYER_COLORS_RGB: [[u8; 3]; 8] = [
    [65, 145, 245],  // Blue
    [235, 65, 60],   // Red
    [240, 225, 45],  // Yellow
    [165, 115, 75],  // Brown
    [245, 145, 35],  // Orange
    [65, 185, 75],   // Green
    [185, 185, 185], // Grey
    [45, 200, 195],  // Cyan
];

const PLAYER_COLOR_NAMES: [&str; 8] = [
    "Blue", "Red", "Yellow", "Brown", "Orange", "Green", "Grey", "Cyan",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppScreen {
    Lobby,
    InGame,
}

struct ClickRipple {
    world_pos: Vec2,
    color: Color32,
    ttl: f32,
}

struct TargetFlash {
    entity_id: EntityId,
    color: Color32,
    ttl: f32,
}

#[derive(Debug, Clone, Copy)]
enum AnimPlayback {
    Loop,
    /// Looping, from the sprite's start this many seconds ago (fight sprites).
    At(f32),
    HoldLast(f32),
    Progress(f32),
}

/// Bottom HUD height; the minimap fills it (2:1), the selection column is `SEL_W` wide.
const HUD_H: f32 = 180.0;
const MINIMAP_H: f32 = HUD_H - 16.0;
const SEL_W: f32 = 320.0;

/// Live watching: seconds over which the trainer's pace is measured, and how many seconds
/// of it are kept in hand (its games stand still for 15 s or so while it learns).
const LIVE_WINDOW: f32 = 90.0;
const LIVE_BUFFER: f32 = 30.0;

pub struct AoeApp {
    screen: AppScreen,
    lobby_config: GameConfig,
    assets: Option<AoeAssets>,
    world: World,
    ais: Vec<ScriptedAi>,
    camera: Camera,
    atlas: SpriteAtlas,
    selection: Vec<EntityId>,
    control_groups: [Vec<EntityId>; 10],
    build_mode: Option<UnitKind>,
    /// `TRIBE_GAME_MODE_BUILD_MENU`: the villager panel shows the building list (after B).
    build_menu_open: bool,
    /// Wall placement: tile where the drag started.
    wall_drag_start: Option<(i32, i32)>,
    attack_move_mode: bool,
    /// `TRIBE_GAME_MODE_COMMAND_ATTACK_GROUND`: the next left click picks the spot.
    attack_ground_mode: bool,
    drag_start: Option<Pos2>,
    suppress_next_primary_click: bool,
    last_click_time: f64,
    last_click_entity: Option<EntityId>,
    idle_cycle_idx: usize,
    game_speed: f32,
    paused: bool,
    reveal_map: bool,
    sim_accumulator: f32,
    pending_commands: Vec<(PlayerId, Command)>,
    ripples: Vec<ClickRipple>,
    target_flashes: Vec<TargetFlash>,
    visual_octants: HashMap<EntityId, u8>,
    minimap_tex: Option<egui::TextureHandle>,
    icons: crate::icons::Icons,
    minimap_dirty_counter: u32,
    minimap_rect: Rect,
    minimap_hovered: bool,
    minimap_dragging: bool,
    is_fullscreen: bool,
    last_frame_instant: Instant,
    fps_ema: f32,
    tps_counter: u32,
    tps_display: f32,
    tps_timer: f32,
    status_notice: Option<(String, f32)>,
    /// `--watch`: the trainer's latest game (from the poller) and the one being played.
    watch_latest: Option<crate::watch::Latest>,
    watching: Option<crate::watch::Watching>,
    watch_env: usize,
    /// `--watch` following the game in progress (not `--finished`, not `--replay`).
    watch_live: bool,
    /// Live: the trainer's pace (game ticks per real second, smoothed) and when and at which
    /// tick its game last grew.
    live_rate: f32,
    /// Live: (when, frames received in all so far) over the last `LIVE_WINDOW` seconds, the
    /// frames of the current game received so far, and that total.
    live_hist: std::collections::VecDeque<(std::time::Instant, f64)>,
    live_prev: u64,
    live_total: f64,
    /// `--replay`: the files' games, played in turn (empty when watching the trainer), the
    /// one playing, and a counter that gives each load a new id.
    watch_files: Vec<aoe_core::Replay>,
    /// `--play`: lessons played and recorded as demonstrations.
    play: Option<crate::record::Play>,
    watch_pos: usize,
    watch_loads: u64,
    /// Watching: the camera follows each order before it is played (`V`).
    director: crate::director::Director,
}

impl AoeApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        assets: Option<AoeAssets>,
        lobby_config: GameConfig,
        quick_start: bool,
        start_fullscreen: bool,
        watch: Option<crate::watch::WatchCfg>,
        play: Option<crate::record::PlayCfg>,
    ) -> Self {
        if let Some(render_state) = &cc.wgpu_render_state {
            let renderer =
                WgpuSpriteRenderer::new(&render_state.device, render_state.target_format);
            render_state
                .renderer
                .write()
                .callback_resources
                .insert(renderer);
        }

        let dat = assets.as_ref().map(|a| &a.dat);
        let world = World::new(lobby_config.clone(), dat);
        let ais = create_ais(&world);
        let mut camera = Camera::default();
        let elev = world.map.elevation_at_world(world.p1_spawn);
        camera.center_on_world(world.p1_spawn, elev);

        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = Color32::from_rgb(28, 23, 18);
        visuals.window_fill = Color32::from_rgb(34, 28, 21);
        cc.egui_ctx.set_visuals(visuals);

        let game_speed = lobby_config.game_speed;
        let reveal_map = lobby_config.reveal_mode == RevealMode::AllVisible;

        Self {
            screen: if quick_start {
                AppScreen::InGame
            } else {
                AppScreen::Lobby
            },
            lobby_config,
            assets,
            world,
            ais,
            camera,
            atlas: SpriteAtlas::new(),
            selection: Vec::new(),
            control_groups: Default::default(),
            build_mode: None,
            build_menu_open: false,
            wall_drag_start: None,
            attack_move_mode: false,
            attack_ground_mode: false,
            drag_start: None,
            suppress_next_primary_click: false,
            last_click_time: 0.0,
            last_click_entity: None,
            idle_cycle_idx: 0,
            game_speed,
            paused: false,
            reveal_map,
            sim_accumulator: 0.0,
            pending_commands: Vec::new(),
            ripples: Vec::new(),
            target_flashes: Vec::new(),
            visual_octants: HashMap::new(),
            minimap_tex: None,
            icons: Default::default(),
            minimap_dirty_counter: 0,
            minimap_rect: Rect::NOTHING,
            minimap_hovered: false,
            minimap_dragging: false,
            is_fullscreen: start_fullscreen,
            last_frame_instant: Instant::now(),
            fps_ema: 60.0,
            tps_counter: 0,
            tps_display: 30.0,
            tps_timer: 0.0,
            status_notice: None,
            watch_env: watch.as_ref().map_or(0, |w| w.env),
            watch_live: watch.as_ref().is_some_and(|w| w.live && w.files.is_empty()),
            live_rate: 30.0,
            live_hist: std::collections::VecDeque::new(),
            live_prev: 0,
            live_total: 0.0,
            watch_latest: watch.as_ref().map(|w| {
                if w.files.is_empty() { crate::watch::start_poller(w) } else { std::sync::Arc::new(std::sync::Mutex::new(None)) }
            }),
            watching: None,
            watch_files: watch.as_ref().map_or(Vec::new(), |w| crate::watch::load_files(&w.files)),
            watch_pos: 0,
            watch_loads: 0,
            director: crate::director::Director::new(watch.is_some()),
            play: play.map(crate::record::Play::new),
        }
    }

    /// `--play`: opens the next start when none is playing; F9 saves the game and goes on,
    /// F8 leaves it unsaved; its time up, it is saved.
    fn play_poll(&mut self, ctx: &egui::Context) {
        let Some(play) = &mut self.play else { return };
        let (f8, f9) = ctx.input(|i| (i.key_pressed(egui::Key::F8), i.key_pressed(egui::Key::F9)));
        if let Some(c) = &play.cur {
            if f9 || (c.start.ticks > 0 && self.world.tick >= c.start.ticks) {
                play.save();
            } else if f8 {
                play.skip();
            } else {
                return;
            }
        }
        if play.done {
            return;
        }
        let Some(c) = play.next_start() else {
            play.done = true;
            let saved = play.saved;
            self.paused = true;
            self.set_notice(format!("Đã chơi hết các ván mẫu ({saved} ván lưu lần này)."));
            return;
        };
        let (cfg, setup, full) = (c.start.config.clone(), c.start.setup.clone(), c.start.lesson == "full");
        play.cur = Some(c);
        self.start_match_from_config(cfg);
        if let Some(s) = &setup {
            self.world.apply_setup(s);
            self.minimap_dirty_counter = 0;
        }
        // A lesson has no opponent playing (the full game has the engine's AI).
        if !full {
            self.ais.clear();
        }
        // Paused until the person has read what to do.
        self.paused = true;
    }

    fn draw_play_overlay(&self, ctx: &egui::Context) {
        let Some(play) = &self.play else { return };
        let text = match &play.cur {
            None => "Hết ván mẫu để chơi.".to_string(),
            Some(c) => {
                let (t, end) = (self.world.tick / 30, c.start.ticks / 30);
                let mut s = format!(
                    "GHI MẪU · {} (còn {} ván) · {}:{:02} / {}:{:02}\n{}\n[F9] lưu & ván tiếp · [F8] bỏ ván này",
                    c.name,
                    play.left(),
                    t / 60,
                    t % 60,
                    end / 60,
                    end % 60,
                    c.start.note
                );
                if self.paused {
                    s += " · [Space] bắt đầu / tạm dừng";
                }
                s
            }
        };
        egui::Area::new(egui::Id::new("play_overlay"))
            .anchor(egui::Align2::CENTER_TOP, [0.0, 36.0])
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(0, 0, 0, 190))
                    .inner_margin(8.0)
                    .show(ui, |ui| ui.label(egui::RichText::new(text).size(15.0).color(Color32::from_rgb(134, 239, 172))));
            });
    }

    /// Loads the newest game when none is playing, or a while after the current one ended.
    fn watch_poll(&mut self, ctx: &egui::Context, raw_dt: f32) {
        let Some(latest) = &self.watch_latest else { return };
        // Live: more of the same game extends what is played; a new game is loaded at once.
        if self.watch_live {
            let Some((id, ticks)) = latest.lock().unwrap().as_ref().map(|r| (r.game_id, r.ticks)) else { return };
            if let Some(w) = &mut self.watching
                && w.rep.game_id == id
            {
                if ticks > w.rep.ticks
                    && let Some(r) = latest.lock().unwrap().clone()
                {
                    // The trainer plays in bursts (its games stand still while it learns):
                    // its pace is the mean over the last minute and more, pauses included.
                    let now = std::time::Instant::now();
                    self.live_total += ticks.saturating_sub(self.live_prev) as f64;
                    self.live_prev = ticks;
                    self.live_hist.push_back((now, self.live_total));
                    while self.live_hist.len() > 2 && now.duration_since(self.live_hist[0].0).as_secs_f32() > LIVE_WINDOW {
                        self.live_hist.pop_front();
                    }
                    let (t0, k0) = self.live_hist[0];
                    let span = now.duration_since(t0).as_secs_f32();
                    if span > 3.0 {
                        self.live_rate = ((self.live_total - k0) as f32 / span).max(1.0);
                    }
                    w.rep = r;
                }
                return;
            }
        }
        let skip = !self.watch_files.is_empty() && self.watching.is_some() && ctx.input(|i| i.key_pressed(egui::Key::N));
        if let Some(w) = &mut self.watching
            && w.next >= w.rep.cmds.len()
            && self.world.tick >= w.rep.ticks
        {
            w.done_for += raw_dt;
        }
        // Live: the next game once this one is played to what was received.
        let ready = skip || self.watch_live && self.watching.as_ref().is_none_or(|w| self.world.tick >= w.rep.ticks) || self.watching.as_ref().is_none_or(|w| self.world.tick >= w.rep.ticks && w.done_for > 4.0);
        if !ready {
            return;
        }
        // Files: the next one (round and round), under a new id so it loads.
        if !self.watch_files.is_empty() {
            if self.watching.is_some() {
                self.watch_pos = (self.watch_pos + 1) % self.watch_files.len();
            }
            let mut r = self.watch_files[self.watch_pos].clone();
            self.watch_loads += 1;
            r.game_id = self.watch_loads;
            *latest.lock().unwrap() = Some(r);
        }
        let newer = {
            let l = latest.lock().unwrap();
            l.as_ref().filter(|r| self.watching.as_ref().is_none_or(|w| w.rep.game_id != r.game_id)).cloned()
        };
        if let Some(rep) = newer {
            let speed = self.game_speed;
            self.start_match_from_config(rep.config.clone());
            // A lesson: its edits to the map before the first tick.
            if let Some(s) = &rep.setup {
                self.world.apply_setup(s);
                self.minimap_dirty_counter = 0;
            }
            self.ais.clear();
            if self.watching.is_some() {
                self.game_speed = speed;
            }
            if self.watch_files.is_empty() {
                self.set_notice(format!("Ván {} của env {}", rep.game_id, self.watch_env));
            } else {
                self.set_notice(rep.note.clone());
            }
            self.live_prev = 0;
            self.watching = Some(crate::watch::Watching { rep, next: 0, diverged: None, done_for: 0.0 });
            self.director.reset();
        }
    }

    fn toggle_director(&mut self) {
        self.director.toggle();
        if self.director.is_on() {
            self.set_notice("Soi hành động: BẬT (cả 2 phe)".to_string());
        } else {
            self.set_notice("Soi hành động: TẮT".to_string());
        }
    }

    /// Watching: `V` toggles detailed action inspection for both sides on/off.
    fn direct(&mut self, ctx: &egui::Context, raw_dt: f32) {
        if self.watch_latest.is_none() {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::V)) {
            self.toggle_director();
        }
        // Faster games show their orders a little faster too.
        let dt = if self.paused { 0.0 } else { raw_dt * self.game_speed.max(1.0).sqrt() };
        if let Some((pos, p)) = self.director.update(dt) {
            let rgb = PLAYER_COLORS_RGB[(self.world.player(p).color_idx as usize) % PLAYER_COLORS_RGB.len()];
            self.ripples.push(ClickRipple { world_pos: pos, color: Color32::from_rgb(rgb[0], rgb[1], rgb[2]), ttl: 0.45 });
        }
        if let Some(t) = self.director.camera_target() {
            let elev = self.world.map.elevation_at_world(t);
            let mut goal = crate::iso::Camera { pos: self.camera.pos, zoom: self.camera.zoom };
            goal.center_on_world(t, elev);
            let k = (raw_dt * 6.0).min(1.0);
            self.camera.pos += (goal.pos - self.camera.pos) * k;
        }
    }

    /// Watching: the order being shown (its units, a line to the cursor, the cursor, what it
    /// does) over the world.
    fn draw_director(&self, painter: &egui::Painter, viewport: Rect) {
        let Some(s) = &self.director.cur else { return };
        let scr = |w: Vec2| world_to_screen_elev(w, self.world.map.elevation_at_world(w), &self.camera, viewport);
        let rgb = PLAYER_COLORS_RGB[(self.world.player(s.player).color_idx as usize) % PLAYER_COLORS_RGB.len()];
        let col = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
        for id in &s.actors {
            if let Some(e) = self.world.entity(*id) {
                let half = if e.kind.is_building() { e.kind.footprint().0 as f32 * 0.5 + 0.2 } else { 0.55 };
                draw_iso_square(painter, &self.world.map, e.pos, half, &self.camera, viewport, Stroke::new(2.5_f32, col));
            }
        }
        if let Some(t) = s.target.and_then(|id| self.world.entity(id)) {
            let half = if t.kind.is_building() { t.kind.footprint().0 as f32 * 0.5 + 0.2 } else { 0.6 };
            draw_iso_square(painter, &self.world.map, t.pos, half, &self.camera, viewport, Stroke::new(1.5_f32, Color32::from_rgb(253, 224, 71)));
        }
        let Some(cur) = self.director.cursor() else { return };
        let (a, b) = (scr(s.from), scr(cur));
        painter.line_segment([a, b], Stroke::new(1.5_f32, Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], 160)));
        // The cursor: an arrow with its tip at the point.
        let z = 1.2;
        let pts: Vec<Pos2> = [(0.0, 0.0), (0.0, 17.0), (4.5, 13.0), (8.0, 20.5), (11.0, 19.0), (7.5, 11.5), (13.0, 11.5)]
            .iter()
            .map(|&(x, y)| Pos2::new(b.x + x * z, b.y + y * z))
            .collect();
        painter.add(egui::Shape::convex_polygon(pts.clone(), Color32::WHITE, Stroke::new(1.2_f32, Color32::BLACK)));
        // What the order is, by the units.
        let font = egui::FontId::proportional(16.0);
        let galley = painter.layout_no_wrap(s.label.clone(), font, Color32::WHITE);
        let at = Pos2::new(a.x - galley.size().x * 0.5, a.y - 46.0);
        painter.rect_filled(Rect::from_min_size(at, galley.size()).expand(4.0), 4.0, Color32::from_rgba_unmultiplied(0, 0, 0, 190));
        painter.rect_stroke(Rect::from_min_size(at, galley.size()).expand(4.0), 4.0, Stroke::new(1.5_f32, col), egui::StrokeKind::Outside);
        painter.galley(at, galley, Color32::WHITE);
    }

    fn draw_watch_overlay(&mut self, ctx: &egui::Context) {
        if self.watch_latest.is_none() {
            return;
        }
        let text = match &self.watching {
            None if !self.watch_files.is_empty() => "Đang mở replay…".to_string(),
            None => format!("Đang chờ ván đầu tiên từ trainer (env {})…", self.watch_env),
            Some(w) if !self.watch_files.is_empty() => {
                let (t, end) = (self.world.tick / 30, w.rep.ticks / 30);
                let mut s = format!(
                    "Replay {}/{} · {}:{:02} / {}:{:02} · {} · [N] ván tiếp",
                    self.watch_pos + 1,
                    self.watch_files.len(),
                    t / 60,
                    t % 60,
                    end / 60,
                    end % 60,
                    w.rep.note
                );
                if let Some(d) = w.diverged {
                    s += &format!(" · LỆCH từ tick {d} (khác code/DAT?)");
                }
                if self.world.tick >= w.rep.ticks {
                    s += " · hết ván";
                }
                s
            }
            Some(w) => {
                let (t, end) = (self.world.tick / 30, w.rep.ticks / 30);
                let mut s = format!(
                    "{} env {} · ván {} · {}:{:02} / {}:{:02} · {}",
                    if self.watch_live { "Trực tiếp" } else { "Xem" },
                    self.watch_env,
                    w.rep.game_id,
                    t / 60,
                    t % 60,
                    end / 60,
                    end % 60,
                    w.rep.note
                );
                let sc = |p: u8| self.world.player(PlayerId(p)).score.total;
                s += &format!(" · điểm {} – {}", sc(1), sc(2));
                if self.watch_live {
                    s += &format!(" · trainer ×{:.0}", self.live_rate / 30.0);
                }
                if let Some(d) = w.diverged {
                    s += &format!(" · LỆCH với trainer từ tick {d} (khác code/DAT?)");
                }
                if self.world.tick >= w.rep.ticks {
                    s += if self.watch_live { " · bắt kịp trainer" } else { " · hết ván, đang chờ ván mới" };
                }
                s
            }
        };
        let on = self.director.is_on();
        let mut toggled = false;
        egui::Area::new(egui::Id::new("watch_overlay"))
            .anchor(egui::Align2::CENTER_TOP, [0.0, 36.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(0, 0, 0, 170))
                    .inner_margin(6.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(text).color(Color32::from_rgb(253, 224, 71)));
                            ui.separator();
                            let (btn_text, fill) = if on {
                                ("Soi hành động: BẬT [V]", Color32::from_rgb(40, 130, 68))
                            } else {
                                ("Soi hành động: TẮT [V]", Color32::from_rgb(75, 80, 90))
                            };
                            let resp = ui
                                .add(egui::Button::new(egui::RichText::new(btn_text).color(Color32::WHITE).strong()).fill(fill))
                                .on_hover_text("Bật/tắt soi chi tiết hành động cho cả 2 phe (phím V)");
                            if resp.clicked() {
                                toggled = true;
                            }
                        });
                    });
            });
        if toggled {
            self.toggle_director();
        }
    }

    fn start_match_from_config(&mut self, cfg: GameConfig) {
        let dat = self.assets.as_ref().map(|a| &a.dat);
        self.world = World::new(cfg.clone(), dat);
        self.ais = create_ais(&self.world);
        let elev = self.world.map.elevation_at_world(self.world.p1_spawn);
        self.camera.center_on_world(self.world.p1_spawn, elev);
        self.selection.clear();
        for g in &mut self.control_groups {
            g.clear();
        }
        self.build_mode = None;
        self.attack_move_mode = false;
        self.attack_ground_mode = false;
        self.drag_start = None;
        self.suppress_next_primary_click = false;
        self.pending_commands.clear();
        self.ripples.clear();
        self.target_flashes.clear();
        self.visual_octants.clear();
        self.paused = false;
        self.game_speed = cfg.game_speed;
        self.reveal_map = cfg.reveal_mode == RevealMode::AllVisible;
        self.sim_accumulator = 0.0;
        self.minimap_tex = None;
        self.minimap_dirty_counter = 0;
        self.minimap_rect = Rect::NOTHING;
        self.minimap_hovered = false;
        self.minimap_dragging = false;
        self.status_notice = None;
        self.screen = AppScreen::InGame;
    }

    fn set_notice(&mut self, msg: impl Into<String>) {
        self.status_notice = Some((msg.into(), 2.5));
    }

    fn prune_selection(&mut self) {
        self.selection.retain(|&id| {
            self.world
                .entity(id)
                .is_some_and(|e| !e.is_dying() && (!e.is_carcass || e.resource_left > 0.0))
        });
    }

    fn selected_own_villagers(&self) -> Vec<EntityId> {
        self.selection
            .iter()
            .copied()
            .filter(|&id| {
                self.world
                    .entity(id)
                    .is_some_and(|e| e.owner == PlayerId::PLAYER1 && e.kind == UnitKind::Villager)
            })
            .collect()
    }

    fn selected_own_mobile(&self) -> Vec<EntityId> {
        self.selection
            .iter()
            .copied()
            .filter(|&id| {
                self.world
                    .entity(id)
                    .is_some_and(|e| e.owner == PlayerId::PLAYER1 && e.kind.is_mobile())
            })
            .collect()
    }

    /// `scr_game.cpp:2566`: Attack Ground is offered only when every selected unit has a
    /// missile and a blast radius (stone throwers); returns them, or nothing.
    fn selected_attack_ground_units(&self) -> Vec<EntityId> {
        let units = self.selected_own_mobile();
        let ok = !units.is_empty()
            && units.iter().all(|&id| {
                self.world.entity(id).is_some_and(|e| match self.world.master_of(e.owner, e.kind) {
                    Some(m) => m.combat_ext.missile_id != -1 && m.combat_ext.area_effect_range != 0.0,
                    None => e.kind == UnitKind::StoneThrower,
                })
            });
        if ok { units } else { Vec::new() }
    }

    /// Delete key: every selected own object is deleted (a foundation is cancelled with a
    /// refund by the engine).
    fn delete_selected(&mut self) {
        for &id in &self.selection {
            if self.world.entity(id).is_some_and(|e| e.owner == PlayerId::PLAYER1 && !e.is_dying()) {
                self.pending_commands.push((PlayerId::PLAYER1, Command::Delete { target: id }));
            }
        }
        self.selection.clear();
    }

    fn selected_own_all(&self) -> Vec<EntityId> {
        self.selection
            .iter()
            .copied()
            .filter(|&id| self.world.entity(id).is_some_and(|e| e.owner == PlayerId::PLAYER1 && !e.is_dying()))
            .collect()
    }

    fn selected_own_building(&self) -> Option<&Entity> {
        if self.selection.len() != 1 {
            return None;
        }
        self.world
            .entity(self.selection[0])
            .filter(|e| e.owner == PlayerId::PLAYER1 && e.kind.is_building())
    }

    fn handle_keyboard(&mut self, ctx: &egui::Context, frame_dt: f32) {
        if ctx.wants_keyboard_input() {
            return;
        }
        let pan_speed = 760.0 / self.camera.zoom;
        let mut pan = Vec2::ZERO;
        let (
            key_up,
            key_down,
            key_left,
            key_right,
            f11_pressed,
            shift,
            ctrl,
            esc,
            h_pressed,
            dot_pressed,
            s_pressed,
            a_pressed,
            space_pressed,
            t_pressed,
        ) = ctx.input(|i| {
            (
                i.key_down(egui::Key::ArrowUp),
                i.key_down(egui::Key::ArrowDown),
                i.key_down(egui::Key::ArrowLeft),
                i.key_down(egui::Key::ArrowRight),
                i.key_pressed(egui::Key::F11),
                i.modifiers.shift,
                i.modifiers.ctrl || i.modifiers.command,
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::H),
                i.key_pressed(egui::Key::Period),
                i.key_pressed(egui::Key::S),
                i.key_pressed(egui::Key::A),
                i.key_pressed(egui::Key::Space),
                i.key_pressed(egui::Key::T),
            )
        });

        if f11_pressed {
            self.is_fullscreen = !self.is_fullscreen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.is_fullscreen));
        }
        if key_up {
            pan.y -= 1.0;
        }
        if key_down {
            pan.y += 1.0;
        }
        if key_left {
            pan.x -= 1.0;
        }
        if key_right {
            pan.x += 1.0;
        }
        if pan.length_squared() > 0.0 {
            self.camera.pos += pan.normalize() * pan_speed * frame_dt;
            self.clamp_camera();
        }

        if space_pressed {
            self.paused = !self.paused;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Delete)) && !ctx.wants_keyboard_input() {
            self.delete_selected();
        }
        if esc {
            self.wall_drag_start = None;
            if self.build_mode.is_some() {
                self.build_mode = None;
            } else {
                self.build_menu_open = false;
            }
            self.attack_move_mode = false;
            self.attack_ground_mode = false;
            self.drag_start = None;
        }
        if self.selected_own_villagers().is_empty() {
            self.build_menu_open = false;
        }
        // In the build menu letters pick buildings; the unit command keys are off
        // (`TRIBE_Screen_Game::handle_key`, `scr_game.cpp:1587, 1757`).
        let in_build_menu = self.build_menu_open && !esc;
        if h_pressed {
            if let Some(tc) = self
                .world
                .entities
                .iter()
                .find(|e| e.owner == PlayerId::PLAYER1 && e.kind == UnitKind::TownCenter && !e.is_dying())
            {
                self.selection = vec![tc.id];
                let elev = self.world.map.elevation_at_world(tc.pos);
                self.camera.center_on_world(tc.pos, elev);
                self.clamp_camera();
            }
        }
        if dot_pressed {
            let idle_vils: Vec<(EntityId, Vec2)> = self
                .world
                .entities
                .iter()
                .filter(|e| {
                    e.owner == PlayerId::PLAYER1
                        && e.kind == UnitKind::Villager
                        && !e.is_dying()
                        && e.is_idle()
                })
                .map(|e| (e.id, e.pos))
                .collect();
            if !idle_vils.is_empty() {
                let pick = &idle_vils[self.idle_cycle_idx % idle_vils.len()];
                self.idle_cycle_idx += 1;
                self.selection = vec![pick.0];
                let elev = self.world.map.elevation_at_world(pick.1);
                self.camera.center_on_world(pick.1, elev);
                self.clamp_camera();
            }
        }

        if s_pressed && !in_build_menu && !self.selected_own_mobile().is_empty() {
            // `command_stop`: every selected own object, buildings too (a farm in the
            // selection is reset, see `World::stop_building`).
            let units = self.selected_own_all();
            self.pending_commands
                .push((PlayerId::PLAYER1, Command::Stop { units }));
        }
        if t_pressed && !in_build_menu && !self.selected_attack_ground_units().is_empty() {
            self.attack_ground_mode = true;
            self.attack_move_mode = false;
            self.build_mode = None;
        }
        if a_pressed && !in_build_menu && !self.selected_own_mobile().is_empty() {
            self.attack_move_mode = true;
            self.build_mode = None;
        }

        // Groups (`TRIBE_Screen_Game::key_down_action`, `RGE_Player::group_objects` /
        // `select_group`): Ctrl+N gives the selected own objects group N (an object is in
        // one group; group N is cleared first); N selects group N; Shift+N adds it to the
        // selection; Alt+N selects it and centres the view. Key 0 is group 10.
        let alt = ctx.input(|i| i.modifiers.alt);
        let num_keys = [
            egui::Key::Num0,
            egui::Key::Num1,
            egui::Key::Num2,
            egui::Key::Num3,
            egui::Key::Num4,
            egui::Key::Num5,
            egui::Key::Num6,
            egui::Key::Num7,
            egui::Key::Num8,
            egui::Key::Num9,
        ];
        for (n, k) in num_keys.into_iter().enumerate() {
            if !ctx.input(|i| i.key_pressed(k)) {
                continue;
            }
            if ctrl {
                let own: Vec<EntityId> = self
                    .selection
                    .iter()
                    .copied()
                    .filter(|&id| self.world.entity(id).is_some_and(|e| e.owner == PlayerId::PLAYER1))
                    .collect();
                if own.is_empty() {
                    continue;
                }
                for g in self.control_groups.iter_mut() {
                    g.retain(|id| !own.contains(id));
                }
                self.control_groups[n] = own;
                continue;
            }
            self.control_groups[n].retain(|&id| {
                self.world.entity(id).is_some_and(|e| !e.is_dying() && e.owner == PlayerId::PLAYER1)
            });
            let group = self.control_groups[n].clone();
            if group.is_empty() {
                continue;
            }
            if shift {
                for id in group {
                    if !self.selection.contains(&id) && self.selection.len() < 25 {
                        self.selection.push(id);
                    }
                }
            } else {
                self.selection = group.into_iter().take(25).collect();
            }
            if alt && let Some(first) = self.selection.first().and_then(|&id| self.world.entity(id)) {
                let (p, elev) = (first.pos, self.world.map.elevation_at_world(first.pos));
                self.camera.center_on_world(p, elev);
                self.clamp_camera();
            }
        }

        if !self.selected_own_villagers().is_empty() {
            if in_build_menu {
                for &bkind in UnitKind::buildable_list() {
                    if let Some(k) = build_hotkey(bkind)
                        && self.world.is_unlocked(PlayerId::PLAYER1, bkind)
                        && ctx.input(|i| i.key_pressed(k))
                    {
                        self.try_enter_build_mode(bkind);
                        break;
                    }
                }
            } else if ctx.input(|i| i.key_pressed(egui::Key::B)) {
                // `command_build`: STRING_ID_HOTKEY_BUILD = 'B'.
                self.build_menu_open = true;
            }
        }

        if let Some(b) = self.selected_own_building().cloned()
            && b.kind == UnitKind::TownCenter
        {
            if ctx.input(|i| i.key_pressed(egui::Key::C)) {
                self.try_queue_train(b.id, UnitKind::Villager);
            }
            if ctx.input(|i| i.key_pressed(egui::Key::U)) {
                self.try_advance_age(b.id);
            }
        }
    }

    fn try_enter_build_mode(&mut self, kind: UnitKind) {
        match self.world.can_build(PlayerId::PLAYER1, kind) {
            Ok(()) => {
                self.build_mode = Some(kind);
                self.attack_move_mode = false;
                self.attack_ground_mode = false;
            }
            Err(reason) => {
                let r = self.world.build_reasons(PlayerId::PLAYER1, kind);
                let why = if r.is_empty() { reason.to_string() } else { r.join("; ") };
                self.set_notice(format!("{}: {why}", kind.display_name()));
            }
        }
    }

    /// Name of `owner`'s current master of `kind` (an upgraded line shows the new unit).
    fn kind_label(&self, owner: PlayerId, kind: UnitKind) -> String {
        self.world
            .master_of(owner, kind)
            .and_then(|m| master_display_name(&m.name))
            .unwrap_or(kind.display_name())
            .to_string()
    }

    fn try_queue_train(&mut self, building: EntityId, kind: UnitKind) {
        let p = self.world.player(PlayerId::PLAYER1);
        if !self.world.is_unlocked(PlayerId::PLAYER1, kind) {
            let hint = self.world.unlock_hint(PlayerId::PLAYER1, kind);
            self.set_notice(format!("{}: {hint}", kind.display_name()));
            return;
        }
        let cost = self.world.unit_cost(p.id, kind);
        if !p.resources.can_afford(cost) {
            let why = self.world.shortfall(PlayerId::PLAYER1, cost).unwrap_or_default();
            self.set_notice(format!("{}: {why}", kind.display_name()));
            return;
        }
        self.pending_commands
            .push((PlayerId::PLAYER1, Command::Train { building, kind }));
    }

    fn try_advance_age(&mut self, tc_id: EntityId) {
        match self.world.can_advance_age(PlayerId::PLAYER1) {
            Ok(_) => {
                self.pending_commands.push((
                    PlayerId::PLAYER1,
                    Command::AdvanceAge { town_center: tc_id },
                ));
            }
            Err(reason) => {
                let r = self.world.advance_age_reasons(PlayerId::PLAYER1);
                let why = if r.is_empty() { reason.to_string() } else { r.join("; ") };
                self.set_notice(format!("Cannot advance: {why}"));
            }
        }
    }

    fn clamp_camera(&mut self) {
        let max_w = self.world.map.width as f32;
        let max_h = self.world.map.height as f32;
        let w = crate::iso::iso_to_world(self.camera.pos);
        let clamped = Vec2::new(w.x.clamp(0.0, max_w), w.y.clamp(0.0, max_h));
        self.camera.pos = world_to_iso(clamped);
    }

    fn pick_entity_at(&self, world_pos: Vec2, viewport: Rect, screen_pos: Pos2) -> Option<EntityId> {
        let mut best: Option<(EntityId, f32, u8)> = None;
        for e in &self.world.entities {
            if e.is_dying() {
                continue;
            }
            if !self.reveal_map && !self.is_entity_visible_to_p1(e) {
                continue;
            }
            let elev = self.world.map.elevation_at_world(e.pos);
            let scr = world_to_screen_elev(e.pos, elev, &self.camera, viewport);
            let px_dist = scr.distance(screen_pos);
            let hit_px = if e.kind.is_building() {
                56.0 * self.camera.zoom
            } else if e.kind.is_gaia_resource() {
                26.0 * self.camera.zoom
            } else {
                22.0 * self.camera.zoom
            };
            let w_dist = e.pos.distance(world_pos);
            let in_building_footprint = if e.kind.is_building() {
                let fp = e.kind.footprint();
                let x0 = e.building_tile.0 as f32 - 0.15;
                let y0 = e.building_tile.1 as f32 - 0.15;
                let x1 = e.building_tile.0 as f32 + fp.0 as f32 + 0.15;
                let y1 = e.building_tile.1 as f32 + fp.1 as f32 + 0.15;
                world_pos.x >= x0 && world_pos.x <= x1 && world_pos.y >= y0 && world_pos.y <= y1
            } else {
                false
            };
            if in_building_footprint
                || px_dist <= hit_px
                || w_dist <= self.world.stats.get(e.kind).radius + 0.35
            {
                let prio = if e.owner == PlayerId::PLAYER1 && e.kind.is_mobile() {
                    0
                } else if !e.owner.is_gaia() {
                    1
                } else {
                    2
                };
                if best.is_none_or(|(_, bd, bp)| (prio, px_dist) < (bp, bd)) {
                    best = Some((e.id, px_dist, prio));
                }
            }
        }
        best.map(|(id, _, _)| id)
    }

    fn is_entity_visible_to_p1(&self, e: &Entity) -> bool {
        if self.is_viewer(e.owner) {
            return true;
        }
        self.shown_in_fog(e)
    }

    /// Whose eyes the map is drawn with: player 1, or every side when watching (a tile is
    /// as seen by the side that sees most of it).
    fn viewers(&self) -> impl Iterator<Item = PlayerId> {
        let n = if self.watch_latest.is_some() { self.world.num_players() } else { 1 };
        (1..=n).map(|i| PlayerId(i as u8))
    }

    fn is_viewer(&self, p: PlayerId) -> bool {
        !p.is_gaia() && self.viewers().any(|v| v == p)
    }

    /// The fog at tile `(x, y)` for the viewers: visible to one of them, else explored by
    /// one, else unexplored.
    fn fog_at(&self, x: i32, y: i32) -> FogState {
        let mut best = FogState::Unexplored;
        for p in self.viewers() {
            match self.world.fog.state_at(p, x, y) {
                FogState::Visible => return FogState::Visible,
                FogState::Explored => best = FogState::Explored,
                FogState::Unexplored => {}
            }
        }
        best
    }

    /// What player 1 sees of another player's object: by its `fog_flag` on explored tiles,
    /// and a building it remembers (a fog ghost) drawn as it is now.
    fn shown_in_fog(&self, e: &Entity) -> bool {
        self.reveal_map
            || self.viewers().any(|v| self.world.entity_shown_to(v, e) || (e.kind.is_building() && self.world.has_ghost(v, e.id)))
    }

    fn handle_edge_scroll(&mut self, ctx: &egui::Context, viewport: Rect, frame_dt: f32) {
        if self.screen != AppScreen::InGame
            || self.world.winner.is_some()
            || self.minimap_dragging
            || ctx.wants_keyboard_input()
        {
            return;
        }
        let (focused, mid_down, pointer_opt) = ctx.input(|i| {
            (
                i.viewport().focused != Some(false),
                i.pointer.button_down(egui::PointerButton::Middle),
                i.pointer.hover_pos(),
            )
        });
        if !focused || mid_down {
            return;
        }
        let Some(pos) = pointer_opt else {
            return;
        };

        let screen = ctx.screen_rect();
        let on_minimap = self.minimap_hovered || self.minimap_rect.contains(pos);
        let pointer_busy = ctx.is_using_pointer() && self.drag_start.is_none();
        let block_bottom = on_minimap || pointer_busy;
        let block_right = on_minimap;
        if let Some(dir) = diamond_edge_pan_dir(pos, viewport, screen, block_bottom, block_right) {
            let pan_speed = 760.0 / self.camera.zoom;
            self.camera.pos += dir * pan_speed * frame_dt;
            self.clamp_camera();
        }
    }

    fn handle_viewport_input(
        &mut self,
        ctx: &egui::Context,
        response: &egui::Response,
        viewport: Rect,
    ) {
        if response.hovered() {
            let scroll = ctx.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                let factor = (1.0 + scroll * 0.0018).clamp(0.8, 1.25);
                if let Some(pointer) = ctx.pointer_hover_pos() {
                    self.camera.set_zoom_keeping_screen_point(
                        self.camera.zoom * factor,
                        pointer,
                        viewport,
                    );
                    self.clamp_camera();
                }
            }
        }

        if response.dragged_by(egui::PointerButton::Middle) {
            let delta = response.drag_delta();
            self.camera.pos -= Vec2::new(delta.x, delta.y) / self.camera.zoom;
            self.clamp_camera();
        }

        let shift = ctx.input(|i| i.modifiers.shift);
        // `mouse_left_up_action`: Ctrl or Shift keeps placing (`reset_mode = !ctrl && !shift`).
        let keep_placing = shift || ctx.input(|i| i.modifiers.ctrl || i.modifiers.command);
        let pointer_pos = response.hover_pos().or_else(|| ctx.pointer_interact_pos());

        if let Some(start) = self.wall_drag_start
            && ctx.input(|i| i.pointer.button_released(egui::PointerButton::Primary))
        {
            self.wall_drag_start = None;
            if let Some(sp) = pointer_pos {
                let wp = screen_to_world_elev(sp, &self.camera, viewport, &self.world.map);
                let end = (wp.x.floor() as i32, wp.y.floor() as i32);
                let builders = self.selected_own_villagers();
                if !builders.is_empty() {
                    self.pending_commands.push((
                        PlayerId::PLAYER1,
                        Command::BuildWall { builders, from: start, to: end },
                    ));
                }
                if !keep_placing {
                    self.build_mode = None;
                    self.build_menu_open = false;
                }
            }
            return;
        }

        // Instant mouse-down handling for building placement ("vay E") and Attack-Move
        if response.hovered()
            && ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Primary))
            && let Some(sp) = pointer_pos
            && (self.build_mode.is_some() || self.attack_move_mode || self.attack_ground_mode)
        {
            let wp = screen_to_world_elev(sp, &self.camera, viewport, &self.world.map);
            self.suppress_next_primary_click = true;
            if self.build_mode == Some(UnitKind::Wall) {
                // Walls are dragged: the line goes from here to where the button is released.
                self.wall_drag_start = Some((wp.x.floor() as i32, wp.y.floor() as i32));
                return;
            }
            if let Some(bkind) = self.build_mode {
                let fp = bkind.footprint();
                let tile = (
                    (wp.x - fp.0 as f32 * 0.5).round() as i32,
                    (wp.y - fp.1 as f32 * 0.5).round() as i32,
                );
                if self.world.check_build_placement(PlayerId::PLAYER1, bkind, tile) == 0 {
                    let builders = self.selected_own_villagers();
                    if !builders.is_empty() {
                        self.pending_commands.push((
                            PlayerId::PLAYER1,
                            Command::Build {
                                builders,
                                kind: bkind,
                                tile,
                            },
                        ));
                        self.ripples.push(ClickRipple {
                            world_pos: Vec2::new(
                                tile.0 as f32 + fp.0 as f32 * 0.5,
                                tile.1 as f32 + fp.1 as f32 * 0.5,
                            ),
                            color: Color32::from_rgb(100, 230, 120),
                            ttl: 0.45,
                        });
                    }
                    // A Town Center always ends placement (`command_place_object`).
                    if !keep_placing || bkind == UnitKind::TownCenter {
                        self.build_mode = None;
                        self.build_menu_open = false;
                    }
                } else {
                    self.set_notice("Requires flat, unobstructed ground");
                }
                return;
            }

            if self.attack_ground_mode {
                let units = self.selected_attack_ground_units();
                if !units.is_empty() {
                    self.pending_commands.push((
                        PlayerId::PLAYER1,
                        Command::AttackGround { units, target: wp },
                    ));
                    self.ripples.push(ClickRipple {
                        world_pos: wp,
                        color: Color32::from_rgb(255, 150, 40),
                        ttl: 0.5,
                    });
                }
                self.attack_ground_mode = false;
                return;
            }
            if self.attack_move_mode {
                let units = self.selected_own_mobile();
                if !units.is_empty() {
                    self.pending_commands.push((
                        PlayerId::PLAYER1,
                        Command::AttackMove { units, target: wp },
                    ));
                    self.ripples.push(ClickRipple {
                        world_pos: wp,
                        color: Color32::from_rgb(240, 80, 70),
                        ttl: 0.5,
                    });
                }
                self.attack_move_mode = false;
                self.attack_ground_mode = false;
                return;
            }
        }

        if !self.suppress_next_primary_click
            && response.clicked_by(egui::PointerButton::Primary)
            && let Some(sp) = pointer_pos
        {
            let wp = screen_to_world_elev(sp, &self.camera, viewport, &self.world.map);
            let now = ctx.input(|i| i.time);
            let picked = self.pick_entity_at(wp, viewport, sp);
            if let Some(pid) = picked {
                let is_double =
                    self.last_click_entity == Some(pid) && (now - self.last_click_time) < 0.35;
                self.last_click_entity = Some(pid);
                self.last_click_time = now;

                if is_double
                    && let Some(ent) = self.world.entity(pid)
                    && ent.owner == PlayerId::PLAYER1
                    && ent.kind.is_mobile()
                {
                    let target_kind = ent.kind;
                    self.selection = self
                        .world
                        .entities
                        .iter()
                        .filter(|e| {
                            e.owner == PlayerId::PLAYER1
                                && e.kind == target_kind
                                && !e.is_dying()
                                && viewport.contains(world_to_screen_elev(
                                    e.pos,
                                    self.world.map.elevation_at_world(e.pos),
                                    &self.camera,
                                    viewport,
                                ))
                        })
                        .map(|e| e.id)
                        .collect();
                } else if shift {
                    if let Some(pos_idx) = self.selection.iter().position(|&id| id == pid) {
                        self.selection.remove(pos_idx);
                    } else {
                        self.selection.push(pid);
                    }
                } else {
                    self.selection = vec![pid];
                }
            } else if !shift {
                self.selection.clear();
                self.last_click_entity = None;
            }
        }

        if !self.suppress_next_primary_click
            && response.drag_started_by(egui::PointerButton::Primary)
            && self.build_mode.is_none()
            && !self.attack_move_mode
            && !self.attack_ground_mode
        {
            self.drag_start = pointer_pos;
        }
        if !self.suppress_next_primary_click
            && response.drag_stopped_by(egui::PointerButton::Primary)
            && let (Some(start), Some(end)) = (self.drag_start.take(), pointer_pos)
        {
            let rect = Rect::from_two_pos(start, end);
            if rect.width() > 6.0 || rect.height() > 6.0 {
                let mut boxed_mobile = Vec::new();
                let mut boxed_any = Vec::new();
                for e in &self.world.entities {
                    if e.owner != PlayerId::PLAYER1 || e.is_dying() {
                        continue;
                    }
                    let elev = self.world.map.elevation_at_world(e.pos);
                    let scr = world_to_screen_elev(e.pos, elev, &self.camera, viewport);
                    if rect.contains(scr) {
                        if e.kind.is_mobile() {
                            boxed_mobile.push(e.id);
                        }
                        boxed_any.push(e.id);
                    }
                }
                let chosen = if !boxed_mobile.is_empty() {
                    boxed_mobile
                } else {
                    boxed_any
                };
                if shift {
                    for id in chosen {
                        if !self.selection.contains(&id) {
                            self.selection.push(id);
                        }
                    }
                } else {
                    self.selection = chosen;
                }
            }
        }
        if self.suppress_next_primary_click
            && !ctx.input(|i| i.pointer.button_down(egui::PointerButton::Primary))
        {
            self.suppress_next_primary_click = false;
        }

        // Instant mouse-down handling for right-click orders (zero micro drop / zero release lag)
        if response.hovered()
            && ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Secondary))
        {
            if self.build_mode.is_some() || self.attack_move_mode || self.attack_ground_mode {
                self.build_mode = None;
                self.attack_move_mode = false;
                self.attack_ground_mode = false;
                return;
            }
            let Some(sp) = pointer_pos else {
                return;
            };
            let wp = screen_to_world_elev(sp, &self.camera, viewport, &self.world.map);

            if let Some(bld) = self.selected_own_building() {
                self.pending_commands.push((
                    PlayerId::PLAYER1,
                    Command::SetRally {
                        building: bld.id,
                        target: wp,
                    },
                ));
                self.ripples.push(ClickRipple {
                    world_pos: wp,
                    color: Color32::from_rgb(120, 210, 255),
                    ttl: 0.45,
                });
                return;
            }

            let mobile = self.selected_own_mobile();
            if mobile.is_empty() {
                return;
            }
            let villagers = self.selected_own_villagers();

            if let Some(tid) = self.pick_entity_at(wp, viewport, sp)
                && let Some(target_ent) = self.world.entity(tid)
            {
                if self.world.is_hostile(PlayerId::PLAYER1, target_ent.owner)
                    && target_ent.is_alive_combat_target()
                {
                    self.pending_commands.push((
                        PlayerId::PLAYER1,
                        Command::AttackUnit {
                            units: mobile,
                            target: tid,
                        },
                    ));
                    self.target_flashes.push(TargetFlash {
                        entity_id: tid,
                        color: Color32::from_rgb(245, 70, 60),
                        ttl: 0.45,
                    });
                    self.ripples.push(ClickRipple {
                        world_pos: target_ent.pos,
                        color: Color32::from_rgb(245, 70, 60),
                        ttl: 0.45,
                    });
                    return;
                }
                // Priests: heal an own or allied wounded unit (`TRIBE_Action_Heal`).
                let priests: Vec<EntityId> = mobile
                    .iter()
                    .copied()
                    .filter(|&u| self.world.entity(u).is_some_and(|e| e.kind == UnitKind::Priest) && u != tid)
                    .collect();
                if !priests.is_empty()
                    && self.world.is_ally(PlayerId::PLAYER1, target_ent.owner)
                    && target_ent.kind.is_mobile()
                    && target_ent.is_alive_combat_target()
                    && target_ent.hp < target_ent.max_hp
                {
                    self.pending_commands.push((PlayerId::PLAYER1, Command::Heal { units: priests, target: tid }));
                    let color = Color32::from_rgb(120, 230, 255);
                    self.target_flashes.push(TargetFlash { entity_id: tid, color, ttl: 0.45 });
                    self.ripples.push(ClickRipple { world_pos: target_ent.pos, color, ttl: 0.45 });
                    return;
                }
                // `TRIBE_Task_List::get_target_task`, per villager: a carrier whose load this
                // building takes drops it off; then an own foundation is built; then a
                // damaged own building (not a farm) is repaired.
                if target_ent.owner == PlayerId::PLAYER1 && target_ent.kind.is_building() && !villagers.is_empty() {
                    let carriers: Vec<EntityId> = if target_ent.is_completed() {
                        villagers
                            .iter()
                            .copied()
                            .filter(|&vid| {
                                self.world.entity(vid).is_some_and(|v| {
                                    v.carry_amount > 0.0
                                        && v.carry_type.is_some_and(|rt| {
                                            target_ent.kind.accepts_dropoff(rt, v.carry_from_hunt)
                                        })
                                })
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    let workable = !target_ent.is_completed()
                        || (target_ent.hp < target_ent.max_hp && target_ent.kind != UnitKind::Farm);
                    let workers: Vec<EntityId> = if workable {
                        villagers.iter().copied().filter(|v| !carriers.contains(v)).collect()
                    } else {
                        Vec::new()
                    };
                    if !carriers.is_empty() || !workers.is_empty() {
                        if !carriers.is_empty() {
                            self.pending_commands.push((
                                PlayerId::PLAYER1,
                                Command::DropOff { units: carriers.clone(), dropoff: tid },
                            ));
                        }
                        if !workers.is_empty() {
                            self.pending_commands.push((
                                PlayerId::PLAYER1,
                                Command::RepairOrBuild { builders: workers.clone(), target: tid },
                            ));
                        }
                        let color = if workers.is_empty() { Color32::WHITE } else { Color32::from_rgb(100, 230, 120) };
                        self.target_flashes.push(TargetFlash { entity_id: tid, color, ttl: 0.45 });
                        self.ripples.push(ClickRipple { world_pos: target_ent.pos, color, ttl: 0.45 });
                        return;
                    }
                }
                // Soldiers attack a live animal (the attack task has no class limit);
                // villagers in the same selection hunt it.
                if target_ent.kind.is_wildlife() && target_ent.is_alive_combat_target() {
                    let soldiers: Vec<EntityId> =
                        mobile.iter().copied().filter(|u| !villagers.contains(u)).collect();
                    if !soldiers.is_empty() {
                        self.pending_commands
                            .push((PlayerId::PLAYER1, Command::AttackUnit { units: soldiers, target: tid }));
                        if villagers.is_empty() {
                            let color = Color32::from_rgb(245, 70, 60);
                            self.target_flashes.push(TargetFlash { entity_id: tid, color, ttl: 0.45 });
                            self.ripples.push(ClickRipple { world_pos: target_ent.pos, color, ttl: 0.45 });
                            return;
                        }
                    }
                }
                if target_ent.kind.resource_yield().is_some()
                    && !villagers.is_empty()
                    && (target_ent.kind != UnitKind::Farm || target_ent.owner == PlayerId::PLAYER1)
                {
                    self.pending_commands.push((
                        PlayerId::PLAYER1,
                        Command::Gather {
                            units: villagers,
                            target: tid,
                        },
                    ));
                    self.target_flashes.push(TargetFlash {
                        entity_id: tid,
                        color: Color32::from_rgb(245, 210, 75),
                        ttl: 0.45,
                    });
                    self.ripples.push(ClickRipple {
                        world_pos: target_ent.pos,
                        color: Color32::from_rgb(245, 210, 75),
                        ttl: 0.45,
                    });
                    return;
                }
                if target_ent.kind == UnitKind::Lion && target_ent.is_alive_combat_target() {
                    self.pending_commands.push((
                        PlayerId::PLAYER1,
                        Command::AttackUnit {
                            units: mobile,
                            target: tid,
                        },
                    ));
                    self.target_flashes.push(TargetFlash {
                        entity_id: tid,
                        color: Color32::from_rgb(245, 70, 60),
                        ttl: 0.45,
                    });
                    self.ripples.push(ClickRipple {
                        world_pos: target_ent.pos,
                        color: Color32::from_rgb(245, 70, 60),
                        ttl: 0.45,
                    });
                    return;
                }
            }

            self.pending_commands.push((
                PlayerId::PLAYER1,
                Command::Move {
                    units: mobile,
                    target: wp,
                },
            ));
            self.ripples.push(ClickRipple {
                world_pos: wp,
                color: Color32::from_rgb(85, 235, 110),
                ttl: 0.45,
            });
        }
    }

    fn resolve_entity_layers(
        &mut self,
        e: &Entity,
        render_facing: f32,
        render_anim_time: f32,
    ) -> Vec<(AtlasRegion, i16, i16)> {
        let pcolor = if e.owner.is_gaia() {
            0
        } else {
            self.world.player(e.owner).color_idx
        };

        if let Some(assets) = &self.assets {
            // 1. Buildings under construction render scaffolding SLP with 4 progress frames.
            // A destroyed foundation shows its rubble like any dead building (its death
            // sprite), not the scaffolding: it is not placed again.
            if e.kind.is_building() && !e.is_completed() && !e.is_dying() && !e.is_skeleton_corpse {
                let st = self.world.stats_for(e.owner).get(e.kind);
                if st.construction_graphic >= 0 {
                    let layers = assets.resolve_graphic(st.construction_graphic);
                    if let Some(layer) = layers.first() {
                        let slp_frames = self.atlas.slp_frame_count(Some(assets), layer.slp_id);
                        let frame = ((e.build_progress * slp_frames as f32) as usize)
                            .min(slp_frames.saturating_sub(1));
                        let key = AtlasKey {
                            slp_id: layer.slp_id,
                            frame: frame as u16,
                            player_color: pcolor,
                            flip_x: false,
                        };
                        if let Some(reg) =
                            self.atlas.get_or_load(key, Some(assets), Some(e.kind), None)
                        {
                            return vec![(reg, layer.offset_x, layer.offset_y)];
                        }
                    }
                }
            }

            let (gid, playback) = self.pick_entity_graphic_id(e);
            let layers = assets.resolve_graphic(gid);
            let mut resolved = Vec::with_capacity(layers.len());
            let damaged_building =
                e.kind.is_building() && e.is_completed() && e.hp < e.max_hp * 0.68;

            for (li, layer) in layers.into_iter().enumerate() {
                if layer.is_damage_flame && !damaged_building {
                    continue;
                }
                let slp_frames = self.atlas.slp_frame_count(Some(assets), layer.slp_id);
                let fc = (layer.frame_count as usize).max(1);
                let prev_oct = self.visual_octants.get(&e.id).copied();
                let (angle_idx, flip_x, oct) = if e.kind.is_wall() && e.is_completed() {
                    // `TRIBE_Building_Object::connect` picks the wall's facet. This view is
                    // the original's turned 90° (screen x = x - y here, x + y there), so an
                    // east-west wall shows the original's north-south frame and back.
                    let f = match e.wall_facet {
                        0 => 1,
                        1 => 0,
                        f => f as usize,
                    };
                    (f.min(layer.angle_count.max(1) as usize - 1), false, 0)
                } else if e.kind.is_building() {
                    // `TRIBE_Building_Object::facet`: the age look (`building_facet`).
                    ((e.bldg_facet as usize).min(layer.angle_count.max(1) as usize - 1), false, 0)
                } else {
                    angle_to_slp_facet_hysteresis(
                        render_facing,
                        prev_oct,
                        layer.angle_count,
                        layer.mirroring_mode,
                    )
                };
                if li == 0 && layer.angle_count > 1 && !e.kind.is_building() {
                    self.visual_octants.insert(e.id, oct);
                }
                let frame_in_angle = match playback {
                    AnimPlayback::Loop => {
                        ((render_anim_time / layer.frame_duration.max(0.05)) as usize) % fc
                    }
                    AnimPlayback::At(t) => ((t / layer.frame_duration.max(0.05)) as usize) % fc,
                    AnimPlayback::HoldLast(elapsed) => {
                        let f = (elapsed / layer.frame_duration.max(0.06)) as usize;
                        f.min(fc.saturating_sub(1))
                    }
                    AnimPlayback::Progress(t) => {
                        let idx = (t.clamp(0.0, 0.999) * fc as f32) as usize;
                        idx.min(fc.saturating_sub(1))
                    }
                };
                let mut frame = angle_idx * fc + frame_in_angle;
                if frame >= slp_frames {
                    frame %= slp_frames.max(1);
                }
                let key = AtlasKey {
                    slp_id: layer.slp_id,
                    frame: frame as u16,
                    player_color: pcolor,
                    flip_x,
                };
                if let Some(reg) =
                    self.atlas.get_or_load(key, Some(assets), Some(e.kind), None)
                {
                    resolved.push((reg, layer.offset_x, layer.offset_y));
                }
            }
            if !resolved.is_empty() {
                return resolved;
            }
        }

        let reg = self.atlas.get_procedural_unit(e.kind, pcolor);
        vec![(reg, 0, 0)]
    }

    /// Standing sprite (first frame of every layer) of a building player 1 would place now.
    /// The placement ghost's layers. `facet` is a wall's facet (`connect`), turned like a
    /// built wall's, or another building's `building_facet` (its age look).
    fn building_ghost_layers(&mut self, kind: UnitKind, facet: u8) -> Vec<(AtlasRegion, i16, i16)> {
        let p = self.world.player(PlayerId::PLAYER1);
        let (civ, age, pcolor) = (p.civ, p.age, p.color_idx);
        if let Some(assets) = &self.assets {
            let _ = (civ, age);
            let gid = self.building_gid(PlayerId::PLAYER1, kind);
            let mut out = Vec::new();
            for layer in assets.resolve_graphic(gid) {
                if layer.is_damage_flame {
                    continue;
                }
                let frame = if kind.is_wall() {
                    let f = match facet {
                        0 => 1,
                        1 => 0,
                        f => f as usize,
                    };
                    f.min(layer.angle_count.max(1) as usize - 1) * (layer.frame_count as usize).max(1)
                } else {
                    (facet as usize).min(layer.angle_count.max(1) as usize - 1) * (layer.frame_count as usize).max(1)
                };
                let key = AtlasKey { slp_id: layer.slp_id, frame: frame as u16, player_color: pcolor, flip_x: false };
                if let Some(reg) = self.atlas.get_or_load(key, Some(assets), Some(kind), None) {
                    out.push((reg, layer.offset_x, layer.offset_y));
                }
            }
            if !out.is_empty() {
                return out;
            }
        }
        vec![(self.atlas.get_procedural_unit(kind, pcolor), 0, 0)]
    }

    /// A building's standing graphic: the owner's current master (age techs copy the
    /// later masters into it, `RGE_Player::copy_obj`); the per-age table without a DAT.
    fn building_gid(&self, owner: PlayerId, kind: UnitKind) -> i16 {
        if self.world.has_tech_tree() {
            return self.world.stats_for(owner).get(kind).standing_graphic;
        }
        let p = self.world.player(owner);
        self.world.stats.building_graphic(p.civ, kind, p.age)
    }

    fn pick_entity_graphic_id(&self, e: &Entity) -> (i16, AnimPlayback) {
        if e.is_carcass {
            let dg = self.world.stats_for(e.owner).get(e.kind).dying_graphic;
            return (
                if dg >= 0 {
                    dg
                } else {
                    self.world.stats_for(e.owner).get(e.kind).standing_graphic
                },
                AnimPlayback::HoldLast(e.death_timer),
            );
        }
        if e.is_skeleton_corpse {
            let cg = self.world.stats_for(e.owner).get(e.kind).carcass_graphic;
            return (
                if cg >= 0 {
                    cg
                } else {
                    self.world.stats_for(e.owner).get(e.kind).standing_graphic
                },
                AnimPlayback::Progress((e.death_timer / 16.0).clamp(0.0, 0.999)),
            );
        }
        if e.is_dying() {
            let dg = self.world.stats_for(e.owner).get(e.kind).dying_graphic;
            return (
                if dg >= 0 {
                    dg
                } else {
                    self.world.stats_for(e.owner).get(e.kind).standing_graphic
                },
                AnimPlayback::HoldLast(e.death_timer),
            );
        }
        if e.kind == UnitKind::Tree {
            if e.is_felled {
                return (self.world.stats.felled_tree_graphic, AnimPlayback::Loop);
            }
            let vars = &self.world.stats.tree_variant_graphics;
            let gid = vars[(e.variant as usize) % vars.len()];
            return (gid, AnimPlayback::Loop);
        }
        if e.kind == UnitKind::Villager {
            // Attacking (`RGE_Action_Attack`): its master's fight sprite from each blow,
            // looped while it fights, like any melee unit.
            if matches!(e.state, EntityState::AttackUnit(_) | EntityState::AttackGround { .. })
                && let Some(t) = e.fight_t
            {
                let g = self.world.master_attack_graphic(e.owner, World::master_id(e));
                if g >= 0 {
                    return (g, AnimPlayback::At(t));
                }
            }
            let vg = self.world.stats.villager_graphics(e.villager_role);
            let gid = match e.villager_action {
                VillagerAction::Idle => {
                    if e.is_idle() && e.vel.length_squared() > 0.04 {
                        vg.walking
                    } else {
                        vg.standing
                    }
                }
                VillagerAction::Walking => vg.walking,
                // The hunter's fight sprite runs from the throw it started (`fight_t`);
                // between throws it shows the wait (standing) sprite.
                VillagerAction::Proceeding if e.villager_role == VillagerRole::Hunter => {
                    let cycle = self.world.fight_timing(e.owner, VillagerRole::Hunter.dat_id()).1;
                    return match e.fight_t {
                        Some(t) if t < cycle || cycle <= 0.0 => (vg.proceeding, AnimPlayback::At(t)),
                        _ => (vg.standing, AnimPlayback::Loop),
                    };
                }
                VillagerAction::Proceeding => vg.proceeding,
                VillagerAction::Working => vg.working,
                VillagerAction::Carrying => vg.carrying,
            };
            return (gid, AnimPlayback::Loop);
        }

        if e.kind.is_artifact() {
            let gid = self.world.stats.artifact_graphic(e.kind, e.variant, e.owner.is_gaia());
            return (gid, AnimPlayback::Loop);
        }
        if e.kind.is_building() {
            return (self.building_gid(e.owner, e.kind), AnimPlayback::Loop);
        }

        let st = self.world.stats_for(e.owner).get(e.kind);
        let moving = e.vel.length_squared() > 0.04 || e.pos.distance_squared(e.prev_pos) > 1e-5;
        // `RGE_Action_Attack`: the fight sprite starts with each attack (`fight_t`); a
        // missile unit shows it once and then its wait sprite, a melee unit keeps
        // looping it while it fights.
        if let Some(t) = e.fight_t
            && st.attack_graphic >= 0
        {
            let cycle = self.world.fight_timing(e.owner, e.kind.dat_id()).1;
            if !st.is_ranged || t < cycle || cycle <= 0.0 {
                return (st.attack_graphic, AnimPlayback::At(t));
            }
        }
        let running = st.running_graphic >= 0
            && ((e.kind == UnitKind::Gazelle && e.flee_cooldown > 0.0)
                || (e.kind == UnitKind::Lion && e.wildlife_aggro.is_some()));
        if moving && running {
            (st.running_graphic, AnimPlayback::Loop)
        } else if moving && st.walking_graphic >= 0 {
            (st.walking_graphic, AnimPlayback::Loop)
        } else {
            (st.standing_graphic, AnimPlayback::Loop)
        }
    }

    fn render_world(&mut self, ui: &mut egui::Ui, viewport: Rect, alpha: f32) {
        let mut instances: Vec<SpriteInstance> = Vec::with_capacity(4096);
        let mut batches: Vec<BatchDraw> = Vec::new();
        let push_sprite = |instances: &mut Vec<SpriteInstance>,
                           batches: &mut Vec<BatchDraw>,
                           reg: AtlasRegion,
                           dst_rect: [f32; 4],
                           tint: [f32; 4]| {
            let idx = instances.len() as u32;
            instances.push(SpriteInstance {
                dst_rect,
                uv_rect: reg.uv_rect,
                tint,
            });
            if let Some(last) = batches.last_mut()
                && last.page == reg.page
                && last.range.end == idx
            {
                last.range.end = idx + 1;
            } else {
                batches.push(BatchDraw {
                    page: reg.page,
                    range: idx..idx + 1,
                });
            }
        };

        let (min_tx, max_tx, min_ty, max_ty) = visible_tile_bounds(
            &self.camera,
            viewport,
            self.world.map.width,
            self.world.map.height,
        );

        // 1. Terrain pass (elevated 3D tiles, strictly using flat 0..9 / 0..4 or exact slope index)
        for ty in min_ty..=max_ty {
            for tx in min_tx..=max_tx {
                let fog = if self.reveal_map {
                    FogState::Visible
                } else {
                    self.fog_at(tx, ty)
                };
                if fog == FogState::Unexplored {
                    continue;
                }
                let tidx = ty as usize * self.world.map.width + tx as usize;
                let tkind = self.world.map.terrain[tidx];
                let variant = self.world.map.tile_variant[tidx] as usize;
                let (base_h, elev_idx, y_shift) = self.world.map.tile_slope_info(tx, ty);

                let reg = if let Some(assets) = &self.assets {
                    let tid = tkind.dat_terrain_id();
                    let frame = if elev_idx == 0 {
                        let (start, cnt) = assets.terrain_flat_frames(tid);
                        start + (variant % cnt)
                    } else {
                        assets
                            .terrain_slope_frame(tid, elev_idx)
                            .unwrap_or_else(|| assets.terrain_flat_frames(tid).0)
                    };
                    let key = AtlasKey {
                        slp_id: tkind.slp_id(),
                        frame: frame as u16,
                        player_color: 0,
                        flip_x: false,
                    };
                    self.atlas
                        .get_or_load(key, Some(assets), None, Some(tkind))
                        .unwrap_or_else(|| self.atlas.get_procedural_terrain(tkind))
                } else {
                    self.atlas.get_procedural_terrain(tkind)
                };

                let top_scr = world_to_screen_elev(
                    Vec2::new(tx as f32, ty as f32),
                    base_h as f32,
                    &self.camera,
                    viewport,
                );
                let dst_x = (top_scr.x - viewport.min.x) - 32.0 * self.camera.zoom;
                let dst_y = (top_scr.y - viewport.min.y) + (y_shift as f32) * self.camera.zoom;
                let dst_w = reg.width as f32 * self.camera.zoom;
                let dst_h = reg.height as f32 * self.camera.zoom;

                let tint = if fog == FogState::Visible {
                    [1.0, 1.0, 1.0, 1.0]
                } else {
                    [0.46, 0.46, 0.54, 1.0]
                };
                push_sprite(
                    &mut instances,
                    &mut batches,
                    reg,
                    [dst_x, dst_y, dst_w, dst_h],
                    tint,
                );
            }
        }

        // 2. Collect & depth-sort visible entities
        let mut draw_list: Vec<(usize, Vec2, f32, FogState, f32)> =
            Vec::with_capacity(self.world.entities.len());
        for (idx, e) in self.world.entities.iter().enumerate() {
            let pos = e.prev_pos.lerp(e.pos, alpha);
            let elev = self.world.map.elevation_at_world(pos);
            let scr = world_to_screen_elev(pos, elev, &self.camera, viewport);
            if scr.x < viewport.min.x - 180.0
                || scr.x > viewport.max.x + 180.0
                || scr.y < viewport.min.y - 180.0
                || scr.y > viewport.max.y + 180.0
            {
                continue;
            }
            let fog = if self.reveal_map || self.is_viewer(e.owner) {
                FogState::Visible
            } else {
                self.fog_at(pos.x as i32, pos.y as i32)
            };
            let visible = self.is_viewer(e.owner) || self.shown_in_fog(e);
            if visible {
                let depth = pos.x
                    + pos.y
                    + if e.kind == UnitKind::Farm
                        || e.is_carcass
                        || e.is_skeleton_corpse
                        || e.is_felled
                    {
                        -0.7
                    } else {
                        0.0
                    };
                draw_list.push((idx, pos, elev, fog, depth));
            }
        }
        draw_list.sort_by(|a, b| a.4.total_cmp(&b.4));

        // 3. Emit multi-layer entity sprites (building body + player banners + smoke)
        let mut drawn_overlays: Vec<(usize, Vec2, f32, FogState)> =
            Vec::with_capacity(draw_list.len());
        let entity_snapshot: Vec<Entity> = draw_list
            .iter()
            .map(|(i, _, _, _, _)| self.world.entities[*i].clone())
            .collect();

        for (&(idx, pos, elev, fog, _), ent) in draw_list.iter().zip(entity_snapshot.iter()) {
            let render_facing = lerp_angle(ent.prev_facing, ent.facing_angle, alpha);
            let render_anim_time =
                ent.prev_anim_time + (ent.anim_time - ent.prev_anim_time) * alpha;
            let layers = self.resolve_entity_layers(ent, render_facing, render_anim_time);
            if layers.is_empty() {
                continue;
            }
            let scr = world_to_screen_elev(pos, elev, &self.camera, viewport);
            let mut tint = if fog == FogState::Visible {
                [1.0, 1.0, 1.0, 1.0]
            } else {
                [0.48, 0.48, 0.56, 1.0]
            };
            if ent.hit_flash > 0.05 {
                tint[1] *= 1.0 - ent.hit_flash * 0.55;
                tint[2] *= 1.0 - ent.hit_flash * 0.55;
            }
            if ent.is_skeleton_corpse {
                if ent.death_timer > 13.0 {
                    tint[3] *= ((16.0 - ent.death_timer) / 3.0).clamp(0.0, 1.0);
                }
            } else if ent.is_dying()
                && !matches!(
                    ent.kind,
                    UnitKind::Gazelle | UnitKind::Elephant | UnitKind::Lion
                )
            {
                tint[3] *= (1.0 - ent.death_timer / 1.5).clamp(0.15, 1.0);
            }

            for (reg, ox, oy) in layers {
                let dst_x = (scr.x - viewport.min.x)
                    + (ox as f32 - reg.hotspot_x as f32) * self.camera.zoom;
                let dst_y = (scr.y - viewport.min.y)
                    + (oy as f32 - reg.hotspot_y as f32) * self.camera.zoom;
                let dst_w = reg.width as f32 * self.camera.zoom;
                let dst_h = reg.height as f32 * self.camera.zoom;

                push_sprite(
                    &mut instances,
                    &mut batches,
                    reg,
                    [dst_x, dst_y, dst_w, dst_h],
                    tint,
                );
            }
            drawn_overlays.push((idx, pos, elev, fog));
        }

        // 3b. Placement ghost: the building's own sprite at the cursor (the original draws
        // the standing frame of the building to be placed, tinted when it can't go there).
        if let Some(bkind) = self.build_mode
            && let Some(pointer) = ui.ctx().pointer_hover_pos()
            && viewport.contains(pointer)
        {
            let wp = screen_to_world_elev(pointer, &self.camera, viewport, &self.world.map);
            let fp = bkind.footprint();
            // Walls: `draw_wall_outline` draws each tile with its own facet.
            let tiles = if bkind.is_wall() {
                let end = (wp.x.floor() as i32, wp.y.floor() as i32);
                World::wall_line_outline(self.wall_drag_start.unwrap_or(end), end)
            } else {
                vec![(
                    (
                        (wp.x - fp.0 as f32 * 0.5).round() as i32,
                        (wp.y - fp.1 as f32 * 0.5).round() as i32,
                    ),
                    // `TRIBE_Master_Building_Object::draw`: the master's building_facet.
                    self.world.master_building_facet(PlayerId::PLAYER1, bkind),
                )]
            };
            for (tile, facet) in tiles {
                let layers = self.building_ghost_layers(bkind, facet);
                let valid = self.world.check_build_placement(PlayerId::PLAYER1, bkind, tile) == 0;
                let pos = Vec2::new(tile.0 as f32 + fp.0 as f32 * 0.5, tile.1 as f32 + fp.1 as f32 * 0.5);
                let elev = self.world.map.elevation_at_world(pos);
                let scr = world_to_screen_elev(pos, elev, &self.camera, viewport);
                let tint = if valid { [1.0, 1.0, 1.0, 0.7] } else { [1.0, 0.35, 0.35, 0.7] };
                for &(reg, ox, oy) in &layers {
                    let dst_x = (scr.x - viewport.min.x)
                        + (ox as f32 - reg.hotspot_x as f32) * self.camera.zoom;
                    let dst_y = (scr.y - viewport.min.y)
                        + (oy as f32 - reg.hotspot_y as f32) * self.camera.zoom;
                    let dst_w = reg.width as f32 * self.camera.zoom;
                    let dst_h = reg.height as f32 * self.camera.zoom;
                    push_sprite(&mut instances, &mut batches, reg, [dst_x, dst_y, dst_w, dst_h], tint);
                }
            }
        }

        // 3c. Watching: the building an order places, as its ghost.
        for (p, bkind, tile, alpha) in self.director.ghosts() {
            let facet = self.world.master_building_facet(p, bkind);
            let layers = self.building_ghost_layers(bkind, facet);
            let fp = bkind.footprint();
            let pos = Vec2::new(tile.0 as f32 + fp.0 as f32 * 0.5, tile.1 as f32 + fp.1 as f32 * 0.5);
            let elev = self.world.map.elevation_at_world(pos);
            let scr = world_to_screen_elev(pos, elev, &self.camera, viewport);
            for &(reg, ox, oy) in &layers {
                let dst_x = (scr.x - viewport.min.x) + (ox as f32 - reg.hotspot_x as f32) * self.camera.zoom;
                let dst_y = (scr.y - viewport.min.y) + (oy as f32 - reg.hotspot_y as f32) * self.camera.zoom;
                let dst_w = reg.width as f32 * self.camera.zoom;
                let dst_h = reg.height as f32 * self.camera.zoom;
                push_sprite(&mut instances, &mut batches, reg, [dst_x, dst_y, dst_w, dst_h], [0.75, 1.0, 0.75, alpha]);
            }
        }

        // 4. Missiles: the missile master's sprite, facet by flight direction, drawn at
        // its height (`world_z`, 16 px per unit like the original's half tile height).
        for pr in &self.world.projectiles {
            let pos = pr.prev_pos.lerp(pr.pos, alpha);
            let z = pr.prev_z + (pr.z - pr.prev_z) * alpha;
            let fog = if self.reveal_map {
                FogState::Visible
            } else {
                self.fog_at(pos.x as i32, pos.y as i32)
            };
            if fog != FogState::Visible {
                continue;
            }
            let elev = self.world.map.elevation_at_world(pos);
            let scr = world_to_screen_elev(pos, elev, &self.camera, viewport);
            let lift = z * ELEV_PX * self.camera.zoom;
            let mut drawn = false;
            if let Some(assets) = &self.assets
                && pr.graphic >= 0
            {
                // Delta layers ("... shad") are the shadow, drawn on the ground first.
                let mut layers = assets.resolve_graphic(pr.graphic);
                layers.reverse();
                for layer in layers {
                    let lift = if layer.graphic_id as i16 == pr.graphic { lift } else { 0.0 };
                    let fc = (layer.frame_count as usize).max(1);
                    let (facet, flip_x) =
                        angle_to_facet_n(pr.angle, layer.angle_count, layer.mirroring_mode);
                    let slp_frames = self.atlas.slp_frame_count(Some(assets), layer.slp_id);
                    let f_in = ((pr.age / layer.frame_duration.max(0.05)) as usize) % fc;
                    let mut frame = facet * fc + f_in;
                    if frame >= slp_frames {
                        frame %= slp_frames.max(1);
                    }
                    let key = AtlasKey { slp_id: layer.slp_id, frame: frame as u16, player_color: 0, flip_x };
                    if let Some(reg) = self.atlas.get_or_load(key, Some(assets), None, None) {
                        let (w, h) = (reg.width as f32 * self.camera.zoom, reg.height as f32 * self.camera.zoom);
                        let (ax, ay) = (reg.hotspot_x as f32 * self.camera.zoom, reg.hotspot_y as f32 * self.camera.zoom);
                        push_sprite(
                            &mut instances,
                            &mut batches,
                            reg,
                            [
                                (scr.x - viewport.min.x) - ax + layer.offset_x as f32 * self.camera.zoom,
                                (scr.y - viewport.min.y) - ay - lift + layer.offset_y as f32 * self.camera.zoom,
                                w,
                                h,
                            ],
                            [1.0, 1.0, 1.0, 1.0],
                        );
                        drawn = true;
                    }
                }
            }
            if drawn {
                continue;
            }
            let reg = if let Some(assets) = &self.assets {
                let key = AtlasKey { slp_id: pr.slp_id, frame: 0, player_color: 0, flip_x: false };
                self.atlas
                    .get_or_load(key, Some(assets), Some(UnitKind::Slinger), None)
                    .unwrap_or(self.atlas.solid_region)
            } else {
                self.atlas.solid_region
            };
            let (w, h) = if reg.width > 1 {
                (reg.width as f32 * self.camera.zoom, reg.height as f32 * self.camera.zoom)
            } else {
                (6.0 * self.camera.zoom, 6.0 * self.camera.zoom)
            };
            push_sprite(
                &mut instances,
                &mut batches,
                reg,
                [(scr.x - viewport.min.x) - w * 0.5, (scr.y - viewport.min.y) - h * 0.5 - lift, w, h],
                [1.0, 0.95, 0.75, 1.0],
            );
        }

        // 5. Submit wgpu instanced draw callback
        let uploads = std::mem::take(&mut self.atlas.pending_uploads);
        let cb = SpriteBatchCallback {
            viewport_size: [viewport.width(), viewport.height()],
            total_pages: self.atlas.page_count(),
            instances,
            batches,
            uploads: Mutex::new(uploads),
        };
        let painter = ui.painter_at(viewport);
        painter.add(egui_wgpu::Callback::new_paint_callback(viewport, cb));

        // 6. Overlay isometric ground selection squares, gather highlights, health bars & click ripples
        let active_gather_targets: HashSet<EntityId> = self
            .selection
            .iter()
            .filter_map(|&sid| self.world.entity(sid))
            .filter(|e| e.owner == PlayerId::PLAYER1 && !e.is_dying())
            .filter_map(|e| match e.state {
                EntityState::Gather { target, .. } => Some(target),
                EntityState::ReturnResource {
                    return_to: Some(target),
                    ..
                } => Some(target),
                _ => None,
            })
            .collect();

        for &(idx, pos, elev, fog) in &drawn_overlays {
            if fog != FogState::Visible {
                continue;
            }
            let e = &self.world.entities[idx];
            if e.is_dying() || e.is_skeleton_corpse {
                continue;
            }
            let selected = self.selection.contains(&e.id);
            let scr = world_to_screen_elev(pos, elev, &self.camera, viewport);
            // `RGE_Static_Object::draw_frame`: a selected own object shows its group number.
            if selected
                && e.owner == PlayerId::PLAYER1
                && let Some(g) = (1..10).find(|&g| self.control_groups[g].contains(&e.id))
            {
                painter.text(
                    scr + egui::vec2(-10.0, -6.0),
                    egui::Align2::CENTER_CENTER,
                    g.to_string(),
                    egui::FontId::proportional(12.0),
                    Color32::WHITE,
                );
            }

            if selected {
                if e.kind.is_building() {
                    draw_building_square(
                        &painter,
                        &self.world.map,
                        e.building_tile,
                        e.kind.footprint(),
                        &self.camera,
                        viewport,
                        Stroke::new(1.8_f32, Color32::WHITE),
                    );
                } else {
                    let ring_col = if e.owner == PlayerId::PLAYER1 {
                        Color32::from_rgb(100, 245, 110)
                    } else if self.world.is_hostile(PlayerId::PLAYER1, e.owner) {
                        Color32::from_rgb(245, 90, 80)
                    } else {
                        Color32::from_rgb(240, 215, 95)
                    };
                    draw_iso_square(
                        &painter,
                        &self.world.map,
                        pos,
                        entity_square_half(e.kind),
                        &self.camera,
                        viewport,
                        Stroke::new(1.6_f32, ring_col),
                    );
                }
            } else if active_gather_targets.contains(&e.id) {
                let gather_stroke = Stroke::new(1.8_f32, Color32::from_rgb(245, 235, 165));
                if e.kind.is_building() {
                    draw_building_square(
                        &painter,
                        &self.world.map,
                        e.building_tile,
                        e.kind.footprint(),
                        &self.camera,
                        viewport,
                        gather_stroke,
                    );
                } else {
                    draw_iso_square(
                        &painter,
                        &self.world.map,
                        pos,
                        entity_square_half(e.kind),
                        &self.camera,
                        viewport,
                        gather_stroke,
                    );
                }
            }

            if let Some(flash) = self.target_flashes.iter().find(|f| f.entity_id == e.id)
                && ((flash.ttl / 0.10) as i32) % 2 == 0
            {
                let flash_stroke = Stroke::new(2.0_f32, flash.color);
                if e.kind.is_building() {
                    draw_building_square(
                        &painter,
                        &self.world.map,
                        e.building_tile,
                        e.kind.footprint(),
                        &self.camera,
                        viewport,
                        flash_stroke,
                    );
                } else {
                    draw_iso_square(
                        &painter,
                        &self.world.map,
                        pos,
                        entity_square_half(e.kind),
                        &self.camera,
                        viewport,
                        flash_stroke,
                    );
                }
            }

            let show_hp = !e.kind.is_gaia_resource()
                && !e.is_carcass
                && !e.is_skeleton_corpse
                && (selected || e.hp < e.max_hp || !e.is_completed());
            if show_hp && e.max_hp > 0.0 {
                let bw = if e.kind.is_building() { 48.0 } else { 26.0 }
                    * self.camera.zoom.clamp(0.7, 1.5);
                let bh = 4.0;
                let y_off = if e.kind.is_building() { 44.0 } else { 28.0 } * self.camera.zoom;
                let bar_rect =
                    Rect::from_center_size(Pos2::new(scr.x, scr.y - y_off), EguiVec2::new(bw, bh));
                painter.rect_filled(bar_rect, 1.0, Color32::from_rgba_unmultiplied(15, 15, 15, 200));
                let frac = (e.hp / e.max_hp).clamp(0.0, 1.0);
                let fill_rect = Rect::from_min_size(bar_rect.min, EguiVec2::new(bw * frac, bh));
                let col = if frac > 0.55 {
                    Color32::from_rgb(65, 215, 75)
                } else if frac > 0.25 {
                    Color32::from_rgb(235, 195, 50)
                } else {
                    Color32::from_rgb(225, 55, 50)
                };
                painter.rect_filled(fill_rect, 1.0, col);
            }
        }

        // Build placement ghost (snaps to elevated tiles & warns red on slopes/obstacles)
        if let Some(bkind) = self.build_mode
            && let Some(pointer) = ui.ctx().pointer_hover_pos()
            && viewport.contains(pointer)
        {
            let wp = screen_to_world_elev(pointer, &self.camera, viewport, &self.world.map);
            let fp = bkind.footprint();
            let tile = (
                (wp.x - fp.0 as f32 * 0.5).round() as i32,
                (wp.y - fp.1 as f32 * 0.5).round() as i32,
            );
            let valid = self.world.check_build_placement(PlayerId::PLAYER1, bkind, tile) == 0;
            // The sprite ghost is drawn in the world pass; here only a faint footprint.
            let fill = if valid {
                Color32::from_rgba_unmultiplied(70, 230, 100, 25)
            } else {
                Color32::from_rgba_unmultiplied(235, 65, 65, 45)
            };
            let stroke = if valid {
                Color32::from_rgb(100, 255, 120)
            } else {
                Color32::from_rgb(255, 90, 90)
            };
            for dy in 0..fp.1 {
                for dx in 0..fp.0 {
                    let tx = tile.0 + dx;
                    let ty = tile.1 + dy;
                    let hn = self.world.map.vertex_height(tx, ty) as f32;
                    let he = self.world.map.vertex_height(tx + 1, ty) as f32;
                    let hs = self.world.map.vertex_height(tx + 1, ty + 1) as f32;
                    let hw = self.world.map.vertex_height(tx, ty + 1) as f32;
                    let tl = Vec2::new(tx as f32, ty as f32);
                    let pts = vec![
                        world_to_screen_elev(tl, hn, &self.camera, viewport),
                        world_to_screen_elev(
                            tl + Vec2::new(1.0, 0.0),
                            he,
                            &self.camera,
                            viewport,
                        ),
                        world_to_screen_elev(
                            tl + Vec2::new(1.0, 1.0),
                            hs,
                            &self.camera,
                            viewport,
                        ),
                        world_to_screen_elev(
                            tl + Vec2::new(0.0, 1.0),
                            hw,
                            &self.camera,
                            viewport,
                        ),
                    ];
                    painter.add(egui::Shape::convex_polygon(
                        pts,
                        fill,
                        Stroke::new(1.2_f32, stroke),
                    ));
                }
            }
        }

        if let (Some(start), Some(cur)) = (self.drag_start, ui.ctx().pointer_hover_pos()) {
            let rect = Rect::from_two_pos(start, cur);
            if rect.width() > 4.0 || rect.height() > 4.0 {
                painter.rect(
                    rect,
                    0.0,
                    Color32::from_rgba_unmultiplied(80, 220, 110, 35),
                    Stroke::new(1.5_f32, Color32::from_rgb(110, 245, 130)),
                    egui::StrokeKind::Inside,
                );
            }
        }

        self.draw_director(&painter, viewport);
        for r in &self.ripples {
            let progress = 1.0 - (r.ttl / 0.45).clamp(0.0, 1.0);
            let half = 0.18 + progress * 0.42;
            let alpha_u8 = ((1.0 - progress) * 220.0) as u8;
            let c = Color32::from_rgba_unmultiplied(r.color.r(), r.color.g(), r.color.b(), alpha_u8);
            draw_iso_square(
                &painter,
                &self.world.map,
                r.world_pos,
                half,
                &self.camera,
                viewport,
                Stroke::new(1.8_f32, c),
            );
        }
    }

    fn update_and_draw_minimap(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, viewport: Rect) {
        const MM_W: usize = 256;
        const MM_H: usize = 128;
        let map_w = self.world.map.width;
        let map_h = self.world.map.height;
        self.minimap_dirty_counter = self.minimap_dirty_counter.wrapping_add(1);
        if self.minimap_tex.is_none() || self.minimap_dirty_counter % 4 == 0 {
            let mut pixels = vec![Color32::TRANSPARENT; MM_W * MM_H];
            for py in 0..MM_H {
                let v = (py as f32 + 0.5) / MM_H as f32;
                for px in 0..MM_W {
                    let u = (px as f32 + 0.5) / MM_W as f32;
                    let nx = v + u - 0.5;
                    let ny = v - u + 0.5;
                    if nx < 0.0 || nx >= 1.0 || ny < 0.0 || ny >= 1.0 {
                        continue;
                    }
                    let tx = ((nx * map_w as f32) as usize).min(map_w - 1);
                    let ty = ((ny * map_h as f32) as usize).min(map_h - 1);
                    let idx = ty * map_w + tx;
                    let fog = if self.reveal_map {
                        FogState::Visible
                    } else {
                        self.fog_at(tx as i32, ty as i32)
                    };
                    if fog == FogState::Unexplored {
                        pixels[py * MM_W + px] = Color32::from_rgb(10, 10, 12);
                        continue;
                    }
                    let mut rgb = self.world.map.terrain[idx].minimap_rgb();
                    let elev = self.world.map.vertex_height(tx as i32, ty as i32) as i16 * 10;
                    rgb = [
                        (rgb[0] as i16 + elev).clamp(0, 255) as u8,
                        (rgb[1] as i16 + elev).clamp(0, 255) as u8,
                        (rgb[2] as i16 + elev).clamp(0, 255) as u8,
                    ];
                    if fog == FogState::Explored {
                        rgb = [rgb[0] / 2, rgb[1] / 2, rgb[2] / 2];
                    }
                    pixels[py * MM_W + px] = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                }
            }

            for e in &self.world.entities {
                if e.is_dying() || e.is_skeleton_corpse {
                    continue;
                }
                let vis = self.is_viewer(e.owner) || self.shown_in_fog(e);
                if !vis {
                    continue;
                }
                let col = if !e.owner.is_gaia() {
                    let rgb = PLAYER_COLORS_RGB
                        [(self.world.player(e.owner).color_idx as usize) % PLAYER_COLORS_RGB.len()];
                    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
                } else {
                    match e.kind {
                        UnitKind::Tree => Color32::from_rgb(28, 86, 28),
                        UnitKind::GoldMine => Color32::from_rgb(245, 200, 45),
                        UnitKind::StoneMine => Color32::from_rgb(175, 175, 185),
                        UnitKind::BerryBush => Color32::from_rgb(210, 60, 105),
                        UnitKind::Lion => Color32::from_rgb(220, 110, 40),
                        UnitKind::Ruins | UnitKind::Artifact => Color32::from_rgb(190, 190, 190),
                        _ => Color32::from_rgb(200, 155, 95),
                    }
                };
                let nx = (e.pos.x / map_w as f32).clamp(0.0, 0.999);
                let ny = (e.pos.y / map_h as f32).clamp(0.0, 0.999);
                let u = 0.5 + (nx - ny) * 0.5;
                let v = (nx + ny) * 0.5;
                let cx = (u * MM_W as f32).round() as i32;
                let cy = (v * MM_H as f32).round() as i32;
                let span = if e.kind.is_building() || !e.owner.is_gaia() { 1 } else { 0 };
                for dy in -span..=span {
                    for dx in -span..=span {
                        let px = cx + dx;
                        let py = cy + dy;
                        if px < 0 || px >= MM_W as i32 || py < 0 || py >= MM_H as i32 {
                            continue;
                        }
                        let iu = (px as f32 + 0.5) / MM_W as f32;
                        let iv = (py as f32 + 0.5) / MM_H as f32;
                        let inx = iv + iu - 0.5;
                        let iny = iv - iu + 0.5;
                        if inx >= 0.0 && inx < 1.0 && iny >= 0.0 && iny < 1.0 {
                            pixels[py as usize * MM_W + px as usize] = col;
                        }
                    }
                }
            }

            let image = egui::ColorImage {
                size: [MM_W, MM_H],
                pixels,
            };
            match &mut self.minimap_tex {
                Some(tex) => tex.set(image, egui::TextureOptions::NEAREST),
                None => {
                    self.minimap_tex = Some(ctx.load_texture(
                        "aoe_minimap",
                        image,
                        egui::TextureOptions::NEAREST,
                    ));
                }
            }
        }

        let size = EguiVec2::new(MINIMAP_H * 2.0, MINIMAP_H);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
        self.minimap_rect = rect;
        self.minimap_hovered = resp.hovered();
        if let Some(tex) = &self.minimap_tex {
            ui.painter().image(
                tex.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        let top = Pos2::new(rect.center().x, rect.min.y);
        let right = Pos2::new(rect.max.x, rect.center().y);
        let bottom = Pos2::new(rect.center().x, rect.max.y);
        let left = Pos2::new(rect.min.x, rect.center().y);
        let border_stroke = Stroke::new(1.5_f32, Color32::from_rgb(175, 145, 92));
        ui.painter().line_segment([top, right], border_stroke);
        ui.painter().line_segment([right, bottom], border_stroke);
        ui.painter().line_segment([bottom, left], border_stroke);
        ui.painter().line_segment([left, top], border_stroke);

        let half_iso_w = viewport.width() * 0.5 / self.camera.zoom;
        let half_iso_h = viewport.height() * 0.5 / self.camera.zoom;
        let span_x = 32.0 * (map_w + map_h) as f32;
        let span_y = 16.0 * (map_w + map_h) as f32;
        let u0 = (0.5 + (self.camera.pos.x - half_iso_w) / span_x).clamp(0.0, 1.0);
        let u1 = (0.5 + (self.camera.pos.x + half_iso_w) / span_x).clamp(0.0, 1.0);
        let v0 = ((self.camera.pos.y - half_iso_h) / span_y).clamp(0.0, 1.0);
        let v1 = ((self.camera.pos.y + half_iso_h) / span_y).clamp(0.0, 1.0);
        let cam_rect = Rect::from_min_max(
            Pos2::new(rect.min.x + u0 * rect.width(), rect.min.y + v0 * rect.height()),
            Pos2::new(rect.min.x + u1 * rect.width(), rect.min.y + v1 * rect.height()),
        );
        ui.painter().rect_stroke(
            cam_rect,
            0.0,
            Stroke::new(1.2_f32, Color32::WHITE),
            egui::StrokeKind::Inside,
        );

        self.minimap_dragging = resp.dragged();
        if (resp.clicked() || resp.dragged())
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let u = ((pos.x - rect.min.x) / rect.width()).clamp(0.0, 1.0);
            let v = ((pos.y - rect.min.y) / rect.height()).clamp(0.0, 1.0);
            let nx = (v + u - 0.5).clamp(0.0, 1.0);
            let ny = (v - u + 0.5).clamp(0.0, 1.0);
            let wpos = Vec2::new(nx * map_w as f32, ny * map_h as f32);
            let elev = self.world.map.elevation_at_world(wpos);
            self.camera.center_on_world(wpos, elev);
            self.clamp_camera();
        }
    }

    fn draw_lobby(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(18.0);
                ui.heading("AGE OF EMPIRES I: THE RISE OF ROME (Rust Engine)");
                ui.label(if self.assets.is_some() {
                    "Assets: Loaded authentic ~/AOE1 (data + data2)"
                } else {
                    "Assets: Procedural fallback mode"
                });
                ui.add_space(14.0);
            });

            let mut start_clicked = false;
            ui.columns(2, |cols| {
                // Left column: Map & Match Settings
                cols[0].group(|ui| {
                    ui.set_min_height(380.0);
                    ui.heading("Match & Map Settings");
                    ui.separator();

                    egui::Grid::new("lobby_map_grid")
                        .num_columns(2)
                        .spacing([14.0, 10.0])
                        .show(ui, |ui| {
                            ui.label("Map Type:");
                            egui::ComboBox::from_id_salt("map_type_combo")
                                .selected_text(self.lobby_config.map_type.name())
                                .show_ui(ui, |ui| {
                                    for mt in MapType::ALL {
                                        ui.selectable_value(
                                            &mut self.lobby_config.map_type,
                                            mt,
                                            mt.name(),
                                        );
                                    }
                                });
                            ui.end_row();

                            ui.label("Map Size:");
                            egui::ComboBox::from_id_salt("map_size_combo")
                                .selected_text(self.lobby_config.map_size.name())
                                .show_ui(ui, |ui| {
                                    for ms in MapSize::ALL {
                                        ui.selectable_value(
                                            &mut self.lobby_config.map_size,
                                            ms,
                                            ms.name(),
                                        );
                                    }
                                });
                            ui.end_row();

                            ui.label("Population Limit:");
                            ui.horizontal(|ui| {
                                for pop in [50u16, 75, 100, 200] {
                                    ui.selectable_value(
                                        &mut self.lobby_config.pop_limit,
                                        pop,
                                        pop.to_string(),
                                    );
                                }
                            });
                            ui.end_row();

                            ui.label("Game Speed:");
                            ui.horizontal(|ui| {
                                for (lbl, spd) in [("1.0x", 1.0f32), ("1.5x", 1.5), ("2.0x", 2.0)] {
                                    if ui
                                        .selectable_label(
                                            (self.lobby_config.game_speed - spd).abs() < 0.05,
                                            lbl,
                                        )
                                        .clicked()
                                    {
                                        self.lobby_config.game_speed = spd;
                                    }
                                }
                            });
                            ui.end_row();

                            ui.label("Reveal Map:");
                            ui.horizontal(|ui| {
                                for rm in RevealMode::ALL {
                                    ui.selectable_value(
                                        &mut self.lobby_config.reveal_mode,
                                        rm,
                                        rm.name(),
                                    );
                                }
                            });
                            ui.end_row();

                            ui.label("Map Seed:");
                            ui.horizontal(|ui| {
                                ui.add(egui::DragValue::new(&mut self.lobby_config.seed).speed(1));
                                if ui.button("Randomize").clicked() {
                                    self.lobby_config.seed =
                                        self.lobby_config.seed.wrapping_mul(6364136223846793005).wrapping_add(1)
                                            & 0xFFFF_FFFF;
                                }
                            });
                            ui.end_row();
                        });

                    ui.add_space(12.0);
                    ui.strong("Optional Tournament Rules (Off by default):");
                    ui.checkbox(
                        &mut self.lobby_config.no_walls_or_towers,
                        "Disable Watch Towers / Walls",
                    );
                    ui.checkbox(
                        &mut self.lobby_config.bronze_age_combat_only,
                        "D3KT: No PvP attacks before Bronze Age",
                    );
                    ui.add_space(8.0);
                    ui.checkbox(&mut self.lobby_config.cheats, "Cheat mode")
                        .on_hover_text("Adds a +1000 resources button to the top bar");
                });

                // Right column: Players & Civilizations
                cols[1].group(|ui| {
                    ui.set_min_height(380.0);
                    ui.horizontal(|ui| {
                        ui.heading("Players & Civilizations");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let mut count = self.lobby_config.players.len();
                            if ui.button("+").clicked() && count < 8 {
                                count += 1;
                                self.lobby_config.with_player_count(count);
                            }
                            ui.strong(format!("{count} Players"));
                            if ui.button("-").clicked() && count > 1 {
                                count -= 1;
                                self.lobby_config.with_player_count(count);
                            }
                        });
                    });
                    ui.separator();

                    egui::ScrollArea::vertical().max_height(330.0).show(ui, |ui| {
                        for (idx, slot) in self.lobby_config.players.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                let role_lbl = if slot.is_human {
                                    format!("P{} (You)", idx + 1)
                                } else {
                                    format!("P{} (Bot)", idx + 1)
                                };
                                ui.strong(role_lbl);

                                egui::ComboBox::from_id_salt(format!("civ_combo_{idx}"))
                                    .width(120.0)
                                    .selected_text(slot.civ.label())
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut slot.civ, CivChoice::Random, "Random");
                                        for c in CivId::ALL {
                                            ui.selectable_value(
                                                &mut slot.civ,
                                                CivChoice::Fixed(c),
                                                c.name(),
                                            );
                                        }
                                    });

                                let cidx = (slot.color_idx as usize) % PLAYER_COLORS_RGB.len();
                                let col_rgb = PLAYER_COLORS_RGB[cidx];
                                let c32 = Color32::from_rgb(col_rgb[0], col_rgb[1], col_rgb[2]);
                                if ui
                                    .add(
                                        egui::Button::new(PLAYER_COLOR_NAMES[cidx])
                                            .fill(Color32::from_rgba_unmultiplied(
                                                col_rgb[0], col_rgb[1], col_rgb[2], 65,
                                            ))
                                            .stroke(Stroke::new(1.0_f32, c32)),
                                    )
                                    .clicked()
                                {
                                    slot.color_idx = (slot.color_idx + 1) % 8;
                                }

                                egui::ComboBox::from_id_salt(format!("team_combo_{idx}"))
                                    .width(68.0)
                                    .selected_text(format!("Team {}", slot.team))
                                    .show_ui(ui, |ui| {
                                        for t in 1u8..=4 {
                                            ui.selectable_value(
                                                &mut slot.team,
                                                t,
                                                format!("Team {t}"),
                                            );
                                        }
                                    });
                            });
                            if let CivChoice::Fixed(c) = slot.civ {
                                ui.small(format!("    {}", c.short_bonus()));
                            }
                            ui.add_space(4.0);
                        }
                    });
                });
            });

            ui.add_space(18.0);
            ui.vertical_centered(|ui| {
                let start_btn = egui::Button::new(
                    egui::RichText::new("  START MATCH  ")
                        .size(20.0)
                        .strong(),
                )
                .fill(Color32::from_rgb(48, 115, 58));
                if ui.add(start_btn).clicked() {
                    start_clicked = true;
                }
                ui.add_space(8.0);
                ui.small("Tip: Set Players = 1 for solo sandbox testing, or 2+ to skirmish against AI.");
            });

            if start_clicked {
                let cfg = self.lobby_config.clone();
                self.start_match_from_config(cfg);
            }
        });
    }

    fn draw_top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("aoe_top_bar")
            .exact_height(34.0)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let p1 = self.world.player(PlayerId::PLAYER1).clone();
                    ui.strong(p1.civ.name());
                    ui.separator();
                    let ictx = ui.ctx().clone();
                    for (res, v) in [
                        (aoe_core::ResourceType::Wood, p1.resources.wood),
                        (aoe_core::ResourceType::Food, p1.resources.food),
                        (aoe_core::ResourceType::Gold, p1.resources.gold),
                        (aoe_core::ResourceType::Stone, p1.resources.stone),
                    ] {
                        let t = self.icon(&ictx, icons::ITEM, icons::item_for(res));
                        icons::item(ui, t.as_ref(), res.name(), egui::RichText::new((v as i32).to_string()).strong());
                        ui.add_space(6.0);
                    }
                    let t = self.icon(&ictx, icons::ITEM, icons::ITEM_POP);
                    icons::item(ui, t.as_ref(), "Pop", egui::RichText::new(format!("{}/{}", p1.pop, p1.pop_cap)).strong());
                    ui.separator();
                    if self.world.config.cheats && ui.button("+1000 all").clicked() {
                        self.pending_commands
                            .push((PlayerId::PLAYER1, Command::Cheat { code: "resource".into() }));
                    }

                    let age_text = if let Some(next_age) = p1.researching_age {
                        format!("{} -> {}", p1.age.display_name(), next_age.display_name())
                    } else {
                        p1.age.display_name().to_string()
                    };
                    ui.colored_label(Color32::from_rgb(235, 210, 145), age_text);

                    ui.separator();
                    let secs = self.world.clock.world_time_ms / 1000;
                    ui.label(format!("{:02}:{:02}", secs / 60, secs % 60));

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(format!(
                            "{:.0} FPS | {:.0} TPS",
                            self.fps_ema, self.tps_display
                        ));
                        ui.separator();
                        if ui.button("Setup / Lobby").clicked() {
                            self.screen = AppScreen::Lobby;
                        }
                        if ui.button("Restart").clicked() {
                            let mut cfg = self.world.config.clone();
                            cfg.seed = cfg.seed.wrapping_add(1);
                            self.lobby_config.seed = cfg.seed;
                            self.start_match_from_config(cfg);
                        }
                        ui.toggle_value(&mut self.reveal_map, "Reveal");
                        ui.separator();
                        for (label, spd) in [("4x", 4.0f32), ("2x", 2.0), ("1.5x", 1.5), ("1x", 1.0)] {
                            if ui
                                .selectable_label(
                                    !self.paused && (self.game_speed - spd).abs() < 0.05,
                                    label,
                                )
                                .clicked()
                            {
                                self.paused = false;
                                self.game_speed = spd;
                            }
                        }
                        if ui.selectable_label(self.paused, "Pause").clicked() {
                            self.paused = !self.paused;
                        }
                    });
                });
            });
    }

    fn draw_bottom_bar(&mut self, ctx: &egui::Context, viewport: Rect) {
        egui::TopBottomPanel::bottom("aoe_bottom_hud")
            .exact_height(HUD_H)
            .show(ctx, |ui| {
                let ctx = ui.ctx().clone();
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_min_width(SEL_W);
                        ui.set_max_width(SEL_W);
                        if self.selection.is_empty() {
                            ui.label("Left-click or drag to select.");
                            ui.label("Right-click: move / gather / attack.");
                            ui.label("Edge / Arrows / Mid-drag: Pan | F11: Fullscreen");
                            ui.label("Scroll: Zoom | H: TC | .: Idle Vil");
                        } else if self.selection.len() == 1 {
                            if let Some(e) = self.world.entity(self.selection[0]).cloned() {
                                self.draw_single_selection(ui, &ctx, &e);
                            }
                        } else {
                            // `TRIBE_Panel_Object` multi-selection: a picture per kind; click
                            // one to keep only that kind.
                            let mut counts: Vec<(UnitKind, PlayerId, usize)> = Vec::new();
                            for &id in &self.selection {
                                if let Some(e) = self.world.entity(id) {
                                    match counts.iter_mut().find(|(k, o, _)| *k == e.kind && *o == e.owner) {
                                        Some(c) => c.2 += 1,
                                        None => counts.push((e.kind, e.owner, 1)),
                                    }
                                }
                            }
                            ui.horizontal_wrapped(|ui| {
                                for (k, o, c) in counts {
                                    let t = self.unit_icon(&ctx, o, k);
                                    let tip = format!("{c} × {}", self.kind_label(o, k));
                                    let r = icons::button(ui, t.as_ref(), k.display_name(), 50.0, true, false, &tip);
                                    if c > 1 {
                                        ui.painter().text(
                                            r.rect.right_bottom() - egui::vec2(3.0, 2.0),
                                            egui::Align2::RIGHT_BOTTOM,
                                            c.to_string(),
                                            egui::FontId::proportional(13.0),
                                            Color32::WHITE,
                                        );
                                    }
                                    if r.clicked() {
                                        let keep: Vec<EntityId> = self
                                            .selection
                                            .iter()
                                            .copied()
                                            .filter(|&id| self.world.entity(id).is_some_and(|e| e.kind == k && e.owner == o))
                                            .collect();
                                        self.selection = keep;
                                    }
                                }
                            });
                        }
                    });

                    ui.separator();

                    ui.vertical(|ui| {
                        // Leave the minimap its square of the panel (2:1, full height).
                        let avail_w = (ui.available_width() - MINIMAP_H * 2.0 - 24.0).max(240.0);
                        ui.set_min_width(avail_w);
                        ui.set_max_width(avail_w);

                        if let Some((msg, _)) = &self.status_notice {
                            ui.colored_label(Color32::from_rgb(255, 195, 85), msg);
                        } else if let Some(bk) = self.build_mode {
                            ui.colored_label(
                                Color32::from_rgb(115, 240, 130),
                                format!("Placing {} (Shift/Ctrl: several, Esc: cancel)", bk.display_name()),
                            );
                        } else if self.attack_move_mode {
                            ui.colored_label(Color32::from_rgb(245, 105, 95), "Attack-Move: click a destination (Esc)");
                        } else if self.attack_ground_mode {
                            ui.colored_label(Color32::from_rgb(255, 160, 60), "Attack Ground: click a spot (Esc)");
                        }

                        let has_villagers = !self.selected_own_villagers().is_empty();
                        let selected_bld = self.selected_own_building().cloned();
                        let has_mobile = !self.selected_own_mobile().is_empty();
                        let p1 = self.world.player(PlayerId::PLAYER1).clone();
                        let own_selected = self.selection.iter().any(|&id| {
                            self.world.entity(id).is_some_and(|e| e.owner == PlayerId::PLAYER1 && !e.is_dying())
                        });
                        const B: f32 = 52.0;

                        ui.horizontal_wrapped(|ui| {
                            let stop_tip = "Stop [S]";
                            if has_villagers && !self.build_menu_open {
                                let t = self.icon(&ctx, icons::CMD, icons::CMD_BUILD);
                                if icons::button(ui, t.as_ref(), "Build", B, true, false, "Build [B]\n(right-click a damaged building to repair it)").clicked() {
                                    self.build_menu_open = true;
                                }
                            } else if has_villagers {
                                let t = self.icon(&ctx, icons::CMD, icons::CMD_BACK);
                                if icons::button(ui, t.as_ref(), "Back", B, true, false, "Back [Esc]").clicked() {
                                    self.build_menu_open = false;
                                    self.build_mode = None;
                                }
                            } else if has_mobile && selected_bld.is_none() {
                                let t = self.icon(&ctx, icons::CMD, icons::CMD_ATTACK_MOVE);
                                if icons::button(ui, t.as_ref(), "Attack", B, true, self.attack_move_mode, "Attack Move [A]").clicked() {
                                    self.attack_move_mode = true;
                                    self.attack_ground_mode = false;
                                }
                                if !self.selected_attack_ground_units().is_empty() {
                                    let t = self.icon(&ctx, icons::CMD, icons::CMD_ATTACK_GROUND);
                                    if icons::button(ui, t.as_ref(), "Ground", B, true, self.attack_ground_mode, "Attack Ground [T]").clicked() {
                                        self.attack_ground_mode = true;
                                        self.attack_move_mode = false;
                                    }
                                }
                            }
                            if own_selected && !(has_villagers && self.build_menu_open) {
                                let t = self.icon(&ctx, icons::CMD, icons::CMD_STOP);
                                if icons::button(ui, t.as_ref(), "Stop", B, true, false, stop_tip).clicked() {
                                    let units = self.selected_own_all();
                                    self.pending_commands.push((PlayerId::PLAYER1, Command::Stop { units }));
                                }
                                let foundation = selected_bld.as_ref().filter(|b| !b.is_completed());
                                let tip = match foundation {
                                    Some(b) => {
                                        let c = self.world.unit_cost(p1.id, b.kind);
                                        let pct = (1.0 - b.build_progress) * 0.5;
                                        format!(
                                            "Delete foundation [Del]\nrefund {}",
                                            format_cost(aoe_core::Resources {
                                                food: c.food * pct,
                                                wood: c.wood * pct,
                                                gold: c.gold * pct,
                                                stone: c.stone * pct,
                                            })
                                        )
                                    }
                                    None => "Delete [Del]".to_string(),
                                };
                                let t = self.icon(&ctx, icons::CMD, icons::CMD_CANCEL);
                                if icons::button(ui, t.as_ref(), "Del", B, true, false, &tip).clicked() {
                                    self.delete_selected();
                                }
                            }
                        });
                        ui.add_space(4.0);

                        if has_villagers && self.build_menu_open {
                            ui.horizontal_wrapped(|ui| {
                                // Locked buildings are shown dark; the tooltip lists what they
                                // still need (the original hides them; a UI aid only).
                                let shown: Vec<UnitKind> = UnitKind::buildable_list()
                                    .iter()
                                    .copied()
                                    .filter(|&k| !never_available(&self.world.unlock_reasons(PlayerId::PLAYER1, k)))
                                    .collect();
                                for bkind in shown {
                                    let c = self.world.unit_cost(p1.id, bkind);
                                    let hk = build_hotkey_label(bkind);
                                    let reasons = self.world.build_reasons(PlayerId::PLAYER1, bkind);
                                    let name = self.kind_label(PlayerId::PLAYER1, bkind);
                                    let tip = button_text(&format!("{name} [{hk}]"), &format_cost(c), &reasons);
                                    let t = self.unit_icon(&ctx, PlayerId::PLAYER1, bkind);
                                    let active = self.build_mode == Some(bkind);
                                    if icons::button(ui, t.as_ref(), &name, B, reasons.is_empty(), active, &tip).clicked() {
                                        self.try_enter_build_mode(bkind);
                                    }
                                }
                            });
                        } else if !has_villagers && let Some(bld) = selected_bld {
                            if bld.is_completed() {
                                ui.horizontal_wrapped(|ui| {
                                    let mut units = self.world.trainable_at(PlayerId::PLAYER1, bld.kind);
                                    for &k in UnitKind::trainable_at(bld.kind) {
                                        if !units.contains(&k)
                                            && !never_available(&self.world.unlock_reasons(PlayerId::PLAYER1, k))
                                        {
                                            units.push(k);
                                        }
                                    }
                                    for ukind in units {
                                        let c = self.world.unit_cost(p1.id, ukind);
                                        let hk = if ukind == UnitKind::Villager { " [C]" } else { "" };
                                        let reasons = self.world.train_reasons(PlayerId::PLAYER1, bld.id, ukind);
                                        let name = self.kind_label(PlayerId::PLAYER1, ukind);
                                        let queued = bld
                                            .train_queue
                                            .iter()
                                            .filter(|j| matches!(j.kind, aoe_core::TrainJobKind::Unit(k) if k == ukind))
                                            .count();
                                        let q = if queued > 0 { format!(" — {queued} queued, right click removes one") } else { String::new() };
                                        let tip = button_text(&format!("{name}{hk}{q}"), &format_cost(c), &reasons);
                                        let t = self.unit_icon(&ctx, PlayerId::PLAYER1, ukind);
                                        // `command_train(id, right_btn ? -1 : 1)`.
                                        let r = icons::button(ui, t.as_ref(), &name, B, reasons.is_empty() || queued > 0, false, &tip);
                                        if r.clicked() {
                                            self.try_queue_train(bld.id, ukind);
                                        } else if r.secondary_clicked() && queued > 0 {
                                            self.pending_commands
                                                .push((PlayerId::PLAYER1, Command::Untrain { building: bld.id, kind: ukind }));
                                        }
                                        if queued > 0 {
                                            ui.painter().text(
                                                r.rect.right_bottom() - egui::vec2(3.0, 2.0),
                                                egui::Align2::RIGHT_BOTTOM,
                                                queued.to_string(),
                                                egui::FontId::proportional(13.0),
                                                egui::Color32::WHITE,
                                            );
                                        }
                                    }
                                    // `setup_buttons`: the techs this building can research now
                                    // (state 1) and, dark, the ones still locked (state 0). The
                                    // age techs have their own Advance button.
                                    let age_techs = [101usize, 102, 103];
                                    let loc = bld.kind.dat_id();
                                    let techs: Vec<usize> = (0..self.world.techs().len())
                                        .filter(|&t| self.world.techs()[t].location == loc && !age_techs.contains(&t))
                                        .filter(|&t| matches!(self.world.tech_state(PlayerId::PLAYER1, t), 0 | 1))
                                        .collect();
                                    for t in techs {
                                        let name = self.world.techs()[t].name.clone();
                                        let c = self.world.tech_cost(t);
                                        let secs = self.world.techs()[t].research_time;
                                        let reasons = self.world.research_reasons(PlayerId::PLAYER1, bld.id, t);
                                        let tip = button_text(&name, &format!("{} ({secs}s)", format_cost(c)), &reasons);
                                        let tex = self.tech_icon(&ctx, t);
                                        if icons::button(ui, tex.as_ref(), &name, B, reasons.is_empty(), false, &tip).clicked() {
                                            self.pending_commands.push((
                                                PlayerId::PLAYER1,
                                                Command::Research { building: bld.id, tech: t as u16 },
                                            ));
                                        }
                                    }
                                    if bld.kind == UnitKind::TownCenter
                                        && let Some(next_age) = p1.age.next()
                                    {
                                        let can = self.world.can_advance_age(PlayerId::PLAYER1);
                                        let reasons = if can.is_ok() {
                                            Vec::new()
                                        } else {
                                            self.world.advance_age_reasons(PlayerId::PLAYER1)
                                        };
                                        let tip = button_text(
                                            &format!("Advance: {} [U]", next_age.display_name()),
                                            &self
                                                .world
                                                .age_advance_cost(PlayerId::PLAYER1)
                                                .map_or_else(String::new, |(c, _)| format_cost(c)),
                                            &reasons,
                                        );
                                        let tex = self
                                            .world
                                            .age_tech_id(PlayerId::PLAYER1, next_age)
                                            .and_then(|t| self.tech_icon(&ctx, t));
                                        if icons::button(ui, tex.as_ref(), "Age", B, can.is_ok(), false, &tip).clicked() {
                                            self.try_advance_age(bld.id);
                                        }
                                    }
                                });
                            }
                        }
                    });

                    ui.separator();

                    ui.vertical(|ui| {
                        self.update_and_draw_minimap(ui, &ctx, viewport);
                    });
                });
            });
    }

    /// `TRIBE_Panel_Object` for one object: picture, name, hit points and its items
    /// (`itemicon.shp`).
    fn draw_single_selection(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, e: &Entity) {
        let owner_lbl = if e.owner.is_gaia() {
            "Gaia".to_string()
        } else {
            let p = self.world.player(e.owner);
            if e.owner == PlayerId::PLAYER1 {
                format!("You ({})", p.civ.name())
            } else {
                format!("P{} ({})", e.owner.0, p.civ.name())
            }
        };
        ui.horizontal(|ui| {
            if let Some(t) = self.unit_icon(ctx, e.owner, e.kind) {
                ui.add(egui::Image::new((t.id(), egui::vec2(76.0, 76.0))));
            }
            ui.vertical(|ui| {
                ui.label(egui::RichText::new(self.kind_label(e.owner, e.kind)).strong().size(18.0));
                ui.label(egui::RichText::new(owner_lbl).size(15.0));
                if e.max_hp > 0.0 {
                    let f = (e.hp / e.max_hp).clamp(0.0, 1.0);
                    let col = if f > 0.5 {
                        Color32::from_rgb(60, 170, 60)
                    } else if f > 0.25 {
                        Color32::from_rgb(210, 170, 40)
                    } else {
                        Color32::from_rgb(200, 50, 40)
                    };
                    ui.add(
                        egui::ProgressBar::new(f)
                            .desired_width(SEL_W - 100.0)
                            .fill(col)
                            .text(format!("{:.0}/{:.0}", e.hp, e.max_hp)),
                    );
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            if let Some(m) = self.world.master_of(e.owner, e.kind).cloned()
                && !e.kind.is_building()
                && !e.owner.is_gaia()
            {
                let atk: i16 = m.attacks.iter().map(|&(_, v)| v).max().unwrap_or(0);
                if atk > 0 {
                    let t = self.icon(ctx, icons::ITEM, icons::ITEM_ATTACK);
                    icons::item_sized(ui, t.as_ref(), "Atk", egui::RichText::new(atk.to_string()).size(16.0), 26.0);
                }
                let arm: i16 = m.armors.iter().filter(|&&(c, _)| c == 4).map(|&(_, v)| v).sum();
                let t = self.icon(ctx, icons::ITEM, icons::ITEM_ARMOR);
                icons::item_sized(ui, t.as_ref(), "Arm", egui::RichText::new(arm.to_string()).size(16.0), 26.0);
                if m.max_range > 1.0 {
                    let t = self.icon(ctx, icons::ITEM, icons::ITEM_RANGE);
                    icons::item_sized(ui, t.as_ref(), "Rng", egui::RichText::new(format!("{:.0}", m.max_range)).size(16.0), 26.0);
                }
            }
            if e.kind == UnitKind::Priest {
                ui.add(
                    egui::ProgressBar::new((e.faith / 100.0).clamp(0.0, 1.0))
                        .desired_width(80.0)
                        .fill(Color32::from_rgb(70, 110, 220))
                        .text(format!("{:.0}", e.faith)),
                );
            }
            if e.resource_left > 0.0 {
                let res = if e.kind == UnitKind::Farm { Some(aoe_core::ResourceType::Food) } else { e.kind.resource_yield() };
                let t = res.and_then(|r| self.icon(ctx, icons::ITEM, icons::item_for(r)));
                icons::item_sized(ui, t.as_ref(), "Left", egui::RichText::new(format!("{:.0}", e.resource_left)).size(16.0), 26.0);
            }
            if let Some(rt) = e.carry_type
                && e.carry_amount > 0.0
            {
                let t = self.icon(ctx, icons::ITEM, icons::item_for(rt));
                icons::item_sized(ui, t.as_ref(), rt.name(), egui::RichText::new(format!("{:.0}", e.carry_amount)).size(16.0), 26.0);
            }
        });
        if !e.is_completed() {
            ui.horizontal(|ui| {
                let t = self.icon(ctx, icons::ITEM, icons::ITEM_PROGRESS);
                icons::item_sized(ui, t.as_ref(), "Build", egui::RichText::new("").size(16.0), 26.0);
                ui.add(egui::ProgressBar::new(e.build_progress.clamp(0.0, 1.0)).desired_width(SEL_W - 60.0).show_percentage());
            });
        }
        if let Some(front) = e.train_queue.front() {
            let pct = (1.0 - front.remaining_sec / front.total_sec.max(0.1)).clamp(0.0, 1.0);
            let (tex, name) = match front.kind {
                TrainJobKind::Unit(k) => (self.unit_icon(ctx, e.owner, k), self.kind_label(e.owner, k)),
                TrainJobKind::AdvanceAge(a) => (
                    self.world.age_tech_id(e.owner, a).and_then(|t| self.tech_icon(ctx, t)),
                    a.display_name().to_string(),
                ),
                TrainJobKind::Research(t) => (
                    self.tech_icon(ctx, t as usize),
                    self.world.techs().get(t as usize).map_or_else(String::new, |t| t.name.clone()),
                ),
            };
            ui.horizontal(|ui| {
                if let Some(t) = tex {
                    ui.add(egui::Image::new((t.id(), egui::vec2(40.0, 40.0)))).on_hover_text(&name);
                }
                ui.add(egui::ProgressBar::new(pct).desired_width(SEL_W - 120.0).show_percentage());
                if e.train_queue.len() > 1 {
                    ui.label(format!("×{}", e.train_queue.len()));
                }
                // `TRIBE_Building_Object::stop`: the queue is cancelled with a full refund.
                if e.owner == PlayerId::PLAYER1 {
                    let t = self.icon(ctx, icons::CMD, icons::CMD_CANCEL);
                    if icons::button(ui, t.as_ref(), "X", 24.0, true, false, "Cancel (refund)").clicked() {
                        self.pending_commands.push((PlayerId::PLAYER1, Command::Stop { units: vec![e.id] }));
                    }
                }
            });
        }
    }

    fn icon(&mut self, ctx: &egui::Context, slp: u32, frame: usize) -> Option<egui::TextureHandle> {
        let color = self.world.player(PlayerId::PLAYER1).color_idx;
        self.icons.get(ctx, self.assets.as_ref(), slp, frame, color)
    }

    /// A unit's `button_pict` in `btnunit.shp`, a building's in its culture's `btnbldg`.
    fn unit_icon(&mut self, ctx: &egui::Context, owner: PlayerId, kind: UnitKind) -> Option<egui::TextureHandle> {
        let pict = self
            .world
            .master_of(owner, kind)
            .or_else(|| self.world.master_of(PlayerId::PLAYER1, kind))
            .map(|m| m.static_ext.button_pict)?;
        if pict < 0 {
            return None;
        }
        let slp = if kind.is_building() {
            let civ = self.world.player(if owner.is_gaia() { PlayerId::PLAYER1 } else { owner }).civ;
            let set = self.assets.as_ref().and_then(|a| a.dat.civs.get(civ as usize)).map_or(0, |c| c.icon_set);
            icons::bldg_slp(set)
        } else {
            icons::UNIT
        };
        // `button_pict + building_facet`: a building's picture follows its age look.
        let facet = if kind.is_building() {
            self.world.master_building_facet(if owner.is_gaia() { PlayerId::PLAYER1 } else { owner }, kind) as i16
        } else {
            0
        };
        let color = if owner.is_gaia() { 0 } else { self.world.player(owner).color_idx };
        self.icons.get(ctx, self.assets.as_ref(), slp, (pict + facet) as usize, color)
    }

    fn tech_icon(&mut self, ctx: &egui::Context, tech: usize) -> Option<egui::TextureHandle> {
        let ic = self.world.techs().get(tech)?.icon;
        if ic < 0 {
            return None;
        }
        self.icon(ctx, icons::TECH, ic as usize)
    }
    fn step_simulation(&mut self, raw_dt: f32) {
        if self.watch_latest.is_some() {
            // Watching: only the recorded commands move the world (the viewer's are dropped).
            self.pending_commands.clear();
            if let Some(w) = &mut self.watching
                && !self.paused
                && self.world.tick < w.rep.ticks
            {
                // Live: the trainer's mean pace, kept `LIVE_BUFFER` real seconds behind what it
                // sent (enough to ride out its pauses), a little faster when further behind,
                // slower when closer.
                if self.watch_live {
                    let lag = (w.rep.ticks - self.world.tick) as f32;
                    let buffer = (self.live_rate * LIVE_BUFFER).max(60.0);
                    // Far behind (a game joined late): straight to the buffer.
                    let jump = if lag > buffer * 3.0 { (lag - buffer) as u64 } else { 0 };
                    for _ in 0..jump {
                        if let Err(t) = w.rep.step(&mut self.world, &mut w.next) {
                            w.diverged.get_or_insert(t);
                        }
                    }
                    let lag = (w.rep.ticks - self.world.tick) as f32;
                    let rate = self.live_rate * (1.0 + 0.5 * ((lag - buffer) / buffer).clamp(-1.0, 1.0));
                    self.sim_accumulator += (raw_dt * rate.max(0.0)).min(lag);
                    let mut steps = 0;
                    while self.sim_accumulator >= 1.0 && steps < 4000 && self.world.tick < w.rep.ticks {
                        if let Err(t) = w.rep.step(&mut self.world, &mut w.next) {
                            w.diverged.get_or_insert(t);
                        }
                        self.sim_accumulator -= 1.0;
                        self.tps_counter += 1;
                        steps += 1;
                    }
                    if self.world.tick >= w.rep.ticks {
                        self.sim_accumulator = 0.0;
                    }
                } else {
                    self.sim_accumulator += raw_dt * self.game_speed;
                    let tick_dt = self.world.step_seconds();
                    let mut steps = 0;
                    while self.sim_accumulator >= tick_dt && steps < 64 && self.world.tick < w.rep.ticks {
                        // Follow: the orders of this tick are shown before they are played.
                        let tick = self.world.tick;
                        let cmds: Vec<(PlayerId, aoe_core::Command)> =
                            w.rep.cmds[w.next..].iter().take_while(|c| c.0 <= tick).filter(|c| c.0 == tick).map(|c| (c.1, c.2.clone())).collect();
                        if !cmds.is_empty() && self.director.hold(&self.world, tick, &cmds) {
                            self.sim_accumulator = 0.0;
                            break;
                        }
                        if let Err(t) = w.rep.step(&mut self.world, &mut w.next) {
                            w.diverged.get_or_insert(t);
                        }
                        self.sim_accumulator -= tick_dt;
                        self.tps_counter += 1;
                        steps += 1;
                    }
                    if steps == 64 && self.sim_accumulator > tick_dt * 2.0 {
                        self.sim_accumulator = 0.0;
                    }
                }
            }
            self.tps_timer += raw_dt;
            if self.tps_timer >= 0.5 {
                self.tps_display = self.tps_counter as f32 / self.tps_timer;
                self.tps_counter = 0;
                self.tps_timer = 0.0;
            }
            return;
        }
        if !self.paused && self.world.winner.is_none() {
            self.sim_accumulator += raw_dt * self.game_speed;
            let tick_dt = self.world.step_seconds();
            let mut steps = 0;
            while self.sim_accumulator >= tick_dt && steps < 8 {
                let mut cmds = std::mem::take(&mut self.pending_commands);
                for ai in &mut self.ais {
                    cmds.extend(ai.decide(&self.world));
                }
                // `--play`: the orders are recorded; the game stops where its time is up.
                let rec = self.play.as_mut().and_then(|p| p.cur.as_mut()).filter(|c| c.start.ticks == 0 || self.world.tick < c.start.ticks);
                let Some(c) = rec else {
                    if self.play.as_ref().is_some_and(|p| p.cur.is_some()) {
                        break;
                    }
                    self.world.step(&cmds);
                    self.sim_accumulator -= tick_dt;
                    self.tps_counter += 1;
                    steps += 1;
                    continue;
                };
                c.rec.record(&self.world, &cmds);
                self.world.step(&cmds);
                c.rec.after_step(&self.world);
                self.sim_accumulator -= tick_dt;
                self.tps_counter += 1;
                steps += 1;
            }
            if steps == 8 && self.sim_accumulator > tick_dt * 2.0 {
                self.sim_accumulator = 0.0;
            }
            if self.world.tick % 300 == 0 {
                self.visual_octants
                    .retain(|id, _| self.world.entity(*id).is_some());
            }
        }

        self.tps_timer += raw_dt;
        if self.tps_timer >= 0.5 {
            self.tps_display = self.tps_counter as f32 / self.tps_timer;
            self.tps_counter = 0;
            self.tps_timer = 0.0;
        }
    }
}

impl eframe::App for AoeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = Instant::now();
        let raw_dt = (now - self.last_frame_instant).as_secs_f32().clamp(0.0001, 0.1);
        self.last_frame_instant = now;
        self.fps_ema = self.fps_ema * 0.92 + (1.0 / raw_dt) * 0.08;

        if self.screen == AppScreen::Lobby {
            self.draw_lobby(ctx);
            ctx.request_repaint();
            return;
        }

        if let Some((_, ttl)) = &mut self.status_notice {
            *ttl -= raw_dt;
            if *ttl <= 0.0 {
                self.status_notice = None;
            }
        }
        for r in &mut self.ripples {
            r.ttl -= raw_dt;
        }
        self.ripples.retain(|r| r.ttl > 0.0);
        for f in &mut self.target_flashes {
            f.ttl -= raw_dt;
        }
        self.target_flashes.retain(|f| f.ttl > 0.0);

        self.watch_poll(ctx, raw_dt);
        self.play_poll(ctx);
        self.direct(ctx, raw_dt);
        self.handle_keyboard(ctx, raw_dt);

        self.draw_top_bar(ctx);
        self.draw_watch_overlay(ctx);
        self.draw_play_overlay(ctx);

        let avail = ctx.available_rect();
        let est_viewport = Rect::from_min_max(
            avail.min,
            Pos2::new(avail.max.x, (avail.max.y - 172.0).max(avail.min.y + 100.0)),
        );
        self.draw_bottom_bar(ctx, est_viewport);

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(Color32::from_rgb(10, 10, 12)))
            .show(ctx, |ui| {
                let viewport = ui.available_rect_before_wrap();
                self.handle_edge_scroll(ctx, viewport, raw_dt);
                let resp = ui.allocate_rect(viewport, Sense::click_and_drag());
                self.handle_viewport_input(ctx, &resp, viewport);
                self.step_simulation(raw_dt);
                self.prune_selection();
                let alpha = (self.sim_accumulator / self.world.step_seconds()).clamp(0.0, 1.0);
                self.render_world(ui, viewport, alpha);
            });

        if let Some(winner) = self.world.winner.filter(|_| self.watch_latest.is_none()) {
            egui::Window::new("Match Finished")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    let msg = if self.world.player(winner).team == self.world.player(PlayerId::PLAYER1).team {
                        "VICTORY! Your team defeated the enemy."
                    } else {
                        "DEFEAT! Your civilization has fallen."
                    };
                    ui.heading(msg);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Play Again").clicked() {
                            let mut cfg = self.world.config.clone();
                            cfg.seed = cfg.seed.wrapping_add(1);
                            self.start_match_from_config(cfg);
                        }
                        if ui.button("Back to Setup").clicked() {
                            self.screen = AppScreen::Lobby;
                        }
                    });
                });
        }

        ctx.request_repaint();
    }
}

fn create_ais(world: &World) -> Vec<ScriptedAi> {
    world
        .players
        .iter()
        .skip(1)
        .filter(|p| !p.is_human)
        .map(|p| ScriptedAi::new(p.id))
        .collect()
}

fn entity_square_half(kind: UnitKind) -> f32 {
    match kind {
        UnitKind::Tree
        | UnitKind::BerryBush
        | UnitKind::GoldMine
        | UnitKind::StoneMine
        | UnitKind::Elephant => 0.48,
        UnitKind::Gazelle
        | UnitKind::Lion
        | UnitKind::Scout
        | UnitKind::Chariot
        | UnitKind::Cavalry
        | UnitKind::ChariotArcher => 0.36,
        _ => 0.30,
    }
}

fn draw_iso_square(
    painter: &egui::Painter,
    map: &TileMap,
    center: Vec2,
    half_tiles: f32,
    camera: &Camera,
    viewport: Rect,
    stroke: Stroke,
) {
    let corners = [
        center + Vec2::new(-half_tiles, -half_tiles),
        center + Vec2::new(half_tiles, -half_tiles),
        center + Vec2::new(half_tiles, half_tiles),
        center + Vec2::new(-half_tiles, half_tiles),
    ];
    let pts: [Pos2; 4] = std::array::from_fn(|i| {
        let elev = map.elevation_at_world(corners[i]);
        world_to_screen_elev(corners[i], elev, camera, viewport)
    });
    painter.line_segment([pts[0], pts[1]], stroke);
    painter.line_segment([pts[1], pts[2]], stroke);
    painter.line_segment([pts[2], pts[3]], stroke);
    painter.line_segment([pts[3], pts[0]], stroke);
}

fn draw_building_square(
    painter: &egui::Painter,
    map: &TileMap,
    tile: (i32, i32),
    footprint: (i32, i32),
    camera: &Camera,
    viewport: Rect,
    stroke: Stroke,
) {
    let tl = Vec2::new(tile.0 as f32, tile.1 as f32);
    let belev = map.vertex_height(tile.0, tile.1) as f32;
    let pts = [
        world_to_screen_elev(tl, belev, camera, viewport),
        world_to_screen_elev(
            tl + Vec2::new(footprint.0 as f32, 0.0),
            belev,
            camera,
            viewport,
        ),
        world_to_screen_elev(
            tl + Vec2::new(footprint.0 as f32, footprint.1 as f32),
            belev,
            camera,
            viewport,
        ),
        world_to_screen_elev(
            tl + Vec2::new(0.0, footprint.1 as f32),
            belev,
            camera,
            viewport,
        ),
    ];
    painter.line_segment([pts[0], pts[1]], stroke);
    painter.line_segment([pts[1], pts[2]], stroke);
    painter.line_segment([pts[2], pts[3]], stroke);
    painter.line_segment([pts[3], pts[0]], stroke);
}

/// Build-menu key of a building: the language.dll string of its DAT `hotkey_id`
/// (16120 E, 16008 B, 16107 G, 16194 S, 16155 A, 16193 L, 16133 M, 16089 F, 16301 T, 16256 N,
/// 16002 Y Academy, 16106 C Government Center, 16163 K Siege Workshop, P Temple, W Wall).
fn build_hotkey(kind: UnitKind) -> Option<egui::Key> {
    Some(match kind {
        UnitKind::House => egui::Key::E,
        UnitKind::Barracks => egui::Key::B,
        UnitKind::Granary => egui::Key::G,
        UnitKind::StoragePit => egui::Key::S,
        UnitKind::ArcheryRange => egui::Key::A,
        UnitKind::Stable => egui::Key::L,
        UnitKind::Market => egui::Key::M,
        UnitKind::Farm => egui::Key::F,
        UnitKind::WatchTower => egui::Key::T,
        UnitKind::TownCenter => egui::Key::N,
        UnitKind::Academy => egui::Key::Y,
        UnitKind::GovernmentCenter => egui::Key::C,
        UnitKind::SiegeWorkshop => egui::Key::K,
        UnitKind::Temple => egui::Key::P,
        UnitKind::Wall => egui::Key::W,
        _ => return None,
    })
}

/// English names (language.dll) of the DAT masters a unit line can become.
fn master_display_name(dat_name: &str) -> Option<&'static str> {
    Some(match dat_name {
        "Soldier-Inf1" => "Clubman",
        "Soldier-Inf2" => "Axeman",
        "Soldier-Inf3" => "Short Swordsman",
        "Soldier-Inf4" => "Broad Swordsman",
        "Soldier-Inf5" => "Long Swordsman",
        "Soldier-Inf6" => "Legion",
        "Soldier-Archer1" => "Bowman",
        "Soldier-Archer2" => "Improved Bowman",
        "Soldier-Archer3" => "Composite Bowman",
        "Soldier-Chariot1" => "Chariot",
        "Soldier-Hvy_Chariot" => "Scythe Chariot",
        "Soldier-Chariot2" => "Chariot Archer",
        "Soldier-Cavalry1" => "Cavalry",
        "Soldier-Cavalry2" => "Heavy Cavalry",
        "Soldier-Cavalry3" => "Cataphract",
        "Soldier-Cavalry3_Arch" => "Horse Archer",
        "Soldier-Cavalry4" => "Heavy Horse Archer",
        "Soldier-El_Archer" => "Elephant Archer",
        "Soldier-Elephant" => "War Elephant",
        "Soldier-Armor_Elephant" => "Armored Elephant",
        "Soldier-Camel" => "Camel Rider",
        "Soldier-Scout" => "Scout",
        "Soldier-Slinger" => "Slinger",
        "Soldier-Phal1" => "Hoplite",
        "Soldier-Phal2" => "Phalanx",
        "Soldier-Phal3" => "Centurion",
        "Soldier-Catapult1" => "Stone Thrower",
        "Soldier-Catapult2" => "Catapult",
        "Soldier-Catapult3" => "Heavy Catapult",
        "Soldier-Balista" => "Ballista",
        "Soldier-Balista2" => "Helepolis",
        "Priest" => "Priest",
        "Wall_Small" => "Small Wall",
        "Wall_Med" => "Medium Wall",
        "Wall_Large" => "Fortified Wall",
        "Temple1" => "Temple",
        "Watch_Tower" => "Watch Tower",
        "Sentry_Tower" => "Sentry Tower",
        "Guard_Tower" => "Guard Tower",
        "Guard_Tower2" => "Ballista Tower",
        _ => return None,
    })
}

fn build_hotkey_label(kind: UnitKind) -> &'static str {
    build_hotkey(kind).map_or("", |k| k.name())
}

/// Item that no tech will ever enable for this player (hidden from the panels).
fn never_available(reasons: &[String]) -> bool {
    reasons.iter().any(|r| r.starts_with("not available"))
}

/// Button text: name, cost, then each unmet condition on its own wrapped line.
fn button_text(name: &str, cost: &str, reasons: &[String]) -> String {
    let mut out = format!("{name}\n{cost}");
    for r in reasons {
        let mut line = String::from("✗ ");
        for word in r.split(' ') {
            if line.chars().count() + word.len() > 30 && line.len() > 3 {
                out.push('\n');
                out.push_str(&line);
                line = String::from("   ");
            }
            line.push_str(word);
            line.push(' ');
        }
        out.push('\n');
        out.push_str(line.trim_end());
    }
    out
}

fn format_cost(c: aoe_core::Resources) -> String {
    let mut parts = Vec::new();
    if c.food > 0.0 {
        parts.push(format!("{}F", c.food as i32));
    }
    if c.wood > 0.0 {
        parts.push(format!("{}W", c.wood as i32));
    }
    if c.gold > 0.0 {
        parts.push(format!("{}G", c.gold as i32));
    }
    if c.stone > 0.0 {
        parts.push(format!("{}S", c.stone as i32));
    }
    parts.join(" ")
}
