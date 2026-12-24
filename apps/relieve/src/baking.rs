// SPDX-License-Identifier: MIT OR Apache-2.0
//! The window that makes pictures of shade, light, nodes and the detail of finer meshes.

use crate::app::App;
use crate::dialogs::Dialog;
use crate::i18n::{tr, trf};
use crate::theme;
use crate::widgets as w;
use egui::{vec2, Align, CornerRadius, Layout, Rect, RichText, Sense, Ui};
use nodalia_theme::creator::{self as cr, Look};
use nodalia_theme::for_egui::color;
use relieve_engine::Watch;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

/// What can be made: the command, its name here, and what it does.
pub const KINDS: [(&str, &str, &str); 4] = [
    (
        "object.bakeShade",
        "Soft shade",
        "Corners and folds get darker wherever the scene goes, at no cost.",
    ),
    (
        "object.bakeLight",
        "Light",
        "The light that falls on it now stays on it, without any lamps.",
    ),
    (
        "object.bakeDetail",
        "Detail",
        "A light mesh looks like the finer ones around it. Select the light one last.",
    ),
    (
        "object.bake",
        "Nodes",
        "What the nodes of its materials make becomes pictures that any program reads.",
    ),
];

const SIZES: [u32; 5] = [512, 1024, 2048, 4096, 8192];
const PATHS: [(&str, u32); 3] = [("Draft", 16), ("Good", 64), ("Best", 256)];

/// How tall the window is, whatever it asks for.
pub const SIZE: egui::Vec2 = vec2(520.0, 396.0);

/// What was asked for last.
pub struct Baking {
    pub kind: usize,
    size: usize,
    paths: usize,
    far: f64,
    color: bool,
    shade: bool,
    /// What is being made now.
    pub watch: Option<Arc<Watch>>,
}

impl Default for Baking {
    fn default() -> Baking {
        Baking {
            kind: 0,
            size: 1,
            paths: 1,
            far: 0.0,
            color: true,
            shade: true,
            watch: None,
        }
    }
}

impl Baking {
    fn params(&self) -> Value {
        let size = SIZES.get(self.size).copied().unwrap_or(1024);
        let paths = PATHS.get(self.paths).map_or(64, |p| p.1);
        match self.kind {
            0 => json!({ "size": size, "paths": paths, "distance": self.far }),
            1 => json!({ "size": size, "paths": paths }),
            2 => json!({
                "size": size,
                "paths": paths,
                "distance": self.far,
                "color": self.color,
                "shade": self.shade,
            }),
            _ => json!({ "size": size }),
        }
    }

    /// Ends what is being made, and forgets it.
    pub fn stop(&mut self) {
        if let Some(w) = self.watch.take() {
            w.stop.store(true, Ordering::Relaxed);
        }
    }
}

impl App {
    /// Opens the window for one of [`KINDS`].
    pub fn ask_baking(&mut self, id: &str) {
        self.baking.kind = KINDS.iter().position(|k| k.0 == id).unwrap_or(0);
        self.dialog = Some(Dialog::Bake);
    }

    /// The names of the meshes that are selected, the active one last.
    fn meshes(&self) -> Vec<String> {
        let s = self.session.scene();
        let of = self.session.selected().iter();
        of.filter_map(|id| s.object(*id))
            .filter(|o| o.mesh().is_some())
            .map(|o| o.name.clone())
            .collect()
    }

    pub fn baking_page(&mut self, ui: &mut Ui, look: &Look) {
        let busy = self.baking.watch.clone();
        let names = self.meshes();
        let b = &mut self.baking;
        ui.spacing_mut().item_spacing.y = 8.0;
        let quiet = color(look.palette.text_secondary);
        let says = KINDS.get(b.kind).map_or("", |k| k.2);
        ui.add_enabled_ui(busy.is_none(), |ui| {
            let of: Vec<String> = KINDS.iter().map(|k| tr(k.1)).collect();
            let of: Vec<(&str, &str)> = of.iter().map(|n| ("", n.as_str())).collect();
            if let Some(i) = w::choices(ui, look, &of, b.kind) {
                b.kind = i;
            }
            let line = vec2(ui.available_width(), 38.0);
            ui.allocate_ui_with_layout(line, Layout::top_down(Align::Min), |ui| {
                ui.set_min_height(line.y);
                ui.label(RichText::new(tr(says)).color(quiet));
            });
            w::row(ui, look, &tr("Size"), |ui| {
                let of: Vec<String> = SIZES.iter().map(|s| format!("{s} × {s}")).collect();
                if let Some(i) = w::pick(ui, look, "bake size", &of, b.size) {
                    b.size = i;
                }
            });
            if b.kind < 2 || (b.kind == 2 && b.shade) {
                w::row(ui, look, &tr("Quality"), |ui| {
                    let of: Vec<String> = PATHS.iter().map(|p| tr(p.0)).collect();
                    let of: Vec<(&str, &str)> = of.iter().map(|n| ("", n.as_str())).collect();
                    if let Some(i) = w::choices(ui, look, &of, b.paths) {
                        b.paths = i;
                    }
                });
            }
            if b.kind == 0 || b.kind == 2 {
                w::row(ui, look, &tr("Distance"), |ui| {
                    let mut how = w::Number::length();
                    how.range = 0.0..=1e6;
                    w::number(ui, look, &mut b.far, &how);
                });
                w::hint(ui, look, &tr("At 0 it goes by the size of the object."));
            }
            if b.kind == 2 {
                let (a, c) = (tr("Colors too"), tr("Shade too"));
                w::row(ui, look, &a, |ui| w::switch(ui, look, &a, &mut b.color));
                w::row(ui, look, &c, |ui| w::switch(ui, look, &c, &mut b.shade));
            }
        });
        // What it is for, or how far along it is, always at the foot.
        let room = ui.available_height() - 34.0;
        ui.add_space(room.max(0.0));
        let ready = names.len() > usize::from(b.kind == 2);
        let (mut go, mut stop) = (false, false);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if busy.is_some() {
                stop = cr::secondary_button(ui, look, &tr("Stop"), true).clicked();
            } else {
                go = cr::primary_button(ui, look, &tr("Make pictures"), ready).clicked();
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                if let Some(watch) = &busy {
                    bar(ui, look, watch.share());
                    return;
                }
                let text = match (names.split_last(), b.kind) {
                    (None, _) => tr("Select a mesh first"),
                    (Some((_, [])), 2) => tr("Select the finer meshes too"),
                    (Some((to, [from])), 2) => trf("From “{}” to “{}”", &[from, to]),
                    (Some((to, from)), 2) => {
                        trf("From {} meshes to “{}”", &[&from.len().to_string(), to])
                    }
                    (Some((one, [])), _) => trf("For “{}”", &[one]),
                    _ => trf("For {} meshes", &[&names.len().to_string()]),
                };
                let text = RichText::new(text).size(12.5).color(quiet);
                ui.add(egui::Label::new(text).truncate());
            });
        });
        if stop {
            self.baking.stop();
        }
        if go {
            self.make_pictures();
        }
        if busy.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
    }

    fn make_pictures(&mut self) {
        let id = KINDS.get(self.baking.kind).map_or("object.bake", |k| k.0);
        self.bake(id, &self.baking.params());
    }
}

/// How far along something is.
fn bar(ui: &mut Ui, look: &Look, share: f32) {
    let says = format!("{} %", (share * 100.0).floor());
    let wide = (ui.available_width() - 60.0).max(20.0);
    let (r, _) = ui.allocate_exact_size(vec2(wide, 6.0), Sense::hover());
    let round = CornerRadius::same(3);
    ui.painter().rect_filled(r, round, w::fills(look).1);
    let full = Rect::from_min_size(r.min, vec2((wide * share).max(6.0), 6.0));
    ui.painter()
        .rect_filled(full, round, color(look.palette.accent_default));
    ui.label(RichText::new(says).font(theme::medium(12.5)));
}
