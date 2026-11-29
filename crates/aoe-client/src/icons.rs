//! Interface icons from `Interfac.drs`, as the original game panel loads them
//! (`TRIBE_Screen_Game` constructor, `TRIBE_Panel_Object`).

use aoe_assets::AoeAssets;
use aoe_core::ResourceType;
use std::collections::HashMap;

/// `btncmd.shp`: Stop, Build, Repair ... (frames below).
pub const CMD: u32 = 50721;
/// `btntech.shp`: a tech's `icon`.
pub const TECH: u32 = 50729;
/// `btnunit.shp`: a unit master's `button_pict`.
pub const UNIT: u32 = 50730;
/// `itemicon.shp`: the object panel's resource and stat icons.
pub const ITEM: u32 = 50731;

/// `btnbldg<culture>.shp`: 50704 + culture for the first four, 53005 for Roman.
pub fn bldg_slp(icon_set: u8) -> u32 {
    if icon_set < 4 { 50704 + icon_set as u32 } else { 53005 }
}

// `btncmd.shp` frames (`setup_buttons`).
pub const CMD_BACK: usize = 1;
pub const CMD_BUILD: usize = 2;
pub const CMD_STOP: usize = 3;
pub const CMD_CANCEL: usize = 10;
/// Stand ground's soldiers, used for this client's attack-move (not in the original).
pub const CMD_ATTACK_MOVE: usize = 4;
pub const CMD_ATTACK_GROUND: usize = 12;

// `itemicon.shp` frames (`TRIBE_Panel_Object::draw_item`).
pub const ITEM_POP: usize = 4;
pub const ITEM_RANGE: usize = 6;
pub const ITEM_ATTACK: usize = 7;
pub const ITEM_ARMOR: usize = 8;
pub const ITEM_PROGRESS: usize = 9;

pub fn item_for(res: ResourceType) -> usize {
    match res {
        ResourceType::Wood => 0,
        ResourceType::Stone => 1,
        ResourceType::Food => 2,
        ResourceType::Gold => 3,
    }
}

#[derive(Default)]
pub struct Icons {
    cache: HashMap<(u32, usize, u8), Option<egui::TextureHandle>>,
}

impl Icons {
    /// Frame `frame` of `slp` in player color `color`, decoded once.
    pub fn get(
        &mut self,
        ctx: &egui::Context,
        assets: Option<&AoeAssets>,
        slp: u32,
        frame: usize,
        color: u8,
    ) -> Option<egui::TextureHandle> {
        self.cache
            .entry((slp, frame, color))
            .or_insert_with(|| {
                let d = assets?.decode_slp_frame(slp, frame, color, false)?;
                if d.width == 0 || d.height == 0 {
                    return None;
                }
                let (w, h) = (d.width as usize, d.height as usize);
                // Some frames of `btncmd.shp` are a full 800x600 sheet with the picture in
                // its top-left corner on black: keep the part that is not black.
                let (mut x1, mut y1) = (0usize, 0usize);
                for y in 0..h {
                    for x in 0..w {
                        let p = &d.rgba[(y * w + x) * 4..][..4];
                        if p[3] > 0 && (p[0] as u32 + p[1] as u32 + p[2] as u32) > 24 {
                            x1 = x1.max(x + 1);
                            y1 = y1.max(y + 1);
                        }
                    }
                }
                let (cw, ch) = if w > 100 && x1 > 0 { (x1, y1) } else { (w, h) };
                let mut rgba = Vec::with_capacity(cw * ch * 4);
                for y in 0..ch {
                    rgba.extend_from_slice(&d.rgba[y * w * 4..(y * w + cw) * 4]);
                }
                let img = egui::ColorImage::from_rgba_unmultiplied([cw, ch], &rgba);
                Some(ctx.load_texture(format!("icon_{slp}_{frame}_{color}"), img, egui::TextureOptions::LINEAR))
            })
            .clone()
    }
}

/// A square picture button. Disabled ones are drawn dark; the tooltip carries the text.
pub fn button(
    ui: &mut egui::Ui,
    tex: Option<&egui::TextureHandle>,
    fallback: &str,
    size: f32,
    enabled: bool,
    selected: bool,
    tip: &str,
) -> egui::Response {
    let sz = egui::vec2(size, size);
    let btn = match tex {
        Some(t) => {
            let mut img = egui::Image::new((t.id(), sz));
            if !enabled {
                img = img.tint(egui::Color32::from_gray(80));
            }
            egui::Button::image(img)
        }
        None => egui::Button::new(fallback).min_size(sz),
    }
    .selected(selected);
    let r = ui.add_enabled(enabled, btn);
    if enabled { r.on_hover_text(tip) } else { r.on_disabled_hover_text(tip) }
}

/// A small picture followed by a value, for panels.
pub fn item(ui: &mut egui::Ui, tex: Option<&egui::TextureHandle>, fallback: &str, text: impl Into<egui::WidgetText>) {
    item_sized(ui, tex, fallback, text, 20.0);
}

/// `item` with a picture of `size` pixels.
pub fn item_sized(
    ui: &mut egui::Ui,
    tex: Option<&egui::TextureHandle>,
    fallback: &str,
    text: impl Into<egui::WidgetText>,
    size: f32,
) {
    match tex {
        Some(t) => {
            ui.add(egui::Image::new((t.id(), egui::vec2(size, size))));
        }
        None => {
            ui.label(fallback);
        }
    }
    ui.label(text);
}
