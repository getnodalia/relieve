// SPDX-License-Identifier: MIT OR Apache-2.0
//! The texture map of a mesh: drawn small beside its settings, and large to work on it by hand.

use crate::app::{App, Tool};
use crate::i18n::tr;
use crate::properties::Tab;
use crate::theme;
use crate::widgets as w;
use egui::{pos2, vec2, Color32, CornerRadius, CursorIcon, Id, Key, PointerButton};
use egui::{Pos2, Rect, Sense, Stroke, TextureHandle, Ui};
use glam::Vec2;
use nodalia_theme::creator::Look;
use nodalia_theme::for_egui::color;
use relieve_engine::Mode;
use relieve_mesh::{edge_key, map_borders, map_corners, map_middle, whole_pieces, EdgeKey};
use relieve_mesh::{Mesh, SelectMode, Selection};
use relieve_scene::Texture;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// With more edges than this only the outlines are drawn.
const MOST: usize = 12_000;
/// More lines than this are drawn without softening them, which is what takes the time.
const SMOOTH: usize = 6_000;
/// How near a point or a line has to be to be picked.
const NEAR: f32 = 9.0;
/// Pictures are shown at most this large.
const SHARP: usize = 2048;

/// A side of a face in the map.
#[derive(Clone, Copy)]
struct Line {
    key: EdgeKey,
    face: u32,
    /// Which corner of the face it begins at.
    corner: u32,
    at: [Vec2; 2],
}

#[derive(Clone)]
struct Lines {
    of: Arc<Mesh>,
    inner: Vec<Line>,
    outer: Vec<Line>,
}

fn lines(mesh: &Arc<Mesh>) -> Lines {
    let apart = map_borders(mesh);
    let mut once = BTreeSet::new();
    let mut twice = BTreeSet::new();
    let sides = |f: usize| {
        let (ring, uv) = (mesh.face(f), mesh.face_uvs(f));
        (0..ring.len().min(uv.len())).map(move |i| {
            let j = (i + 1) % ring.len();
            Line {
                key: edge_key(ring[i], ring[j]),
                face: f as u32,
                corner: i as u32,
                at: [uv[i], uv[j]],
            }
        })
    };
    for l in (0..mesh.face_count()).flat_map(sides) {
        if !once.insert(l.key) {
            twice.insert(l.key);
        }
    }
    let every = once.len() <= MOST;
    let (mut inner, mut outer) = (Vec::new(), Vec::new());
    for l in (0..mesh.face_count()).flat_map(sides) {
        if apart.contains(&l.key) || !twice.contains(&l.key) {
            outer.push(l);
        } else if every && once.remove(&l.key) {
            inner.push(l);
        }
    }
    Lines {
        of: mesh.clone(),
        inner,
        outer,
    }
}

impl Lines {
    /// The same lines after the points of the map have moved, which leaves what is joined as it is.
    fn moved(&self, mesh: &Arc<Mesh>) -> Lines {
        let put = |l: &Line| {
            let uv = mesh.face_uvs(l.face as usize);
            let at = |i: usize| uv.get(i % uv.len().max(1)).copied();
            let i = l.corner as usize;
            let at = at(i).zip(at(i + 1)).map_or(l.at, |(a, b)| [a, b]);
            Line { at, ..*l }
        };
        Lines {
            of: mesh.clone(),
            inner: self.inner.iter().map(put).collect(),
            outer: self.outer.iter().map(put).collect(),
        }
    }
}

/// The map in a square as wide as there is room for.
pub fn show(ui: &mut Ui, look: &Look, mesh: &Arc<Mesh>) {
    let side = ui.available_width().min(320.0);
    let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let id = Id::unique("relieve texture map");
    let known: Option<Arc<Lines>> = ui.data(|d| d.get_temp(id));
    let map = match known.filter(|k| Arc::ptr_eq(&k.of, mesh)) {
        Some(k) => k,
        None => {
            let fresh = Arc::new(lines(mesh));
            ui.data_mut(|d| d.insert_temp(id, fresh.clone()));
            fresh
        }
    };
    let p = &look.palette;
    let paint = ui.painter().with_clip_rect(rect);
    let [ground, ..] = nodalia_theme::for_egui::control_fills(p);
    paint.rect_filled(
        rect,
        CornerRadius::same(crate::widgets::ROUND),
        color(ground),
    );
    let room = rect.shrink(8.0);
    let at = |p: Vec2| room.min + vec2(p.x, 1.0 - p.y) * room.size();
    let thin = Stroke::new(1.0, color(p.text_secondary).gamma_multiply(0.45));
    let thick = Stroke::new(1.5, theme::seam(theme::mode(ui.ctx())));
    for l in &map.inner {
        paint.line_segment(l.at.map(at), thin);
    }
    for l in &map.outer {
        paint.line_segment(l.at.map(at), thick);
    }
}

/// What the pointer does to the map.
struct Work {
    id: &'static str,
    /// Where it began and where it is, in the map.
    from: Vec2,
    now: Vec2,
    pivot: Vec2,
    /// Along one direction only: 0 sideways, 1 up.
    lock: Option<usize>,
    typed: String,
    held: bool,
    snap: bool,
    /// Radians gone around the pivot.
    around: f32,
    only: Option<u32>,
    follow: bool,
}

impl Work {
    fn number(&self) -> Option<f32> {
        self.typed.parse::<f32>().ok().filter(|n| n.is_finite())
    }

    fn point(&mut self, p: Vec2, snap: bool) {
        let (a, b) = (self.now - self.pivot, p - self.pivot);
        if a.length_squared() > 1e-12 && b.length_squared() > 1e-12 {
            self.around += a.angle_to(b);
        }
        self.now = p;
        self.snap = snap;
    }

    fn params(&self, turn_step: f32) -> Value {
        let step = |v: f32, by: f32| {
            let v = if self.snap { (v / by).round() * by } else { v };
            (f64::from(v) * 1e5).round() / 1e5
        };
        let mut out = match self.id {
            "uv.rotate" => {
                let a = match self.number() {
                    Some(n) => f64::from(n),
                    None => step(self.around.to_degrees(), turn_step.max(0.1)),
                };
                json!({ "angle": a, "pivot": [self.pivot.x, self.pivot.y] })
            }
            "uv.scale" => {
                let was = self.from.distance(self.pivot).max(1e-4);
                let k = match self.number() {
                    Some(n) => f64::from(n),
                    None => step(self.now.distance(self.pivot) / was, 0.1),
                };
                let by = match self.lock {
                    Some(0) => [k, 1.0],
                    Some(_) => [1.0, k],
                    None => [k, k],
                };
                json!({ "by": by, "pivot": [self.pivot.x, self.pivot.y] })
            }
            _ => {
                let mut d = self.now - self.from;
                if let Some(n) = self.number() {
                    d = Vec2::splat(n);
                    d[1 - self.lock.unwrap_or(0)] = 0.0;
                } else if let Some(i) = self.lock {
                    d[1 - i] = 0.0;
                }
                json!({ "by": [step(d.x, 0.0625), step(d.y, 0.0625)] })
            }
        };
        if let Some(f) = self.only {
            out["only"] = json!(f);
        }
        if self.follow {
            out["follow"] = json!(true);
        }
        out
    }

    fn says(&self, p: &Value) -> String {
        let n = |v: &Value| format!("{:.3}", v.as_f64().unwrap_or(0.0));
        match self.id {
            "uv.rotate" => format!("{:.1}°", p["angle"].as_f64().unwrap_or(0.0)),
            "uv.scale" if self.lock.is_none() => format!("× {}", n(&p["by"][0])),
            _ => format!("U {}   V {}", n(&p["by"][0]), n(&p["by"][1])),
        }
    }
}

enum Press {
    Pan,
    Box(Vec2),
}

type Read = (usize, Option<egui::ColorImage>);

/// The large map.
pub struct MapView {
    pub open: bool,
    /// The point of the map in the middle, and how many points a picture is across.
    mid: Vec2,
    zoom: f32,
    rect: Rect,
    /// Clicks take whole pieces.
    whole: bool,
    /// The rest of a piece gives way to what is dragged.
    follow: bool,
    work: Option<Work>,
    press: Option<Press>,
    /// The press that is still down ended something, and does nothing else.
    spent: bool,
    /// The piece a point or an edge was picked in, while that is what is selected.
    only: Option<(u32, Selection)>,
    lines: Option<Arc<Lines>>,
    /// The picture under the map, by where its file is in memory.
    picture: Option<(usize, Option<TextureHandle>)>,
    reading: Option<Receiver<Read>>,
}

impl Default for MapView {
    fn default() -> Self {
        MapView {
            open: false,
            mid: Vec2::splat(0.5),
            zoom: 0.0,
            rect: Rect::ZERO,
            whole: true,
            follow: false,
            work: None,
            press: None,
            spent: false,
            only: None,
            lines: None,
            picture: None,
            reading: None,
        }
    }
}

impl MapView {
    fn to(&self, p: Vec2) -> Pos2 {
        let d = (p - self.mid) * self.zoom;
        self.rect.center() + vec2(d.x, -d.y)
    }

    fn at(&self, p: Pos2) -> Vec2 {
        let d = (p - self.rect.center()) / self.zoom.max(1e-6);
        self.mid + Vec2::new(d.x, -d.y)
    }

    pub fn is_working(&self) -> bool {
        self.work.is_some()
    }

    fn only(&self, now: &Selection) -> Option<u32> {
        self.only.as_ref().filter(|o| o.1 == *now).map(|o| o.0)
    }

    fn zoom_at(&mut self, by: f32, p: Pos2) {
        let was = self.at(p);
        self.zoom = (self.zoom * by).clamp(20.0, 2e5);
        self.mid += was - self.at(p);
    }

    /// Shows all of the map and the picture.
    fn fit(&mut self, mesh: Option<&Mesh>) {
        let (mut lo, mut hi) = (Vec2::ZERO, Vec2::ONE);
        for u in mesh.map_or(&[][..], |m| m.uvs()) {
            (lo, hi) = (lo.min(*u), hi.max(*u));
        }
        self.mid = (lo + hi) * 0.5;
        let room = (self.rect.size() - vec2(48.0, 48.0)).max(vec2(20.0, 20.0));
        let size = (hi - lo).max(Vec2::splat(1e-3));
        self.zoom = (room.x / size.x).min(room.y / size.y).clamp(20.0, 2e5);
    }

    fn lines(&mut self, mesh: &Arc<Mesh>) -> Arc<Lines> {
        match &self.lines {
            Some(l) if Arc::ptr_eq(&l.of, mesh) => l.clone(),
            old => {
                let l = Arc::new(match old {
                    Some(l) if self.work.is_some() => l.moved(mesh),
                    _ => lines(mesh),
                });
                self.lines = Some(l.clone());
                l
            }
        }
    }
}

/// Whether a point is inside a face of the map.
fn inside(ring: &[Vec2], p: Vec2) -> bool {
    let mut is = false;
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            is = !is;
        }
    }
    is
}

/// The face under a point, one that is selected first.
fn face_at(mesh: &Mesh, parts: &Selection, p: Vec2) -> Option<u32> {
    let hit = |f: &u32| inside(mesh.face_uvs(*f as usize), p);
    let selected = parts.faces.iter().copied();
    selected
        .filter(|f| (*f as usize) < mesh.face_count())
        .find(hit)
        .or_else(|| (0..mesh.face_count() as u32).find(hit))
}

fn plain_lines(list: impl Iterator<Item = [Pos2; 2]>, how: Stroke) -> egui::Mesh {
    let mut out = egui::Mesh::default();
    for [a, b] in list {
        let along = (b - a).normalized() * how.width * 0.5;
        let side = along.rot90();
        let from = out.vertices.len() as u32;
        for p in [
            a - along + side,
            b + along + side,
            b + along - side,
            a - along - side,
        ] {
            out.colored_vertex(p, how.color);
        }
        out.indices
            .extend([0, 1, 2, 0, 2, 3].map(|i: u32| from + i));
    }
    out
}

/// Whether the one part that a hit names is selected.
fn is_on(parts: &Selection, what: &Value) -> bool {
    let n = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
    if let Some(e) = what["edges"].get(0) {
        let ends = n(&e[0]).zip(n(&e[1]));
        return ends.is_some_and(|(a, b)| parts.edges.contains(&edge_key(a, b)));
    }
    n(&what["vertices"][0]).is_some_and(|v| parts.verts.contains(&v))
        || n(&what["faces"][0]).is_some_and(|f| parts.faces.contains(&f))
}

fn away(p: Pos2, [a, b]: [Pos2; 2]) -> f32 {
    let d = b - a;
    let t = ((p - a).dot(d) / d.length_sq().max(1e-9)).clamp(0.0, 1.0);
    p.distance(a + d * t)
}

impl App {
    /// Whether what a key asks for is meant for the map, being under the pointer.
    pub fn map_takes(&mut self, id: &str) -> bool {
        if !self.map.open || !matches!(self.session.mode(), Mode::Edit(_)) {
            return false;
        }
        let at = self.pointer();
        if !at.is_some_and(|p| self.map.rect.contains(p)) {
            return false;
        }
        match id {
            "transform.move" => self.map_begin("uv.move", at, false),
            "transform.rotate" => self.map_begin("uv.rotate", at, false),
            "transform.scale" => self.map_begin("uv.scale", at, false),
            "view.frame" | "view.all" => self.map_fit(),
            "select.linked" => self.run("select.mapPiece", &Value::Null),
            // P takes parts off a mesh, and holds them here.
            "mesh.separate" => {
                let clear = self.map_pinned();
                self.run("uv.pin", &json!({ "clear": clear }));
            }
            _ => return false,
        }
        true
    }

    fn map_mesh(&self) -> Option<Arc<Mesh>> {
        Some(self.session.active()?.mesh()?.mesh.clone())
    }

    /// Whether all that is selected is pinned.
    fn map_pinned(&self) -> bool {
        let verts = &self.session.parts().verts;
        self.map_mesh()
            .is_some_and(|m| !verts.is_empty() && verts.is_subset(m.pins()))
    }

    fn map_fit(&mut self) {
        let mesh = self.map_mesh();
        self.map.fit(mesh.as_deref());
    }

    fn map_begin(&mut self, id: &'static str, from: Option<Pos2>, held: bool) {
        if let Err(e) = self.session.can(id) {
            return self.fail(&e.0);
        }
        self.finish(false);
        let Some(mesh) = self.map_mesh() else { return };
        let only = self.map.only(self.session.parts());
        let corners = map_corners(&mesh, self.session.parts(), only);
        let Some(pivot) = map_middle(&mesh, &corners) else {
            return self.fail("the mesh has no texture map; unwrap it first");
        };
        let from = from.map_or(pivot, |p| self.map.at(p));
        self.map.work = Some(Work {
            id,
            from,
            now: from,
            pivot,
            lock: None,
            typed: String::new(),
            held,
            snap: false,
            around: 0.0,
            only,
            follow: self.map.follow,
        });
        self.map_try();
    }

    fn map_try(&mut self) {
        let Some(work) = &self.map.work else { return };
        let (id, p) = (work.id, work.params(self.settings.turn_step));
        // What cannot be is said when it is let go.
        let _ = self.session.preview(id, &p);
    }

    /// Ends what the pointer does to the map, keeping it or not.
    pub fn map_end(&mut self, keep: bool) {
        let Some(work) = self.map.work.take() else {
            return;
        };
        if !keep {
            return self.session.cancel();
        }
        let p = work.params(self.settings.turn_step);
        if let Err(e) = self.session.commit(work.id, &p) {
            self.session.cancel();
            self.fail(&e.0);
        }
    }

    /// The keys that count meanwhile.
    pub fn map_keys(&mut self, ctx: &egui::Context) {
        for e in ctx.input(|i| i.events.clone()) {
            let Some(work) = &mut self.map.work else {
                return;
            };
            match e {
                egui::Event::Text(t) => {
                    crate::gesture::type_number(&mut work.typed, &t);
                }
                egui::Event::Key {
                    key, pressed: true, ..
                } => match key {
                    Key::X | Key::U => {
                        work.lock = if work.lock == Some(0) { None } else { Some(0) };
                    }
                    Key::Y | Key::V => {
                        work.lock = if work.lock == Some(1) { None } else { Some(1) };
                    }
                    Key::Backspace => {
                        work.typed.pop();
                    }
                    Key::Escape => return self.map_end(false),
                    Key::Enter => return self.map_end(true),
                    _ => {}
                },
                _ => {}
            }
        }
        self.map_try();
    }

    /// The island with the map in it.
    pub fn show_map(&mut self, ui: &mut Ui, look: &Look, island: Rect) {
        let p = look.palette;
        let round = CornerRadius::same(nodalia_theme::creator::layout::ISLAND_RADIUS);
        ui.painter()
            .rect_filled(island, round, color(p.surface_panel));
        let head = Rect::from_min_size(island.min, vec2(island.width(), 40.0));
        let rect = Rect::from_min_max(pos2(island.left(), head.bottom()), island.max);
        let fresh = self.map.zoom == 0.0;
        self.map.rect = rect;
        if fresh {
            self.map_fit();
        }
        self.map_head(ui, look, head);
        let r = ui.interact(rect, ui.scope_id().with("map"), Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, tr("Texture map")));
        self.map_input(ui, &r);
        let paint = ui.painter().with_clip_rect(rect);
        let dark = theme::is_dark(p);
        let (back, sheet, line) = if dark {
            (0x2B, 0x36, 0x4A)
        } else {
            (0xD9, 0xE8, 0xC8)
        };
        let low = CornerRadius {
            nw: 0,
            ne: 0,
            ..round
        };
        paint.rect_filled(rect, low, Color32::from_gray(back));
        let page = Rect::from_two_pos(self.map.to(Vec2::ZERO), self.map.to(Vec2::ONE));
        paint.rect_filled(page, CornerRadius::ZERO, Color32::from_gray(sheet));
        self.map_picture(ui, &paint);
        let thin = Stroke::new(1.0, Color32::from_gray(line));
        for i in 0..=8 {
            let t = i as f32 / 8.0;
            let ends = [
                [Vec2::new(t, 0.0), Vec2::new(t, 1.0)],
                [Vec2::new(0.0, t), Vec2::new(1.0, t)],
            ];
            for l in ends {
                paint.line_segment(l.map(|p| self.map.to(p)), thin);
            }
        }
        self.map_draw(ui, look, &paint);
        if let Some(Press::Box(a)) = &self.map.press {
            if let Some(q) = ui.input(|i| i.pointer.latest_pos()) {
                let b = Rect::from_two_pos(self.map.to(*a), q);
                let c = color(p.accent_default);
                paint.rect_filled(b, CornerRadius::same(4), c.gamma_multiply(0.18));
            }
        }
        let says = match &self.map.work {
            Some(work) => work.says(&work.params(self.settings.turn_step)),
            None => match self.map_mesh() {
                None => tr("Select a mesh to see its texture map"),
                Some(m) if !m.has_uvs() => tr("There is no texture map yet: U unwraps the mesh"),
                Some(_) if self.session.mode() == Mode::Object => {
                    tr("Tab goes into the mesh, to work on its map")
                }
                Some(_) => return,
            },
        };
        crate::view::pill(
            ui,
            look,
            pos2(rect.center().x, rect.top() + 26.0),
            &says,
            false,
        );
    }

    fn map_head(&mut self, ui: &mut Ui, look: &Look, rect: Rect) {
        let mut ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(vec2(8.0, 7.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.x = 4.0;
        let editing = matches!(self.session.mode(), Mode::Edit(_));
        if editing {
            let says = [
                crate::menu::named("select.vertexMode"),
                crate::menu::named("select.edgeMode"),
                crate::menu::named("select.faceMode"),
                tr("Whole pieces"),
            ];
            let icons = ["point", "line", "surface", "group"];
            let list: Vec<(&str, &str)> =
                icons.into_iter().zip(says.iter().map(|s| &**s)).collect();
            let mode = self.session.select_mode();
            let on = match mode {
                SelectMode::Face if self.map.whole => 3,
                m => m as usize,
            };
            if let Some(i) = w::choices(ui, look, &list, on) {
                self.map.whole = i == 3;
                let ids = ["select.vertexMode", "select.edgeMode", "select.faceMode"];
                self.run(ids[i.min(2)], &Value::Null);
                if i == 3 && !self.session.parts().faces.is_empty() {
                    self.run("select.mapPiece", &Value::Null);
                }
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if w::tool(ui, look, "fit", &tr("Frame all"), false, w::TALL).clicked() {
                self.map_fit();
            }
            if !editing {
                return;
            }
            let only = self.map.only(self.session.parts());
            let with = |mut v: Value| {
                if let Some(f) = only {
                    v["only"] = json!(f);
                }
                v
            };
            let mut todo = None;
            let pinned = self.map_pinned();
            let list = [
                (
                    "uv.pack",
                    "merge-cells",
                    crate::menu::named("uv.pack"),
                    json!({}),
                ),
                ("uv.join", "link", crate::menu::named("uv.join"), json!({})),
                (
                    "uv.scale",
                    "flip-vertical",
                    tr("Flip up and down"),
                    with(json!({"by": [1, -1]})),
                ),
                (
                    "uv.scale",
                    "flip",
                    tr("Flip sideways"),
                    with(json!({"by": [-1, 1]})),
                ),
                (
                    "uv.rotate",
                    "rotate-ccw",
                    tr("Quarter turn"),
                    with(json!({"angle": 90})),
                ),
                (
                    "uv.relax",
                    "smooth",
                    crate::menu::named("uv.relax"),
                    with(json!({})),
                ),
                (
                    "uv.pin",
                    "pin",
                    if pinned {
                        tr("Unpin in the map")
                    } else {
                        crate::menu::named("uv.pin")
                    },
                    json!({ "clear": pinned }),
                ),
            ];
            // What there is no room for goes in a menu: the first ones, which count least.
            let each = w::TALL + ui.spacing().item_spacing.x;
            let room = (ui.available_width() / each).max(0.0) as usize;
            let over = match room {
                n if n > list.len() => 0,
                n => (list.len() + 2 - n).min(list.len()),
            };
            let (hidden, seen) = list.split_at(over);
            if over > 0 {
                let r = w::tool(ui, look, "more-horizontal", &tr("More"), false, w::TALL);
                egui::Popup::menu(&r).show(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    w::menu_wide(ui, hidden.iter().map(|h| h.2.as_str()), false);
                    for (id, icon, says, params) in hidden.iter().rev() {
                        ui.add_enabled_ui(self.session.can(id).is_ok(), |ui| {
                            if w::menu_row(ui, look, icon, says, "").clicked() {
                                todo = Some((*id, params.clone()));
                                ui.close();
                            }
                        });
                    }
                });
            }
            for (id, icon, says, params) in seen {
                let can = self.session.can(id).is_ok();
                ui.add_enabled_ui(can, |ui| {
                    let on = *id == "uv.pin" && pinned;
                    if w::tool(ui, look, icon, says, on, w::TALL).clicked() {
                        todo = Some((*id, params.clone()));
                    }
                });
            }
            let says = tr("The rest of the piece follows");
            if w::tool(ui, look, "magnet", &says, self.map.follow, w::TALL).clicked() {
                self.map.follow = !self.map.follow;
            }
            if let Some((id, params)) = todo {
                self.run(id, &params);
            }
        });
    }

    fn map_input(&mut self, ui: &Ui, r: &egui::Response) {
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let mods = ui.input(|i| i.modifiers);
        if self.map.work.is_some() {
            let Some(q) = pointer else { return };
            let p = self.map.at(q);
            if let Some(work) = &mut self.map.work {
                work.point(p, mods.command);
            }
            self.map_try();
            ui.ctx().set_cursor_icon(CursorIcon::Move);
            let (down, up, other) = ui.input(|i| {
                let p = &i.pointer;
                (
                    p.primary_pressed(),
                    p.primary_released(),
                    p.secondary_pressed(),
                )
            });
            let held = self.map.work.as_ref().is_some_and(|w| w.held);
            if other {
                self.map.spent = true;
                self.map_end(false);
            } else if (held && up) || (!held && down) {
                self.map.spent = !up;
                self.map_end(true);
            }
            return;
        }
        if self.map.spent {
            self.map.spent = ui.input(|i| i.pointer.any_down());
            return;
        }
        let editing = matches!(self.session.mode(), Mode::Edit(_));
        if r.drag_started() {
            let from = ui.input(|i| i.pointer.press_origin()).or(pointer);
            let left = r.drag_started_by(PointerButton::Primary) && !mods.alt;
            if let (true, true, Some(from)) = (left, editing, from) {
                if self.map_grab(from) {
                    let id = match self.tool {
                        Tool::Rotate => "uv.rotate",
                        Tool::Scale => "uv.scale",
                        _ => "uv.move",
                    };
                    return self.map_begin(id, Some(from), true);
                }
                self.map.press = Some(Press::Box(self.map.at(from)));
            } else {
                self.map.press = Some(Press::Pan);
            }
        }
        if let Some(Press::Pan) = self.map.press {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            let d = r.drag_delta() / self.map.zoom;
            self.map.mid += Vec2::new(-d.x, d.y);
        }
        if r.drag_stopped() {
            if let (Some(Press::Box(a)), Some(q)) = (self.map.press.take(), pointer) {
                self.map_box(a, self.map.at(q), mods.shift);
            }
        }
        if let Some(q) = pointer.filter(|_| r.contains_pointer()) {
            let (wheel, lines, pinch) = ui.input(|i| {
                let mut lines = false;
                let mut sum = egui::Vec2::ZERO;
                for e in &i.events {
                    if let egui::Event::MouseWheel { unit, delta, .. } = e {
                        lines |= *unit != egui::MouseWheelUnit::Point;
                        sum += *delta;
                    }
                }
                (sum, lines, i.zoom_delta())
            });
            if pinch != 1.0 {
                self.map.zoom_at(pinch, q);
            } else if lines {
                self.map.zoom_at((wheel.y * 0.18).clamp(-2.0, 2.0).exp(), q);
            } else if wheel != egui::Vec2::ZERO {
                let d = wheel / self.map.zoom;
                self.map.mid += Vec2::new(-d.x, d.y);
            }
        }
        if r.clicked() && editing {
            if let Some(q) = r.interact_pointer_pos() {
                self.map_click(q, mods.shift);
            }
        }
    }

    /// What there is at a point: the parameters that select it, and the face it is in.
    fn map_hit(&mut self, q: Pos2) -> Option<(Value, u32)> {
        let mesh = self.map_mesh()?;
        let p = self.map.at(q);
        let mode = self.session.select_mode();
        if mode == SelectMode::Face {
            let f = face_at(&mesh, self.session.parts(), p)?;
            return Some((json!({ "faces": [f] }), f));
        }
        let lines = self.map.lines(&mesh);
        let all = lines.outer.iter().chain(&lines.inner);
        let map = &self.map;
        if mode == SelectMode::Edge {
            let near = all
                .map(|l| (away(q, l.at.map(|p| map.to(p))), l))
                .filter(|l| l.0 < NEAR)
                .min_by(|a, b| a.0.total_cmp(&b.0))?;
            let l = near.1;
            return Some((json!({ "edges": [[l.key.0, l.key.1]] }), l.face));
        }
        let mut best: Option<(f32, u32, u32)> = None;
        for f in 0..mesh.face_count() {
            for (v, u) in mesh.face(f).iter().zip(mesh.face_uvs(f)) {
                let d = map.to(*u).distance(q);
                if d < best.map_or(NEAR, |b| b.0) {
                    best = Some((d, *v, f as u32));
                }
            }
        }
        best.map(|b| (json!({ "vertices": [b.1] }), b.2))
    }

    fn map_click(&mut self, q: Pos2, add: bool) {
        let Some((mut what, face)) = self.map_hit(q) else {
            if !add {
                self.run("select.none", &Value::Null);
            }
            return;
        };
        let mut id = "select.parts";
        if self.map.whole && self.session.select_mode() == SelectMode::Face {
            (id, what) = ("select.mapPiece", json!({ "face": face }));
        }
        what["add"] = json!(add);
        what["toggle"] = json!(add);
        self.run(id, &what);
        // A point on a border is in several pieces; this one is meant.
        let points = self.session.select_mode() != SelectMode::Face && !add;
        self.map.only = points.then(|| (face, self.session.parts().clone()));
    }

    /// Makes sure that what is under the pointer is selected, to drag it.
    fn map_grab(&mut self, q: Pos2) -> bool {
        let Some((what, face)) = self.map_hit(q) else {
            return false;
        };
        let parts = self.session.parts();
        if !is_on(parts, &what) {
            self.map_click(q, false);
        } else if self.map.only(parts).is_some() {
            self.map.only = Some((face, parts.clone()));
        }
        true
    }

    fn map_box(&mut self, a: Vec2, b: Vec2, add: bool) {
        let Some(mesh) = self.map_mesh() else { return };
        let (lo, hi) = (a.min(b), a.max(b));
        let has = |p: Vec2| p.cmpge(lo).all() && p.cmple(hi).all();
        let faces = 0..mesh.face_count();
        let mode = self.session.select_mode();
        let mut what = match mode {
            SelectMode::Face => {
                let mut f: BTreeSet<u32> = faces
                    .filter(|f| {
                        let u = mesh.face_uvs(*f);
                        !u.is_empty() && has(u.iter().sum::<Vec2>() / u.len() as f32)
                    })
                    .map(|f| f as u32)
                    .collect();
                if self.map.whole {
                    f = whole_pieces(&mesh, &f);
                }
                json!({ "faces": f })
            }
            SelectMode::Edge => {
                let lines = self.map.lines(&mesh);
                let e: BTreeSet<EdgeKey> = lines
                    .outer
                    .iter()
                    .chain(&lines.inner)
                    .filter(|l| l.at.into_iter().all(has))
                    .map(|l| l.key)
                    .collect();
                json!({ "edges": e.iter().map(|e| [e.0, e.1]).collect::<Vec<_>>() })
            }
            SelectMode::Vertex => {
                let v: BTreeSet<u32> = faces
                    .flat_map(|f| mesh.face(f).iter().zip(mesh.face_uvs(f)))
                    .filter(|(_, u)| has(**u))
                    .map(|(v, _)| *v)
                    .collect();
                json!({ "vertices": v })
            }
        };
        what["add"] = json!(add);
        self.run("select.parts", &what);
    }

    /// The colour picture of the mesh's material, where the map puts it.
    fn map_picture(&mut self, ui: &Ui, paint: &egui::Painter) {
        let editing =
            matches!(self.session.mode(), Mode::Edit(_)) && !self.session.parts().is_empty();
        let scene = self.session.scene();
        let found = self.session.active().and_then(|o| {
            let used = o.mesh()?.slots.iter().flatten();
            let t: Texture = used
                .filter_map(|s| scene.materials.iter().find(|m| m.id == *s))
                .find_map(|m| m.base_texture)?;
            let i = scene.images.iter().find(|i| i.id == t.image)?;
            Some((t, i.clone()))
        });
        let Some((t, image)) = found else { return };
        let key = Arc::as_ptr(&image.bytes) as usize;
        if let Some((k, img)) = self.map.reading.as_ref().and_then(|r| r.try_recv().ok()) {
            self.map.reading = None;
            let how = egui::TextureOptions::LINEAR_REPEAT;
            let img = img.map(|i| ui.ctx().load_texture("texture map", i, how));
            self.map.picture = Some((k, img));
        }
        if self.map.picture.as_ref().is_none_or(|p| p.0 != key) && self.map.reading.is_none() {
            let (send, get) = channel();
            let ctx = ui.ctx().clone();
            let read = move || {
                let _ = send.send((key, small_picture(&image, SHARP)));
                ctx.request_repaint();
            };
            if std::thread::Builder::new().spawn(read).is_ok() {
                self.map.reading = Some(get);
            }
        }
        let Some((_, Some(tex))) = self.map.picture.as_ref().filter(|p| p.0 == key) else {
            return;
        };
        let mut quad = egui::Mesh::with_texture(tex.id());
        for c in [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y] {
            let at = t.place(c);
            quad.vertices.push(egui::epaint::Vertex {
                pos: self.map.to(c),
                uv: pos2(at.x, 1.0 - at.y),
                color: Color32::WHITE,
            });
        }
        quad.indices.extend([0, 1, 2, 0, 2, 3]);
        paint.add(quad);
        if editing {
            // What is selected has to stand out from any picture.
            let gray = if theme::mode(ui.ctx()).is_dark() {
                0x2B
            } else {
                0xF2
            };
            let page = Rect::from_two_pos(self.map.to(Vec2::ZERO), self.map.to(Vec2::ONE));
            let veil = Color32::from_gray(gray).gamma_multiply(0.55);
            paint.rect_filled(page, CornerRadius::ZERO, veil);
        }
    }

    fn map_draw(&mut self, ui: &Ui, look: &Look, paint: &egui::Painter) {
        let Some(mesh) = self.map_mesh().filter(|m| m.has_uvs()) else {
            return;
        };
        let lines = self.map.lines(&mesh);
        let editing = matches!(self.session.mode(), Mode::Edit(_));
        let p = &look.palette;
        let [r, g, b] = theme::viewport(theme::mode(ui.ctx())).accent;
        let accent = Color32::from(egui::Rgba::from_srgba_unmultiplied(
            (r * 255.0) as u8,
            (g * 255.0) as u8,
            (b * 255.0) as u8,
            255,
        ));
        let map = &self.map;
        let parts = self.session.parts();
        if editing {
            let mut fill = egui::Mesh::default();
            for f in parts.faces.iter().map(|f| *f as usize) {
                if f >= mesh.face_count() {
                    continue;
                }
                let from = fill.vertices.len() as u32;
                for u in mesh.face_uvs(f) {
                    fill.colored_vertex(map.to(*u), accent.gamma_multiply(0.6));
                }
                mesh.triangles_of(f, |t| {
                    fill.indices.extend(t.map(|i| from + i as u32));
                });
            }
            paint.add(fill);
        }
        let seen = self.map.rect.expand(4.0);
        let ink = color(p.text_primary);
        let thin = Stroke::new(1.0, ink.gamma_multiply(0.5));
        let thick = Stroke::new(1.6, theme::seam(theme::mode(ui.ctx())));
        for (list, how) in [(&lines.inner, thin), (&lines.outer, thick)] {
            let near = list
                .iter()
                .map(|l| l.at.map(|p| map.to(p)))
                .filter(|at| seen.intersects(Rect::from_two_pos(at[0], at[1])));
            if list.len() > SMOOTH {
                paint.add(plain_lines(near, how));
            } else {
                near.for_each(|at| {
                    paint.line_segment(at, how);
                });
            }
        }
        if !editing {
            return;
        }
        let mode = parts.mode;
        if mode == SelectMode::Edge {
            let on = Stroke::new(3.0, accent);
            for l in lines.outer.iter().chain(&lines.inner) {
                if parts.edges.contains(&l.key) {
                    paint.line_segment(l.at.map(|p| map.to(p)), on);
                }
            }
        }
        if mode == SelectMode::Vertex && mesh.corner_count() <= MOST * 2 {
            let mut done = BTreeSet::new();
            for f in 0..mesh.face_count() {
                for (v, u) in mesh.face(f).iter().zip(mesh.face_uvs(f)) {
                    let q = map.to(*u);
                    let on = parts.verts.contains(v);
                    if seen.contains(q) && done.insert((q.x as i32, q.y as i32, on)) {
                        let (r, c) = if on { (4.0, accent) } else { (2.2, ink) };
                        paint.circle_filled(q, r, c);
                    }
                }
            }
        }
        self.map_pins(&mesh, look, paint, theme::pin(theme::mode(ui.ctx())));
    }

    /// The points that hold still, over all others.
    fn map_pins(&self, mesh: &Mesh, look: &Look, paint: &egui::Painter, how: Color32) {
        let pins = mesh.pins();
        if pins.is_empty() {
            return;
        }
        let rim = Stroke::new(1.5, color(look.palette.surface_panel));
        let seen = self.map.rect.expand(8.0);
        let mut done = BTreeSet::new();
        for f in 0..mesh.face_count() {
            for (v, u) in mesh.face(f).iter().zip(mesh.face_uvs(f)) {
                let q = self.map.to(*u);
                if pins.contains(v) && seen.contains(q) && done.insert((q.x as i32, q.y as i32)) {
                    let r = 5.5;
                    let ring = [vec2(r, 0.0), vec2(0.0, r), vec2(-r, 0.0), vec2(0.0, -r)];
                    let ring = ring.map(|d| q + d).to_vec();
                    paint.add(egui::Shape::convex_polygon(ring, how, rim));
                }
            }
        }
    }

    /// Goes into the mesh that is active, to work on its map.
    pub fn map_enter(&mut self) {
        self.tab = Tab::Object;
        self.map.open = true;
        self.map.zoom = 0.0;
        if self.session.mode() == Mode::Object && self.session.can("mode.toggle").is_ok() {
            self.run("mode.toggle", &Value::Null);
            self.run("select.faceMode", &Value::Null);
            self.run("select.none", &Value::Null);
        }
    }
}

/// A picture not much larger than `most` across.
pub fn small_picture(image: &relieve_scene::Image, most: usize) -> Option<egui::ColorImage> {
    let px = image.decode().ok()?;
    let (w, h) = (px.width as usize, px.height as usize);
    let by = w.max(h).div_ceil(most).max(1);
    let (sw, sh) = ((w / by).max(1), (h / by).max(1));
    let mut out = Vec::with_capacity(sw * sh * 4);
    for y in 0..sh {
        for x in 0..sw {
            let i = (y * by * w + x * by) * 4;
            out.extend_from_slice(px.rgba.get(i..i + 4)?);
        }
    }
    Some(egui::ColorImage::from_rgba_unmultiplied([sw, sh], &out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work(id: &'static str) -> Work {
        Work {
            id,
            from: Vec2::new(1.0, 0.0),
            now: Vec2::new(1.0, 0.0),
            pivot: Vec2::ZERO,
            lock: None,
            typed: String::new(),
            held: true,
            snap: false,
            around: 0.0,
            only: None,
            follow: false,
        }
    }

    #[test]
    fn the_hand_becomes_what_the_command_needs() {
        let mut m = work("uv.move");
        m.point(Vec2::new(1.24, 0.1), true);
        assert_eq!(m.params(5.0), json!({ "by": [0.25, 0.125] }));
        m.lock = Some(1);
        assert_eq!(m.params(5.0), json!({ "by": [0.0, 0.125] }));
        m.typed = "-2".into();
        assert_eq!(m.params(5.0), json!({ "by": [0.0, -2.0] }));
        let mut r = work("uv.rotate");
        for p in [Vec2::Y, -Vec2::X, -Vec2::Y] {
            r.point(p, false);
        }
        assert!((r.params(5.0)["angle"].as_f64().unwrap() - 270.0).abs() < 0.01);
        let mut s = work("uv.scale");
        s.point(Vec2::new(0.0, 2.0), false);
        s.lock = Some(0);
        assert_eq!(s.params(5.0)["by"], json!([2.0, 1.0]));
    }

    #[test]
    fn what_is_hit_is_selected_or_not() {
        let mut parts = Selection::default();
        parts.verts.insert(3);
        parts.edges.insert(edge_key(4, 2));
        assert!(is_on(&parts, &json!({ "vertices": [3] })));
        assert!(!is_on(&parts, &json!({ "vertices": [4] })));
        assert!(is_on(&parts, &json!({ "edges": [[2, 4]] })));
        assert!(!is_on(&parts, &json!({ "faces": [0] })));
    }

    #[test]
    fn a_point_is_found_in_a_face_that_bends_in() {
        let l = [(0., 0.), (2., 0.), (2., 1.), (1., 1.), (1., 2.), (0., 2.)];
        let l = l.map(|(x, y)| Vec2::new(x, y));
        assert!(inside(&l, Vec2::new(0.5, 1.5)));
        assert!(!inside(&l, Vec2::new(1.5, 1.5)));
    }
}
