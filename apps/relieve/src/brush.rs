// SPDX-License-Identifier: MIT OR Apache-2.0
//! Sculpting in the window: the brushes, their settings and the stroke under the pointer.

use crate::app::App;
use crate::i18n::tr;
use crate::theme;
use crate::view::{at, pill, to, Shade};
use crate::widgets as w;
use egui::{pos2, vec2, CursorIcon, Key, Pos2, Rect, Shape, Stroke, Ui};
use glam::{Vec2, Vec3};
use nodalia_theme::creator::{self as cr, Look};
use nodalia_theme::for_egui::color;
use relieve_scene::ObjectId;
use relieve_viewport::{Surface, Touch, View};
use serde_json::{json, Value};

/// The brushes: the word for the engine, the name, the icon and the strength each starts with.
pub const BRUSHES: [(&str, &str, &str, f32); 8] = [
    ("draw", "Draw", "brush", 0.5),
    ("clay", "Clay", "blob-brush", 0.5),
    ("inflate", "Inflate", "bloat", 0.5),
    ("smooth", "Smooth", "smooth-path", 0.5),
    ("flatten", "Flatten", "align-bottom", 0.5),
    ("pinch", "Pinch", "align-middle", 0.5),
    ("crease", "Crease", "knife", 0.5),
    ("grab", "Grab", "hand", 1.0),
];

/// The place of the one that Shift brings for a moment.
const SMOOTH: usize = 3;
const GRAB: usize = 7;

/// How large the brush may be on screen, in points.
const SIZES: std::ops::RangeInclusive<f32> = 6.0..=260.0;

/// Most points looked for between two places of the pointer.
const BETWEEN: usize = 24;

/// A stroke that is going on.
struct Going {
    /// All of it but its points, as the engine takes it.
    how: Value,
    points: Vec<Value>,
    /// Where the pointer was last, on the view.
    last: Vec2,
    /// Grab moves along the plane that faces the eye here.
    plane: Option<Vec3>,
    /// How large it is in the world.
    radius: f32,
}

pub struct Brushes {
    /// Whether the window is arranged for sculpting.
    pub open: bool,
    pub on: usize,
    /// On screen, in points: nearer is finer.
    pub size: f32,
    pub strength: [f32; 8],
    pub mirror: [bool; 3],
    /// For a new mesh of even faces.
    pub detail: f64,
    going: Option<Going>,
    under: Option<Touch>,
}

impl Default for Brushes {
    fn default() -> Self {
        Brushes {
            open: false,
            on: 0,
            size: 48.0,
            strength: BRUSHES.map(|b| b.3),
            mirror: [true, false, false],
            detail: 96.0,
            going: None,
            under: None,
        }
    }
}

impl Brushes {
    pub fn is_working(&self) -> bool {
        self.going.is_some()
    }

    pub fn resize(&mut self, by: f32) {
        self.size = (self.size * by).clamp(*SIZES.start(), *SIZES.end());
    }
}

impl App {
    /// The mesh the brushes work on.
    fn sculpted(&self) -> Option<ObjectId> {
        self.session
            .active()
            .filter(|o| o.mesh().is_some())
            .map(|o| o.id)
    }

    /// The keys that count while a stroke goes on.
    pub fn brush_keys(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.brush_end(false);
        }
    }

    /// Ends the stroke, keeping it or not.
    pub fn brush_end(&mut self, keep: bool) {
        let Some(g) = self.brush.going.take() else {
            return;
        };
        self.view.errors = None;
        if !keep {
            self.session.cancel();
            return;
        }
        let mut p = g.how;
        p["points"] = Value::Array(g.points);
        if let Err(e) = self.session.commit("sculpt.stroke", &p) {
            self.fail(&e.0);
        }
    }

    /// The pointer with a brush in the hand. Says whether it took it.
    pub fn sculpt(&mut self, ui: &Ui, view: &View, r: &egui::Response) -> bool {
        let rect = r.rect;
        let (q, mods, pressed, down, other) = ui.input(|i| {
            (
                i.pointer.latest_pos(),
                i.modifiers,
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.secondary_pressed(),
            )
        });
        let Some(p) = q.map(|q| at(q, rect)) else {
            return self.brush.is_working();
        };
        if self.brush.is_working() {
            if other {
                self.view.end_press();
                self.brush_end(false);
            } else if down {
                self.brush_to(view, p);
            } else {
                self.brush_to(view, p);
                self.brush_end(true);
            }
            return true;
        }
        self.brush.under = None;
        if !r.contains_pointer() || mods.alt {
            return false;
        }
        let id = self.sculpted();
        let surface = id.and_then(|id| Surface::new(self.session.scene(), &mut self.ev, id));
        let hit = surface.and_then(|s| s.touch(view, p));
        self.brush.under = hit;
        if !pressed {
            return false;
        }
        // Another mesh in front of it, or beside it: that one from now on.
        let marks = relieve_viewport::Marks::default();
        let front =
            relieve_viewport::object_at(self.session.scene(), &mut self.ev, view, &marks, p);
        match (front.filter(|f| Some(f.id) != id), hit) {
            (Some(f), _) => {
                self.view.end_press();
                self.run("select.objects", &json!({"objects": [f.id]}));
            }
            (None, Some(t)) => self.brush_from(view, p, t, mods.shift, mods.command),
            (None, None) => return false,
        }
        true
    }

    fn brush_from(&mut self, view: &View, p: Vec2, t: Touch, even: bool, invert: bool) {
        let b = &self.brush;
        let on = if even { SMOOTH } else { b.on };
        let radius = b.size * view.scale_at(t.at);
        let sides: String = ["x", "y", "z"]
            .into_iter()
            .zip(b.mirror)
            .filter_map(|(n, on)| on.then_some(n))
            .collect();
        let how = json!({
            "brush": BRUSHES[on].0, "radius": radius, "strength": b.strength[on],
            "invert": invert && on != GRAB, "mirror": sides,
        });
        self.brush.going = Some(Going {
            how,
            points: vec![json!(t.at.to_array())],
            last: p,
            plane: (on == GRAB).then_some(t.at),
            radius,
        });
        self.brush_show();
    }

    /// Goes on to a point of the view, looking for the surface on the way.
    fn brush_to(&mut self, view: &View, p: Vec2) {
        let Some(id) = self.sculpted() else { return };
        let Some(g) = &mut self.brush.going else {
            return;
        };
        if p == g.last {
            return;
        }
        if let Some(from) = g.plane {
            let (o, d) = view.ray(p);
            let t = (from - o).dot(view.ahead()) / d.dot(view.ahead());
            if t.is_finite() {
                // Only the ends count.
                g.points.truncate(1);
                g.points.push(json!((o + d * t).to_array()));
            }
            g.last = p;
            return self.brush_show();
        }
        let surface = Surface::new(self.session.scene(), &mut self.ev, id);
        let step = (self.brush.size * 0.25).max(3.0);
        let n = ((p.distance(g.last) / step).ceil() as usize).clamp(1, BETWEEN);
        for i in 1..=n {
            let q = g.last.lerp(p, i as f32 / n as f32);
            let hit = surface.as_ref().and_then(|s| s.touch(view, q));
            match hit {
                Some(t) => g.points.push(json!(t.at.to_array())),
                // Off its edge the brush is in the air.
                None if g.points.last().is_some_and(|l| !l.is_null()) => {
                    g.points.push(Value::Null);
                }
                None => {}
            }
            self.brush.under = hit;
        }
        g.last = p;
        self.brush_show();
    }

    fn brush_show(&mut self) {
        let Some(g) = &mut self.brush.going else {
            return;
        };
        let mut p = g.how.clone();
        p["points"] = Value::Array(std::mem::take(&mut g.points));
        self.view.errors = self.session.preview("sculpt.stroke", &p).err().map(|e| e.0);
        if let Value::Array(l) = p["points"].take() {
            g.points = l;
        }
    }

    /// The brush on the surface, and where else it works.
    pub fn draw_brush(&self, ui: &Ui, look: &Look, rect: Rect, view: &View) {
        if !self.brush.open || self.view.shade == Shade::Rendered {
            return;
        }
        let Some(q) = ui.input(|i| i.pointer.latest_pos()) else {
            return;
        };
        let b = &self.brush;
        let free = b.under.is_none() && b.going.is_none();
        if !rect.contains(q) || (free && !ui.rect_contains_pointer(rect)) {
            return;
        }
        let paint = ui.painter().with_clip_rect(rect);
        let ink = color(look.palette.text_primary);
        let rim = color(look.palette.surface_window).gamma_multiply(0.7);
        let line = |run: Vec<Pos2>, k: f32| {
            paint.add(Shape::line(
                run.clone(),
                Stroke::new(3.0, rim.gamma_multiply(k)),
            ));
            paint.add(Shape::line(run, Stroke::new(1.4, ink.gamma_multiply(k))));
        };
        let round = |mid: Pos2, r: f32| -> Vec<Pos2> {
            (0..=64)
                .map(|i| mid + egui::Vec2::angled(i as f32 / 64.0 * std::f32::consts::TAU) * r)
                .collect()
        };
        let Some(t) = b
            .under
            .filter(|_| b.going.as_ref().is_none_or(|g| g.plane.is_none()))
        else {
            // In the air, or holding something: as it is on screen.
            return line(round(q, b.size), if free { 0.45 } else { 1.0 });
        };
        let r = b
            .going
            .as_ref()
            .map_or(b.size * view.scale_at(t.at), |g| g.radius);
        let (u, v) = t.normal.any_orthonormal_pair();
        let run: Vec<Pos2> = (0..=64)
            .filter_map(|i| {
                let (s, c) = (i as f32 / 64.0 * std::f32::consts::TAU).sin_cos();
                view.project(t.at + (u * c + v * s) * r)
            })
            .map(|p| to(p.0, rect))
            .collect();
        line(run, 1.0);
        let tip = view.project(t.at + t.normal * r * 0.35 * b.strength[b.on]);
        if let (Some(a), Some(z)) = (view.project(t.at), tip) {
            line(vec![to(a.0, rect), to(z.0, rect)], 1.0);
        }
        // The same place on the other sides.
        let place = self.sculpted();
        let place = place.and_then(|id| self.session.scene().matrices().get(&id).copied());
        let Some(place) = place else { return };
        let own = place.inverse().transform_point3(t.at);
        for i in 1..8usize {
            if (0..3).any(|a| i >> a & 1 == 1 && !b.mirror[a]) {
                continue;
            }
            let s = |a: usize| if i >> a & 1 == 1 { -1.0 } else { 1.0 };
            let there = place.transform_point3(own * Vec3::new(s(0), s(1), s(2)));
            if let Some((p, _)) = view.project(there) {
                paint.circle_filled(to(p, rect), 4.0, rim);
                paint.circle_filled(to(p, rect), 2.5, color(look.palette.accent_default));
            }
        }
    }

    /// The pointer over the view with a brush in the hand.
    pub fn brush_cursor(&self) -> Option<CursorIcon> {
        let on = self.brush.open && self.view.shade != Shade::Rendered;
        (on && (self.brush.under.is_some() || self.brush.is_working())).then_some(CursorIcon::None)
    }

    /// What to say when brushes cannot do much here.
    pub fn brush_says(&self, ui: &Ui, look: &Look, rect: Rect, view: &View) {
        if !self.brush.open {
            return;
        }
        let text = match (&self.view.errors, self.sculpted()) {
            (Some(e), _) => crate::i18n::said(e),
            (_, None) => tr("Click a mesh to sculpt it"),
            (_, Some(_)) if self.view.shade == Shade::Rendered => {
                tr("Brushes need another shading than the render")
            }
            (_, Some(_)) if self.is_coarse(view) => {
                tr("The faces are too large for this brush: remake the mesh with more")
            }
            _ => return,
        };
        let mid = pos2(rect.center().x, rect.bottom() - 26.0);
        pill(ui, look, mid, &text, self.view.errors.is_some());
    }

    /// Whether the faces are about as large as the brush.
    fn is_coarse(&self, view: &View) -> bool {
        let (Some(o), Some(t)) = (self.session.active(), self.brush.under) else {
            return false;
        };
        let Some(d) = o.mesh().filter(|d| d.mesh.face_count() < 4000) else {
            return false;
        };
        let m = self.session.scene().matrices();
        let k = m.get(&o.id).map_or(1.0, |m| m.determinant().abs().cbrt());
        let face = (d.mesh.area() / d.mesh.face_count().max(1) as f64).sqrt() as f32 * k;
        face > self.brush.size * view.scale_at(t.at) * 0.6
    }

    /// The brushes, in the rail.
    pub fn brush_rail(&mut self, ui: &mut Ui, look: &Look) {
        for (i, (_, says, icon, _)) in BRUSHES.iter().enumerate() {
            if w::tool(ui, look, icon, &tr(says), self.brush.on == i, 34.0).clicked() {
                self.brush.on = i;
            }
        }
    }

    /// Which sides do as the one under the brush.
    fn mirrors(&mut self, ui: &mut Ui, look: &Look) {
        for (i, n) in ["X", "Y", "Z"].into_iter().enumerate() {
            let says = crate::i18n::trf("Mirror across {}", &[n]);
            let on = self.brush.mirror[i];
            if letter(ui, look, n, &says, on).clicked() {
                self.brush.mirror[i] = !on;
            }
        }
    }

    /// The settings of the brush, over the view. What does not fit is left out, last first.
    pub fn brush_head(&mut self, ui: &mut Ui, look: &Look, room: f32) {
        let fits = |ui: &Ui, wide: f32| ui.available_width() > room + wide;
        let bar = |ui: &mut Ui, says: &str, v: &mut f64, range, log| {
            let ink = color(look.palette.text_secondary);
            ui.label(
                egui::RichText::new(says)
                    .font(theme::medium(12.5))
                    .color(ink),
            );
            let slider = nodalia_theme::slider::Slider::new(v, range)
                .show_value(false)
                .logarithmic(log)
                .width(84.0)
                .height(20.0);
            let r = ui.add(slider);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, says));
        };
        if fits(ui, 190.0) {
            let mut v = f64::from(self.brush.size);
            let range = f64::from(*SIZES.start())..=f64::from(*SIZES.end());
            bar(ui, &tr("Size"), &mut v, range, true);
            self.brush.size = v as f32;
        }
        if fits(ui, 190.0) {
            ui.add_space(6.0);
            let k = &mut self.brush.strength[self.brush.on];
            let mut v = f64::from(*k);
            bar(ui, &tr("Strength"), &mut v, 0.0..=1.0, false);
            *k = v as f32;
        }
        let mirrored = fits(ui, 130.0);
        if mirrored {
            ui.add_space(6.0);
            self.mirrors(ui, look);
        }
        if fits(ui, 40.0) {
            let live = self.session.can("mesh.remesh").is_ok();
            let says = tr("Remake with even faces");
            let r = ui
                .add_enabled_ui(live, |ui| w::tool(ui, look, "mesh", &says, false, w::TALL))
                .inner;
            egui::Popup::menu(&r)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .frame(egui::Frame::menu(ui.style()).inner_margin(12))
                .show(|ui| {
                    ui.set_width(250.0);
                    ui.spacing_mut().item_spacing.y = 8.0;
                    if !mirrored {
                        w::row(ui, look, &tr("Mirror"), |ui| self.mirrors(ui, look));
                        w::menu_line(ui, look);
                    }
                    ui.label(egui::RichText::new(&says).font(theme::strong(13.0)));
                    w::row(ui, look, &tr("Detail"), |ui| {
                        w::number(
                            ui,
                            look,
                            &mut self.brush.detail,
                            &w::Number::new(16.0..=512.0, 1.0, 0),
                        );
                    });
                    w::hint(
                        ui,
                        look,
                        &tr("Joins what overlaps and closes holes. The texture map is lost."),
                    );
                    if cr::primary_button(ui, look, &tr("Remake"), true).clicked() {
                        let n = self.brush.detail.round() as u32;
                        self.run("mesh.remesh", &json!({ "detail": n }));
                        ui.close();
                    }
                });
        }
    }
}

/// A square button with a letter, for an axis.
fn letter(ui: &mut Ui, look: &Look, name: &str, says: &str, on: bool) -> egui::Response {
    let p = &look.palette;
    let (rect, r) = ui.allocate_exact_size(vec2(26.0, w::TALL), egui::Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, says));
    let (fill, ink) = if on {
        (color(p.accent_subtle), color(p.accent_text))
    } else if r.hovered() {
        (w::fills(look).1, color(p.text_primary))
    } else {
        (egui::Color32::TRANSPARENT, color(p.text_secondary))
    };
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(w::ROUND), fill);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        name,
        theme::strong(12.5),
        ink,
    );
    r.on_hover_text(says)
}
