// SPDX-License-Identifier: MIT OR Apache-2.0
//! The 3D view: what it shows, how one goes around in it, and what the pointer does there.

use crate::app::{App, Tool};
use crate::gesture::{self, Before, Gesture, Hold, Kind, Lock};
use crate::i18n::tr;
use crate::jobs::{self, Tracing};
use crate::menu;
use crate::ruler::Ruler;
use crate::settings::Drag;
use crate::theme;
use crate::widgets::{self as w, icon};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, Key, PointerButton, Pos2, Rect, Sense,
    Stroke, StrokeKind, Ui,
};
use glam::{Vec2, Vec3};
use nodalia_theme::creator::Look;
use nodalia_theme::for_egui::color;
use relieve_engine::Mode;
use relieve_mesh::{SelectMode, Selection};
use relieve_scene::{Camera, CameraKind, Light, LightKind, ObjectId, ObjectKind};
use relieve_viewport::{
    object_at, objects_in, part_at, parts_in, Cage, Eye, Marks, Order, Painter, Part, Shading,
    Side, View,
};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// How the scene is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shade {
    Wire,
    Solid,
    Material,
    /// As in the final picture.
    Rendered,
}

const FULL: Rect = Rect {
    min: Pos2::ZERO,
    max: pos2(1.0, 1.0),
};

/// What a press on the view became.
#[derive(Clone, Debug, PartialEq)]
enum Press {
    /// A handle of the selection's own.
    Handle,
    /// A box to select, from here.
    Box(Vec2),
    Orbit,
    Pan,
    Zoom,
}

/// The rendered view.
struct Live {
    of: (u64, Eye, Option<ObjectId>, [u32; 2]),
    job: Tracing,
    picture: Option<egui::TextureHandle>,
}

pub struct ViewState {
    pub eye: Eye,
    /// Through the scene's camera instead.
    pub by_camera: bool,
    pub shade: Shade,
    /// Shows and selects what is behind.
    pub through: bool,
    painter: Option<Painter>,
    state: Option<eframe::egui_wgpu::RenderState>,
    shown: Option<egui::TextureId>,
    /// What that picture is of, to draw it again only when something changes.
    drawn: Option<Drawn>,
    press: Option<Press>,
    /// The press that is still down ended a gesture, and does nothing else.
    spent: bool,
    live: Option<Live>,
    /// The last still picture of the rendered view, shown until there is another.
    moved: Instant,
    pub rect: Rect,
    pub errors: Option<String>,
    pub ruler: Ruler,
}

pub fn at(p: Pos2, r: Rect) -> Vec2 {
    Vec2::new(p.x - r.left(), p.y - r.top())
}

pub fn to(p: Vec2, r: Rect) -> Pos2 {
    pos2(r.left() + p.x, r.top() + p.y)
}

impl ViewState {
    pub fn new(state: Option<eframe::egui_wgpu::RenderState>) -> ViewState {
        let painter = state
            .as_ref()
            .map(|s| Painter::new(s.device.clone(), s.queue.clone()));
        ViewState {
            eye: Eye::default(),
            by_camera: false,
            shade: Shade::Solid,
            through: false,
            painter,
            state,
            shown: None,
            drawn: None,
            press: None,
            spent: false,
            live: None,
            moved: Instant::now(),
            rect: Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0)),
            errors: None,
            ruler: Ruler::default(),
        }
    }

    pub fn size(&self) -> Vec2 {
        Vec2::new(self.rect.width().max(1.0), self.rect.height().max(1.0))
    }

    /// The press that is down has done what it had to, and does nothing else.
    pub fn end_press(&mut self) {
        self.spent = true;
    }

    pub fn samples(&self) -> Option<(u32, u32)> {
        let l = self.live.as_ref()?;
        Some((l.job.passes(), l.job.samples))
    }
}

/// The handles that move, turn and scale the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Handle {
    kind: Kind,
    lock: Lock,
}

fn command_of(k: Kind) -> &'static str {
    match k {
        Kind::Rotate => "transform.rotate",
        Kind::Scale => "transform.scale",
        _ => "transform.move",
    }
}

/// All that the picture of the 3D view depends on.
#[derive(PartialEq)]
struct Drawn {
    revision: u64,
    view: View,
    scale: f32,
    shade: Shade,
    colors: relieve_viewport::Colors,
    selected: Vec<ObjectId>,
    mode: Mode,
    parts: Option<Selection>,
    marks: Marks,
    grid: bool,
    plane: [Vec3; 2],
    through: bool,
}

impl App {
    /// The mode of what is behind the scene, which may not be the window's.
    fn view_mode(&self, ctx: &egui::Context) -> nodalia_theme::Mode {
        let own = theme::mode(ctx).is_dark();
        if self.settings.backdrop.dark(own) {
            nodalia_theme::Mode::Dark
        } else {
            nodalia_theme::Mode::Light
        }
    }

    fn view_dark(&self, ctx: &egui::Context) -> bool {
        self.view_mode(ctx).is_dark()
    }

    /// The camera the view looks through, if it does.
    pub fn view_camera(&self) -> Option<(ObjectId, Camera, glam::Mat4)> {
        if !self.view.by_camera {
            return None;
        }
        let s = self.session.scene();
        let id = s.camera?;
        let ObjectKind::Camera(c) = s.object(id)?.kind else {
            return None;
        };
        let m = s.matrices().get(&id).copied()?;
        let (_, turn, at) = m.to_scale_rotation_translation();
        let place = glam::Mat4::from_rotation_translation(turn, at);
        place.is_finite().then_some((id, c, place))
    }

    /// The part of the view the camera's picture fills.
    fn frame_in(&self, size: Vec2) -> Vec2 {
        let r = self.session.scene().render;
        let shape = r.width.max(1) as f32 / r.height.max(1) as f32;
        let room = (size - Vec2::splat(56.0)).max(Vec2::splat(40.0));
        let wide = room.x.min(room.y * shape);
        Vec2::new(wide, wide / shape)
    }

    /// Where the view is seen from.
    pub fn looking(&self) -> View {
        let size = self.view.size();
        match self.view_camera() {
            Some((_, c, place)) => {
                let frame = self.frame_in(size);
                let half = c.half_extent(frame.x, frame.y) * size / frame;
                match c.kind {
                    CameraKind::Perspective { .. } => View::deep(place, half, c.near, size),
                    CameraKind::Orthographic { .. } => {
                        View::flat(place, half, c.far.min(1e4), size)
                    }
                }
            }
            None => self.view.eye.view(size),
        }
    }

    /// The box around what is selected, or around everything.
    fn extent(&mut self, selected: bool) -> Option<(Vec3, Vec3)> {
        let scene = self.session.scene();
        let places = scene.matrices();
        let mut all: Vec<Vec3> = Vec::new();
        if let (true, Mode::Edit(id)) = (selected, self.session.mode()) {
            let m = places.get(&id)?;
            let mesh = &self.session.editing().ok()?.1.mesh;
            let of = &self.session.parts().verts;
            all.extend(
                of.iter()
                    .filter_map(|v| mesh.positions().get(*v as usize))
                    .map(|p| m.transform_point3(*p)),
            );
        } else {
            for o in &scene.objects {
                if !scene.is_shown(o.id) || (selected && !self.session.selected().contains(&o.id)) {
                    continue;
                }
                let Some(m) = places.get(&o.id) else { continue };
                match o.mesh() {
                    Some(d) => {
                        let Some((lo, hi)) = self.ev.get(scene, o.id, d).mesh.bounds() else {
                            continue;
                        };
                        for i in 0..8 {
                            let pick =
                                |b: usize, a: f32, c: f32| if i >> b & 1 == 0 { a } else { c };
                            let p = Vec3::new(
                                pick(0, lo.x, hi.x),
                                pick(1, lo.y, hi.y),
                                pick(2, lo.z, hi.z),
                            );
                            all.push(m.transform_point3(p));
                        }
                    }
                    // Lights and cameras stand far from what is looked at.
                    None if selected => {
                        let p = m.w_axis.truncate();
                        all.extend([p - 0.5, p + 0.5]);
                    }
                    None => {}
                }
            }
        }
        let lo = all.iter().copied().reduce(Vec3::min)?;
        let hi = all.iter().copied().reduce(Vec3::max)?;
        Some((lo, hi))
    }

    /// Brings what is selected, or everything, into view.
    pub fn frame(&mut self, selected: bool) {
        let found = self.extent(selected).or_else(|| self.extent(false));
        if let Some((lo, hi)) = found {
            let s = self.view.size();
            self.view.by_camera = false;
            self.view.eye.frame(lo, hi, s.x / s.y);
            if (hi - lo).length() < 1e-3 {
                self.view.eye.distance = 2.0;
            }
        }
    }

    pub fn look_from(&mut self, side: Side) {
        self.view.by_camera = false;
        let flat = self.view.eye.flat;
        self.view.eye.look_from(side);
        if !self.settings.flat_views {
            self.view.eye.flat = flat;
        }
    }

    /// Starts doing something with the pointer. With nothing to do it says why.
    pub fn begin(&mut self, id: &'static str, kind: Kind, from: Option<Vec2>, held: bool) {
        if let Err(e) = self.session.can(id) {
            self.fail(&e.0);
            return;
        }
        self.finish(false);
        let mut pivot = self.session.pivot().unwrap_or_default();
        let from = from.unwrap_or_else(|| self.view.size() * 0.5);
        let mut g = Gesture::new(id, kind, from, pivot);
        g.held = held;
        g.editing = matches!(self.session.mode(), Mode::Edit(_));
        g.near = if self.near_on { self.near } else { 0.0 };
        g.turn = self.session.turn();
        let id_of = self.session.active().map(|o| o.id);
        let places = self.session.scene().matrices();
        g.place = id_of
            .and_then(|i| places.get(&i).copied())
            .unwrap_or_default();
        if let Ok((_, d)) = self.session.editing() {
            let mesh = d.mesh.clone();
            if kind == Kind::Extrude {
                let faces = &self.session.parts().faces;
                let n: Vec3 = faces
                    .iter()
                    .filter(|f| (**f as usize) < mesh.face_count())
                    .map(|f| mesh.face_area_vector(*f as usize))
                    .sum();
                g.normal = n.normalize_or(Vec3::Z);
            }
            if kind == Kind::Cut {
                let topo = self.session.topology(&mesh);
                // With one edge selected there is nothing to look for.
                let edges = &self.session.parts().edges;
                g.edge = (edges.len() == 1).then(|| edges.first().copied()).flatten();
                g.sliding = g.edge.is_some();
                g.before = Some(Before { mesh, topo });
                pivot = g.pivot;
            }
        }
        g.pivot = pivot;
        g.step = self.settings.move_step;
        g.turn_step = self.settings.turn_step;
        g.unit = self.session.scene().units;
        self.gesture = Some(g);
        self.refresh();
    }

    /// Shows what the gesture does where the pointer is.
    pub fn refresh(&mut self) {
        let view = self.looking();
        let Some(g) = &self.gesture else { return };
        if !g.is_ready() {
            self.session.cancel();
            return;
        }
        let (id, p) = (g.id, g.params(&view));
        self.view.errors = self.session.preview(id, &p).err().map(|e| e.0);
    }

    /// Ends the gesture, keeping it or not.
    pub fn finish(&mut self, keep: bool) {
        self.map_end(keep);
        let Some(g) = self.gesture.take() else { return };
        self.view.errors = None;
        if !keep || !g.is_ready() {
            self.session.cancel();
            return;
        }
        let p = g.params(&self.looking());
        if g.near > 0.0 {
            self.near = g.near;
        }
        if let Err(e) = self.session.commit(g.id, &p) {
            self.fail(&e.0);
        }
    }

    /// The keys that count while a gesture goes on. All others wait.
    pub fn gesture_keys(&mut self, ctx: &egui::Context) {
        let events = ctx.input(|i| i.events.clone());
        for e in events {
            let Some(g) = &mut self.gesture else { return };
            match e {
                egui::Event::Text(t) => {
                    g.type_in(&t);
                }
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => match key {
                    Key::X | Key::Y | Key::Z => {
                        let i = match key {
                            Key::X => 0,
                            Key::Y => 1,
                            _ => 2,
                        };
                        g.press_axis(if modifiers.shift {
                            Lock::Plane(i)
                        } else {
                            Lock::Axis(i)
                        });
                    }
                    Key::O if g.editing => {
                        self.near_on = !self.near_on;
                        g.near = if self.near_on { self.near } else { 0.0 };
                    }
                    Key::ArrowUp | Key::PageUp => g.wheel(true),
                    Key::ArrowDown | Key::PageDown => g.wheel(false),
                    Key::Backspace => {
                        g.typed.pop();
                    }
                    Key::Escape => return self.finish(false),
                    Key::Enter => return self.finish(true),
                    _ => {}
                },
                _ => {}
            }
        }
        self.refresh();
    }

    fn handles(&self) -> Option<(Tool, Vec3, f32)> {
        if self.brush.open
            || matches!(self.tool, Tool::Select | Tool::Measure)
            || self.gesture.is_some()
            || !self.settings.gizmo
        {
            return None;
        }
        self.session.can("transform.move").ok()?;
        let at = self.session.pivot()?;
        let view = self.looking();
        view.project(at)?;
        Some((self.tool, at, view.scale_at(at) * 78.0))
    }

    /// The lines of each handle on the surface.
    fn handle_lines(&self, view: &View) -> Vec<(Handle, Vec<Vec2>)> {
        let Some((tool, mid, size)) = self.handles() else {
            return Vec::new();
        };
        let turn = if self.own_axes {
            self.session.turn()
        } else {
            glam::Quat::IDENTITY
        };
        let on = |p: Vec3| view.project(p).map(|p| p.0);
        let mut out = Vec::new();
        for (i, a) in Vec3::AXES.into_iter().enumerate() {
            let a = turn * a;
            let lock = Lock::Axis(i);
            match tool {
                Tool::Rotate => {
                    let u = a.any_orthonormal_vector();
                    let v = a.cross(u);
                    // Only the half that faces the eye, as on a ball.
                    let mut run = Vec::new();
                    let eye = view.ahead();
                    let n = 72;
                    let start = (0..n).find(|k| {
                        let d = |k: i32| {
                            let t = k as f32 / n as f32 * std::f32::consts::TAU;
                            (u * t.cos() + v * t.sin()).dot(eye)
                        };
                        d(*k) <= 0.0 && d(k - 1) > 0.0
                    });
                    let whole = start.is_none();
                    let start = start.unwrap_or(0);
                    for k in start..=start + n {
                        let t = k as f32 / n as f32 * std::f32::consts::TAU;
                        let d = u * t.cos() + v * t.sin();
                        if !whole && d.dot(eye) > 0.02 {
                            break;
                        }
                        run.extend(on(mid + d * size));
                    }
                    out.push((
                        Handle {
                            kind: Kind::Rotate,
                            lock,
                        },
                        run,
                    ));
                }
                _ => {
                    let kind = if tool == Tool::Scale {
                        Kind::Scale
                    } else {
                        Kind::Move
                    };
                    let ends = [on(mid + a * size * 0.16), on(mid + a * size)];
                    let run: Vec<Vec2> = ends.into_iter().flatten().collect();
                    // One that looks at the eye cannot be held.
                    if run.len() == 2 && run[0].distance(run[1]) > 12.0 {
                        out.push((Handle { kind, lock }, run));
                    }
                }
            }
        }
        if tool == Tool::Move {
            for i in 0..3 {
                let (a, b) = (
                    turn * Vec3::AXES[(i + 1) % 3],
                    turn * Vec3::AXES[(i + 2) % 3],
                );
                if (turn * Vec3::AXES[i]).dot(view.ahead()).abs() < 0.15 {
                    continue;
                }
                let c = |x: f32, y: f32| on(mid + (a * x + b * y) * size);
                let quad = [c(0.3, 0.3), c(0.5, 0.3), c(0.5, 0.5), c(0.3, 0.5)];
                let run: Vec<Vec2> = quad.into_iter().flatten().collect();
                if run.len() == 4 {
                    out.push((
                        Handle {
                            kind: Kind::Move,
                            lock: Lock::Plane(i),
                        },
                        run,
                    ));
                }
            }
        }
        out
    }

    fn handle_at(&self, view: &View, p: Vec2) -> Option<Handle> {
        let lines = self.handle_lines(view);
        let mut best = (8.0, None);
        for (h, run) in &lines {
            if matches!(h.lock, Lock::Plane(_)) {
                let mid = run.iter().sum::<Vec2>() / 4.0;
                if mid.distance(p) < 9.0 {
                    return Some(*h);
                }
                continue;
            }
            for s in run.windows(2) {
                let d = s[1] - s[0];
                let t = ((p - s[0]).dot(d) / d.length_squared().max(1e-6)).clamp(0.0, 1.0);
                let far = p.distance(s[0] + d * t);
                if far < best.0 {
                    best = (far, Some(*h));
                }
            }
        }
        if best.1.is_none() {
            // The middle holds them all.
            let (tool, mid, _) = self.handles()?;
            let near = view.project(mid)?.0.distance(p) < 11.0;
            let kind = match tool {
                Tool::Scale => Kind::Scale,
                Tool::Move => Kind::Move,
                _ => return None,
            };
            return near.then_some(Handle {
                kind,
                lock: Lock::Free,
            });
        }
        best.1
    }

    fn draw_handles(&self, ui: &Ui, look: &Look, rect: Rect, view: &View, over: Option<Handle>) {
        let dark = self.view_dark(ui.ctx());
        let axes = theme::axes(dark);
        let paint = ui.painter().with_clip_rect(rect);
        let lit = color(look.palette.text_primary);
        for (h, run) in self.handle_lines(view) {
            let run: Vec<Pos2> = run.into_iter().map(|p| to(p, rect)).collect();
            let (Lock::Axis(i) | Lock::Plane(i)) = h.lock else {
                continue;
            };
            let c = if over == Some(h) { lit } else { axes[i.min(2)] };
            if matches!(h.lock, Lock::Plane(_)) {
                paint.add(egui::Shape::convex_polygon(
                    run,
                    c.gamma_multiply(0.75),
                    Stroke::NONE,
                ));
                continue;
            }
            let (Some(a), Some(b)) = (run.first().copied(), run.last().copied()) else {
                continue;
            };
            let thick = if over == Some(h) { 3.5 } else { 2.5 };
            paint.add(egui::Shape::line(run, Stroke::new(thick, c)));
            match h.kind {
                Kind::Move => {
                    let d = (b - a).normalized();
                    let n = d.rot90();
                    let tip = [b + d * 11.0, b + n * 5.0, b - n * 5.0];
                    paint.add(egui::Shape::convex_polygon(tip.to_vec(), c, Stroke::NONE));
                }
                Kind::Scale => {
                    let r = Rect::from_center_size(b, vec2(9.0, 9.0));
                    paint.rect_filled(r, CornerRadius::same(2), c);
                }
                _ => {}
            }
        }
        if let Some((tool, mid, _)) = self.handles() {
            if let Some((p, _)) = view.project(mid).filter(|_| tool != Tool::Rotate) {
                let hot = over.is_some_and(|h| h.lock == Lock::Free);
                let r = if hot { 6.0 } else { 5.0 };
                paint.circle_filled(
                    to(p, rect),
                    r,
                    lit.gamma_multiply(if hot { 1.0 } else { 0.8 }),
                );
            }
        }
    }

    /// Selects what is under the pointer.
    fn click(&mut self, view: &View, p: Vec2, add: bool, ring: bool, loops: bool) {
        match self.session.mode() {
            Mode::Object => {
                let marks = self.marks(view);
                let hit = object_at(self.session.scene(), &mut self.ev, view, &marks, p);
                match hit {
                    Some(u) => {
                        let more = json!({"objects": [u.id], "add": add, "toggle": add});
                        self.run("select.objects", &more);
                    }
                    None if !add => self.run("select.none", &Value::Null),
                    None => {}
                }
            }
            Mode::Edit(_) => {
                let Ok((id, d)) = self.session.editing() else {
                    return;
                };
                let mesh = d.mesh.clone();
                let topo = self.session.topology(&mesh);
                let place = self.session.scene().matrices().get(&id).copied();
                let place = place.unwrap_or_default();
                let mode = if loops {
                    SelectMode::Edge
                } else {
                    self.session.select_mode()
                };
                let hit = part_at(&mesh, &topo, &place, view, mode, p, self.view.through);
                match hit {
                    Some(Part::Edge((a, b))) if loops => {
                        let what = json!({"edge": [a, b], "ring": ring, "add": add});
                        self.run("select.loop", &what);
                    }
                    Some(part) => {
                        let mut what = parts_json(&[part]);
                        what["add"] = json!(add);
                        what["toggle"] = json!(add);
                        self.run("select.parts", &what);
                    }
                    None if !add => self.run("select.none", &Value::Null),
                    None => {}
                }
            }
        }
    }

    fn boxed(&mut self, view: &View, a: Vec2, b: Vec2, add: bool) {
        match self.session.mode() {
            Mode::Object => {
                let marks = self.marks(view);
                let all = objects_in(self.session.scene(), &mut self.ev, view, &marks, a, b);
                self.run("select.objects", &json!({"objects": all, "add": add}));
            }
            Mode::Edit(_) => {
                let Ok((id, d)) = self.session.editing() else {
                    return;
                };
                let mesh = d.mesh.clone();
                let topo = self.session.topology(&mesh);
                let place = self.session.scene().matrices().get(&id).copied();
                let place = place.unwrap_or_default();
                let mode = self.session.select_mode();
                let all = parts_in(&mesh, &topo, &place, view, mode, a, b, self.view.through);
                let mut what = parts_json(&all);
                what["add"] = json!(add);
                self.run("select.parts", &what);
            }
        }
    }

    fn marks(&self, view: &View) -> Marks {
        let skip = self.view_camera().map(|c| c.0);
        if self.view.shade == Shade::Rendered {
            return Marks::default();
        }
        Marks::of(self.session.scene(), skip, |p| view.scale_at(p) * 26.0)
    }

    /// The view, in an island of its own.
    pub fn show_view(&mut self, ui: &mut Ui, look: &Look, island: Rect) {
        let p = look.palette;
        ui.painter().rect_filled(
            island,
            CornerRadius::same(nodalia_theme::creator::layout::ISLAND_RADIUS),
            color(p.surface_panel),
        );
        let head = Rect::from_min_size(island.min, vec2(island.width(), 40.0));
        let rect = Rect::from_min_max(pos2(island.left(), head.bottom()), island.max);
        self.view.rect = rect;
        self.view_head(ui, look, head);
        let view = self.looking();
        let r = ui.interact(rect, ui.scope_id().with("view"), Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, tr("3D view")));
        self.view_input(ui, &view, &r);
        let view = self.looking();
        self.draw_scene(ui, look, rect, &view);
        let over = r
            .hover_pos()
            .filter(|_| self.view.press.is_none())
            .and_then(|q| self.handle_at(&view, at(q, rect)));
        self.draw_over(ui, look, rect, &view, over);
        self.view_axes(ui, look, rect);
        self.view_says(ui, look, rect, &view);
        self.adjust_panel(ui, look, rect);
        if over.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
        match self.view.press {
            Some(Press::Pan) => ui.ctx().set_cursor_icon(CursorIcon::Grabbing),
            Some(Press::Box(_)) => ui.ctx().set_cursor_icon(CursorIcon::Crosshair),
            None if self.brush.open && r.hovered() => {
                if let Some(c) = self.brush_cursor() {
                    ui.ctx().set_cursor_icon(c);
                }
            }
            None if self.tool == Tool::Measure && r.hovered() => {
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            }
            _ => {}
        }
        if self.gesture.is_some() && r.contains_pointer() {
            ui.ctx().set_cursor_icon(match self.gesture.as_ref() {
                Some(g) if g.kind == Kind::Cut => CursorIcon::Crosshair,
                _ => CursorIcon::Move,
            });
        }
    }

    fn view_input(&mut self, ui: &Ui, view: &View, r: &egui::Response) {
        let rect = r.rect;
        let (mods, wheel, pinch, touch) = ui.input(|i| {
            let mut wheel = Vec2::ZERO;
            let mut touch = false;
            for e in &i.events {
                if let egui::Event::MouseWheel { unit, delta, .. } = e {
                    // Trackpads give points; wheels, lines.
                    touch |= *unit == egui::MouseWheelUnit::Point;
                    let k = if touch { 1.0 } else { 50.0 };
                    wheel += Vec2::new(delta.x, delta.y) * k;
                }
            }
            (i.modifiers, wheel, i.zoom_delta(), touch)
        });
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let hold = Hold {
            snap: mods.command,
            fine: mods.shift,
        };
        if self.gesture.is_some() {
            let Some(q) = pointer else { return };
            let p = at(q, rect);
            if r.contains_pointer() && wheel.y != 0.0 {
                if let Some(g) = &mut self.gesture {
                    g.wheel(wheel.y > 0.0);
                }
            }
            self.look_for_edge(view, p);
            if let Some(g) = &mut self.gesture {
                g.point(view, p, hold);
            }
            self.refresh();
            let (down, up, other) = ui.input(|i| {
                (
                    i.pointer.primary_pressed(),
                    i.pointer.primary_released(),
                    i.pointer.secondary_pressed(),
                )
            });
            let held = self.gesture.as_ref().is_some_and(|g| g.held);
            if other {
                self.view.spent = true;
                self.finish(false);
            } else if held && up {
                self.finish(true);
                self.view.press = None;
            } else if !held && down && r.contains_pointer() {
                self.view.spent = !up;
                self.press_in_gesture();
            }
            return;
        }
        if self.map.is_working() {
            self.view.spent = true;
            return;
        }
        if self.view.spent {
            self.view.spent = ui.input(|i| i.pointer.any_down());
            return;
        }
        let brushing = self.brush.open && self.view.shade != Shade::Rendered;
        if brushing && self.view.press.is_none() && self.sculpt(ui, view, r) {
            return;
        }
        let ruling = !self.brush.open && self.tool == Tool::Measure;
        if ruling && !mods.alt {
            self.rule(ui, view, r);
        }
        // Around.
        let keys = (mods.alt, mods.shift, mods.command);
        if r.drag_started() {
            let from = ui.input(|i| i.pointer.press_origin()).or(pointer);
            let p = from.map(|q| at(q, rect)).unwrap_or_default();
            let middle = r.drag_started_by(PointerButton::Middle);
            let left = r.drag_started_by(PointerButton::Primary);
            let turn = middle || (left && keys.0);
            self.view.press = if turn && keys.2 {
                Some(Press::Zoom)
            } else if turn && (keys.1 != (self.settings.drag == Drag::Pan)) {
                Some(Press::Pan)
            } else if turn || r.drag_started_by(PointerButton::Secondary) {
                Some(Press::Orbit)
            } else if let Some(h) = self.handle_at(view, p).filter(|_| left) {
                self.begin(command_of(h.kind), h.kind, Some(p), true);
                if let Some(g) = &mut self.gesture {
                    g.lock = h.lock;
                    g.local = self.own_axes && h.lock != Lock::Free;
                }
                Some(Press::Handle)
            } else if left && !ruling && !brushing {
                Some(Press::Box(p))
            } else {
                None
            };
            if let (Some(Press::Orbit), true) = (&self.view.press, self.settings.around_selection) {
                self.around_selected();
            }
        }
        let d = r.drag_delta();
        let d = Vec2::new(d.x, d.y);
        if d != Vec2::ZERO {
            match self.view.press {
                Some(Press::Orbit) => self.orbit(d),
                Some(Press::Pan) => self.pan(d),
                Some(Press::Zoom) => self.zoom(-d.y, None),
                _ => {}
            }
        }
        if r.drag_stopped() {
            if let (Some(Press::Box(a)), Some(q)) = (self.view.press.take(), pointer) {
                self.boxed(view, a, at(q, rect), keys.1);
            }
        }
        if r.contains_pointer() {
            let p = pointer.map(|q| at(q, rect));
            if pinch != 1.0 {
                self.zoom(pinch.ln() * 200.0, p);
            } else if wheel != Vec2::ZERO {
                if !touch || keys.2 {
                    self.zoom(wheel.y, p);
                } else if keys.1 {
                    self.pan(wheel);
                } else {
                    self.orbit(wheel);
                }
            }
        }
        if ruling || self.brush.open {
            return;
        }
        if r.clicked() {
            if let Some(q) = r.interact_pointer_pos() {
                self.click(view, at(q, rect), keys.1, keys.2, keys.0);
            }
        }
        if r.double_clicked() && self.session.mode() == Mode::Object {
            self.run("mode.toggle", &Value::Null);
        }
    }

    /// A press while something goes on: keeps it, or settles which edge is cut.
    pub fn press_in_gesture(&mut self) {
        match &mut self.gesture {
            Some(g) if g.kind == Kind::Cut && !g.sliding => {
                if g.edge.is_some() {
                    g.sliding = true;
                    g.restart();
                }
            }
            _ => self.finish(true),
        }
    }

    fn look_for_edge(&mut self, view: &View, p: Vec2) {
        let Some(g) = &mut self.gesture else { return };
        let Some(b) = g.before.clone().filter(|_| !g.sliding) else {
            return;
        };
        let hit = part_at(
            &b.mesh,
            &b.topo,
            &g.place,
            view,
            SelectMode::Edge,
            p,
            self.view.through,
        );
        g.edge = match hit {
            Some(Part::Edge(e)) => Some(e),
            _ => None,
        };
    }

    /// Turns around what is selected from now on, without moving what is seen.
    fn around_selected(&mut self) {
        let Some(mid) = self.session.pivot() else {
            return;
        };
        let view = self.view.eye.view(self.view.size());
        let from = view.place.w_axis.truncate();
        let deep = (mid - from).dot(view.ahead());
        if deep > 0.01 && !self.view.eye.flat {
            self.view.eye.target = from + view.ahead() * deep;
            self.view.eye.distance = deep;
        }
    }

    /// Leaves the camera's view where it is, to go around from there.
    pub fn step_out(&mut self) {
        let Some((_, c, place)) = self.view_camera() else {
            return;
        };
        self.view.by_camera = false;
        let back = place.z_axis.truncate().normalize_or(Vec3::Z);
        let from = place.w_axis.truncate();
        let eye = &mut self.view.eye;
        eye.pitch = back.z.clamp(-1.0, 1.0).asin();
        eye.yaw = back.x.atan2(-back.y);
        let far = (from - eye.target).dot(back);
        eye.distance = if far > 0.05 { far } else { 5.0 };
        eye.target = from - back * eye.distance;
        eye.flat = matches!(c.kind, CameraKind::Orthographic { .. });
    }

    fn orbit(&mut self, d: Vec2) {
        self.step_out();
        let k = 0.007 * self.settings.orbit_speed;
        if self.view.eye.side().is_some() && self.settings.flat_views {
            self.view.eye.flat = false;
        }
        self.view.eye.orbit(-d.x * k, d.y * k);
    }

    fn pan(&mut self, d: Vec2) {
        self.step_out();
        let wide = self.view.rect.width();
        self.view.eye.pan(d, wide);
    }

    /// Nearer to what is under the pointer, or away from it.
    fn zoom(&mut self, by: f32, p: Option<Vec2>) {
        self.step_out();
        let by = if self.settings.invert_zoom { -by } else { by };
        let k = (by * 0.0035 * self.settings.zoom_speed)
            .clamp(-1.0, 1.0)
            .exp();
        let size = self.view.size();
        if let Some(p) = p {
            let off = p - size * 0.5;
            self.view.eye.pan(-off, size.x);
            self.view.eye.zoom(k);
            self.view.eye.pan(off, size.x);
        } else {
            self.view.eye.zoom(k);
        }
    }

    /// Moves the scene's camera to where the view is.
    pub fn camera_here(&mut self) {
        self.step_out();
        let Some(id) = self.session.scene().camera else {
            self.fail(&tr("The scene has no camera"));
            return;
        };
        let (_, turn, at) = self.view.eye.place().to_scale_rotation_translation();
        let mut t = relieve_scene::Transform::at(at);
        t.set_quat(turn);
        let turned = t.rotation.to_array().map(f32::to_degrees);
        let p = json!({"object": id, "location": at.to_array(), "rotation": turned});
        self.run("transform.set", &p);
        self.view.by_camera = true;
    }

    fn draw_scene(&mut self, ui: &Ui, look: &Look, rect: Rect, view: &View) {
        let round = CornerRadius {
            nw: 0,
            ne: 0,
            sw: nodalia_theme::creator::layout::ISLAND_RADIUS,
            se: nodalia_theme::creator::layout::ISLAND_RADIUS,
        };
        if self.view.shade == Shade::Rendered {
            self.draw_live(ui, look, rect, round);
            return;
        }
        self.view.live = None;
        let marks = self.marks(view);
        let mode = self.view_mode(ui.ctx());
        let side = self.view.eye.side().filter(|_| !self.view.by_camera);
        let plane = match side {
            Some(Side::Front | Side::Back) => [Vec3::X, Vec3::Z],
            Some(Side::Left | Side::Right) => [Vec3::Y, Vec3::Z],
            _ => [Vec3::X, Vec3::Y],
        };
        let mesh = self
            .session
            .editing()
            .ok()
            .map(|(i, d)| (i, d.mesh.clone()));
        let topo = mesh.as_ref().map(|(_, m)| self.session.topology(m));
        let cage = mesh.as_ref().zip(topo.as_ref()).map(|((id, m), t)| Cage {
            id: *id,
            mesh: m,
            topo: t,
            parts: self.session.parts(),
        });
        let editing = cage.is_some();
        let v = &mut self.view;
        let (Some(painter), Some(state)) = (&mut v.painter, &v.state) else {
            ui.painter()
                .rect_filled(rect, round, color(look.palette.surface_sunken));
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                tr("The 3D view needs a graphics card with Vulkan, Metal, DirectX 12 or OpenGL"),
                theme::medium(13.0),
                color(look.palette.text_secondary),
            );
            return;
        };
        let order = Order {
            scene: self.session.scene(),
            view,
            scale: ui.ctx().pixels_per_point(),
            shading: match v.shade {
                Shade::Wire => Shading::Wire,
                Shade::Solid => Shading::Solid,
                _ => Shading::Material,
            },
            colors: theme::viewport(mode),
            selected: if editing {
                &[]
            } else {
                self.session.selected()
            },
            cage,
            marks: &marks,
            grid: self.settings.grid,
            plane,
            through: v.through,
        };
        let now = Drawn {
            revision: self.session.revision(),
            view: *view,
            scale: order.scale,
            shade: v.shade,
            colors: order.colors,
            selected: order.selected.to_vec(),
            mode: self.session.mode(),
            parts: order.cage.as_ref().map(|c| c.parts.clone()),
            marks: marks.clone(),
            grid: order.grid,
            plane,
            through: v.through,
        };
        if let (Some(id), true) = (v.shown, v.drawn.as_ref() == Some(&now)) {
            picture(ui, rect, round, id);
            return;
        }
        let (texture, new) = painter.paint(&mut self.ev, &order);
        if new || v.shown.is_none() {
            let seen =
                texture.create_view(&relieve_viewport::wgpu::TextureViewDescriptor::default());
            let mut r = state.renderer.write();
            let how = relieve_viewport::wgpu::FilterMode::Linear;
            match v.shown {
                Some(id) => r.update_egui_texture_from_wgpu_texture(&state.device, &seen, how, id),
                None => v.shown = Some(r.register_native_texture(&state.device, &seen, how)),
            }
        }
        // While pictures are being read, what is there is not the last word.
        v.drawn = (!painter.busy()).then_some(now);
        if painter.busy() {
            ui.ctx().request_repaint_after(Duration::from_millis(60));
        }
        if let Some(id) = v.shown {
            picture(ui, rect, round, id);
        }
    }

    fn draw_live(&mut self, ui: &Ui, look: &Look, rect: Rect, round: CornerRadius) {
        ui.painter()
            .rect_filled(rect, round, color(look.palette.surface_sunken));
        let camera = self.view_camera();
        let area = match camera {
            Some(_) => {
                let f = self.frame_in(self.view.size());
                Rect::from_center_size(rect.center(), vec2(f.x, f.y))
            }
            None => rect,
        };
        let size = [area.width(), area.height()].map(|v| (v.round() as u32).clamp(8, 4096));
        let of = (
            self.session.revision(),
            self.view.eye,
            camera.as_ref().map(|c| c.0),
            size,
        );
        let v = &mut self.view;
        let same = v.live.as_ref().is_some_and(|l| l.of == of);
        let now = Instant::now();
        // While things move, small pictures that come at once; when they stop, one in full.
        let still = now.duration_since(v.moved) > Duration::from_millis(180);
        let small = v.live.as_ref().is_some_and(|l| l.job.samples == QUICK);
        if !same || (small && still) {
            if !same {
                v.moved = now;
            }
            let quick = !same;
            let k = if quick { 3 } else { 1 };
            let eye = v.eye;
            let (place, lens) = match camera {
                Some((_, c, place)) => (place, c),
                None => {
                    let long = size[0].max(size[1]) as f32 / size[0] as f32;
                    let kind = if eye.flat {
                        CameraKind::Orthographic {
                            size: eye.width() * long,
                        }
                    } else {
                        CameraKind::Perspective {
                            focal: eye.focal / long,
                        }
                    };
                    let c = Camera {
                        kind,
                        near: 1e-3,
                        far: 1e5,
                        ..Camera::default()
                    };
                    (eye.place(), c)
                }
            };
            let order = jobs::Order {
                scene: self.session.scene().clone(),
                view: relieve_render::View {
                    width: (size[0] / k).max(8),
                    height: (size[1] / k).max(8),
                    place,
                    camera: lens,
                },
                samples: if quick {
                    QUICK
                } else {
                    self.settings.live_samples
                },
                keep: false,
            };
            let picture = v.live.take().and_then(|l| l.picture);
            v.live = Some(Live {
                of,
                job: Tracing::start(ui.ctx(), order),
                picture,
            });
        }
        if !still {
            ui.ctx().request_repaint_after(Duration::from_millis(60));
        }
        if let Some(l) = &mut v.live {
            if let Some(img) = l.job.take() {
                let how = egui::TextureOptions::LINEAR;
                match &mut l.picture {
                    Some(t) => t.set(img, how),
                    None => l.picture = Some(ui.ctx().load_texture("rendered view", img, how)),
                }
            }
            if let Some(t) = &l.picture {
                let round = if camera.is_some() {
                    CornerRadius::ZERO
                } else {
                    round
                };
                picture(ui, area, round, t.id());
            }
        }
    }

    fn draw_over(&self, ui: &Ui, look: &Look, rect: Rect, view: &View, over: Option<Handle>) {
        let p = look.palette;
        let paint = ui.painter().with_clip_rect(rect);
        if self.view_camera().is_some() {
            let f = self.frame_in(self.view.size());
            let inner = Rect::from_center_size(rect.center(), vec2(f.x, f.y));
            let veil = Color32::from_black_alpha(90);
            let r = CornerRadius::ZERO;
            for part in [
                Rect::from_min_max(rect.min, pos2(rect.right(), inner.top())),
                Rect::from_min_max(pos2(rect.left(), inner.bottom()), rect.max),
                Rect::from_min_max(pos2(rect.left(), inner.top()), inner.left_bottom()),
                Rect::from_min_max(inner.right_top(), pos2(rect.right(), inner.bottom())),
            ] {
                if self.view.shade != Shade::Rendered {
                    paint.rect_filled(part, r, veil);
                }
            }
            paint.rect_stroke(
                inner,
                r,
                Stroke::new(1.0, Color32::from_white_alpha(120)),
                StrokeKind::Outside,
            );
        }
        self.draw_handles(ui, look, rect, view, over);
        self.draw_ruler(ui, look, rect, view);
        self.draw_brush(ui, look, rect, view);
        if let Some(g) = &self.gesture {
            let axes = theme::axes(self.view_dark(ui.ctx()));
            let far = view.scale_at(g.pivot) * 4000.0;
            let line = |i: usize| {
                let a = g.axis(i) * far;
                let ends = [view.project(g.pivot - a), view.project(g.pivot + a)];
                // One end may be behind the eye.
                let mid = view.project(g.pivot).map(|p| p.0);
                for (e, s) in ends.into_iter().zip([-1.0, 1.0]) {
                    let e = e
                        .or_else(|| view.project(g.pivot + a * s * 0.01))
                        .map(|p| p.0);
                    if let (Some(m), Some(e)) = (mid, e) {
                        paint.line_segment(
                            [to(m, rect), to(e, rect)],
                            Stroke::new(1.0, axes[i.min(2)].gamma_multiply(0.8)),
                        );
                    }
                }
            };
            match g.lock {
                Lock::Axis(i) => line(i),
                Lock::Plane(i) => (0..3).filter(|j| *j != i).for_each(line),
                Lock::Free => {}
            }
            if g.near > 0.0 && g.editing {
                if let Some((m, _)) = view.project(g.pivot) {
                    let r = g.near / view.scale_at(g.pivot);
                    let ink = color(p.text_secondary);
                    paint.circle_stroke(to(m, rect), r.min(4000.0), Stroke::new(1.0, ink));
                }
            }
        }
        if let (Some(Press::Box(a)), Some(q)) =
            (&self.view.press, ui.input(|i| i.pointer.latest_pos()))
        {
            let r = Rect::from_two_pos(to(*a, rect), q).intersect(rect);
            let c = color(p.accent_default);
            paint.rect_filled(r, CornerRadius::same(3), c.gamma_multiply(0.16));
            paint.rect_stroke(
                r,
                CornerRadius::same(3),
                Stroke::new(1.0, c),
                StrokeKind::Inside,
            );
        }
    }

    /// The axes at the corner, which turn with the view and can be pressed to look along them.
    fn view_axes(&mut self, ui: &mut Ui, look: &Look, rect: Rect) {
        let mid = pos2(rect.right() - 48.0, rect.top() + 48.0);
        let view = self.looking();
        let back = view.axes().transpose();
        let axes = theme::axes(self.view_dark(ui.ctx()));
        let sides = [
            (Vec3::X, 0, "X", Side::Right, "Right"),
            (-Vec3::X, 0, "", Side::Left, "Left"),
            (Vec3::Y, 1, "Y", Side::Back, "Back"),
            (-Vec3::Y, 1, "", Side::Front, "Front"),
            (Vec3::Z, 2, "Z", Side::Top, "Top"),
            (-Vec3::Z, 2, "", Side::Bottom, "Bottom"),
        ];
        let mut all: Vec<_> = sides
            .into_iter()
            .map(|(d, i, n, side, says)| (back * d, i, n, side, says))
            .collect();
        all.sort_by(|a, b| a.0.z.total_cmp(&b.0.z));
        // A plate under them: a model or a sky of any colour can be behind.
        let plate = color(look.palette.surface_raised);
        ui.painter().circle_filled(mid, 43.0, plate);
        for (d, i, name, side, says) in all {
            let q = mid + vec2(d.x, -d.y) * 29.0;
            let r = ui
                .interact(
                    Rect::from_center_size(q, vec2(18.0, 18.0)),
                    ui.scope_id().with(("axis", says)),
                    Sense::click(),
                )
                .on_hover_text(tr(says));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(says)));
            let c = axes[i];
            let fade = if d.z < -0.1 { 0.55 } else { 1.0 };
            let paint = ui.painter();
            if name.is_empty() {
                paint.circle_filled(
                    q,
                    if r.hovered() { 7.0 } else { 5.5 },
                    c.gamma_multiply(0.45 * fade),
                );
            } else {
                paint.line_segment([mid, q], Stroke::new(2.0, c.gamma_multiply(fade)));
                let ink = color(look.palette.text_on_accent);
                paint.circle_filled(
                    q,
                    if r.hovered() { 9.5 } else { 8.5 },
                    c.gamma_multiply(fade),
                );
                paint.text(q, Align2::CENTER_CENTER, name, theme::strong(10.5), ink);
            }
            if r.clicked() {
                self.look_from(side);
            }
        }
    }

    /// What the gesture says, or how the view is, at the foot.
    fn view_says(&mut self, ui: &Ui, look: &Look, rect: Rect, view: &View) {
        let p = look.palette;
        let ink = color(p.text_secondary);
        if let Some(g) = &self.gesture {
            let text = match &self.view.errors {
                Some(e) => crate::i18n::said(e),
                None => g.says(view),
            };
            let bad = self.view.errors.is_some();
            pill(
                ui,
                look,
                pos2(rect.center().x, rect.bottom() - 26.0),
                &text,
                bad,
            );
            return;
        }
        self.brush_says(ui, look, rect, view);
        if let Some(text) = self.ruler_says(self.session.scene().units) {
            let mid = pos2(rect.center().x, rect.bottom() - 26.0);
            pill(ui, look, mid, &text, false);
        }
        let mut at = pos2(rect.left() + 14.0, rect.top() + 12.0);
        let mut line = |text: String| {
            let font = egui::FontId::proportional(12.0);
            let g = ui.painter().layout_no_wrap(text, font, ink);
            let r = Rect::from_min_size(at, g.size()).expand2(vec2(8.0, 4.0));
            let plate = color(p.surface_raised);
            ui.painter().rect_filled(r, CornerRadius::same(8), plate);
            ui.painter().galley(at, g, ink);
            at.y += 27.0;
        };
        let name = match (self.view_camera(), self.view.eye.side()) {
            (Some(_), _) => tr("Camera"),
            (_, Some(s)) => tr(match s {
                Side::Front => "Front",
                Side::Back => "Back",
                Side::Left => "Left",
                Side::Right => "Right",
                Side::Top => "Top",
                Side::Bottom => "Bottom",
            }),
            _ if self.view.eye.flat => tr("Without perspective"),
            _ => tr("Perspective"),
        };
        line(name);
        if self.view.shade == Shade::Rendered {
            if let Some((n, all)) = self.view.samples().filter(|s| s.1 != QUICK) {
                line(crate::i18n::trf(
                    "{} of {} samples",
                    &[&n.to_string(), &all.to_string()],
                ));
            }
        }
    }

    /// The strip over the view: what is worked on, what is selected and how it is shown.
    fn view_head(&mut self, ui: &mut Ui, look: &Look, rect: Rect) {
        let inner = rect.shrink2(vec2(8.0, 7.0));
        let mut ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.x = 4.0;
        const SHADES: f32 = 4.0 * 30.0 + 4.0;
        if self.brush.open {
            self.brush_head(ui, look, SHADES);
        } else {
            self.mode_head(ui, look, SHADES);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // They may take the gap before them.
            if ui.available_width() < SHADES - 4.0 {
                return;
            }
            let ids = ["view.wire", "view.solid", "view.material", "view.rendered"];
            let says = ids.map(menu::named);
            let icons = ["wireframe", "sphere", "material", "image"];
            let list: Vec<(&str, &str)> = icons
                .iter()
                .zip(&says)
                .map(|(i, s)| (*i, s.as_str()))
                .collect();
            if let Some(i) = w::choices(ui, look, &list, self.view.shade as usize) {
                self.start(ids[i.min(3)]);
            }
            for (id, name, on) in [
                ("view.through", "layers", self.view.through),
                ("view.grid", "grid", self.settings.grid),
                ("view.camera", "camera", self.view.by_camera),
            ] {
                if ui.available_width() < w::TALL {
                    break;
                }
                if w::tool(ui, look, name, &menu::named(id), on, w::TALL).clicked() {
                    self.start(id);
                }
            }
        });
    }

    /// What is worked on and what is selected. `room` is kept for the shades.
    fn mode_head(&mut self, ui: &mut Ui, look: &Look, room: f32) {
        let editing = matches!(self.session.mode(), Mode::Edit(_));
        let modes = [tr("Object"), tr("Edit")];
        let list: Vec<(&str, &str)> = modes.iter().map(|m| ("", m.as_str())).collect();
        if w::choices(ui, look, &list, usize::from(editing)).is_some() {
            self.run("mode.toggle", &Value::Null);
        }
        // What there is no room for is in the menus, and has keys. The shades count most.
        if editing && ui.available_width() > room + 106.0 {
            let names = ["select.vertexMode", "select.edgeMode", "select.faceMode"];
            let says = names.map(menu::named);
            let list = [
                ("point", says[0].as_str()),
                ("line", says[1].as_str()),
                ("surface", says[2].as_str()),
            ];
            let on = self.session.select_mode() as usize;
            if let Some(i) = w::choices(ui, look, &list, on) {
                self.run(names[i.min(2)], &Value::Null);
            }
        }
        let wide = ui.available_width() > 330.0;
        if wide {
            let words = [tr("World"), tr("Own")];
            let list: Vec<(&str, &str)> = words.iter().map(|m| ("", m.as_str())).collect();
            if let Some(i) = w::choices(ui, look, &list, usize::from(self.own_axes)) {
                self.own_axes = i == 1;
            }
            if editing {
                let says = tr("Proportional editing (O)");
                if w::tool(ui, look, "array-polar", &says, self.near_on, w::TALL).clicked() {
                    self.near_on = !self.near_on;
                }
            }
        }
    }

    /// The settings of what was just done, to change them.
    fn adjust_panel(&mut self, ui: &mut Ui, look: &Look, rect: Rect) {
        let Some(last) = self.session.last().cloned() else {
            return;
        };
        if self.gesture.is_some() || rect.height() < 260.0 || rect.width() < 380.0 {
            return;
        }
        let fields = crate::adjust::fields(&last);
        if fields.is_empty() {
            return;
        }
        let label = relieve_engine::command(last.id).map_or("", |c| c.label);
        let open = self.adjust_open;
        let area = egui::Area::new(egui::Id::unique("adjust"))
            .order(egui::Order::Middle)
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(pos2(rect.left() + 10.0, rect.bottom() - 10.0))
            .constrain_to(rect);
        let mut now = last.params.clone();
        let mut changed = false;
        area.show(ui.ctx(), |ui| {
            egui::Frame::NONE
                .fill(color(look.palette.surface_raised))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(if open { 236.0 } else { 150.0 });
                    let (r, hit) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
                    hit.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::Button, true, open, tr(label))
                    });
                    let mark = if open {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    };
                    let q = Rect::from_center_size(
                        pos2(r.left() + 5.0, r.center().y),
                        vec2(11.0, 11.0),
                    );
                    icon(ui, q, mark, color(look.palette.text_tertiary));
                    ui.painter().text(
                        pos2(r.left() + 17.0, r.center().y),
                        Align2::LEFT_CENTER,
                        tr(label),
                        theme::strong(13.0),
                        color(look.palette.text_primary),
                    );
                    if hit.clicked() {
                        self.adjust_open = !open;
                    }
                    if open {
                        ui.spacing_mut().item_spacing.y = 5.0;
                        changed = crate::adjust::show(ui, look, &fields, &mut now);
                    }
                });
        });
        if changed {
            if let Err(e) = self.session.adjust(&now) {
                self.fail(&e.0);
            }
        }
    }

    /// Something light for the camera and the lights of the scene in words, for programs that
    /// cannot see it.
    pub fn view_state(&self) -> Value {
        let e = &self.view.eye;
        json!({
            "target": e.target.to_array(), "yaw": e.yaw.to_degrees(), "pitch": e.pitch.to_degrees(),
            "distance": e.distance, "flat": e.flat, "camera": self.view.by_camera,
            "through": self.view.through, "ruler": self.ruler_state(),
            "shading": match self.view.shade {
                Shade::Wire => "wire", Shade::Solid => "solid",
                Shade::Material => "material", Shade::Rendered => "rendered",
            },
            "rect": [self.view.rect.left(), self.view.rect.top(),
                self.view.rect.width(), self.view.rect.height()],
        })
    }
}

/// Paths per pixel while things move.
const QUICK: u32 = 6;

fn parts_json(parts: &[Part]) -> Value {
    let mut out = json!({});
    let mut add = |k: &str, v: Value| {
        if out.get(k).is_none() {
            out[k] = json!([]);
        }
        if let Some(l) = out[k].as_array_mut() {
            l.push(v);
        }
    };
    for p in parts {
        match p {
            Part::Vertex(v) => add("vertices", json!(v)),
            Part::Edge((a, b)) => add("edges", json!([a, b])),
            Part::Face(f) => add("faces", json!(f)),
        }
    }
    out
}

fn picture(ui: &Ui, rect: Rect, round: CornerRadius, id: egui::TextureId) {
    ui.painter()
        .add(egui::epaint::RectShape::filled(rect, round, Color32::WHITE).with_texture(id, FULL));
}

pub fn pill(ui: &Ui, look: &Look, mid: Pos2, text: &str, bad: bool) {
    let p = look.palette;
    let g = ui.painter().layout_no_wrap(
        text.to_owned(),
        theme::medium(13.0),
        color(if bad {
            p.status_danger_fg
        } else {
            p.text_primary
        }),
    );
    let r = Rect::from_center_size(mid, g.size() + vec2(28.0, 14.0));
    ui.painter()
        .rect_filled(r, CornerRadius::same(14), color(p.surface_raised));
    ui.painter()
        .galley(r.center() - g.size() / 2.0, g, Color32::PLACEHOLDER);
}

/// The icon of an object.
pub fn icon_of(k: &ObjectKind) -> &'static str {
    match k {
        ObjectKind::Mesh(_) => "mesh",
        ObjectKind::Light(Light {
            kind: LightKind::Sun { .. },
            ..
        }) => "sun",
        ObjectKind::Light(_) => "bulb",
        ObjectKind::Camera(_) => "camera",
        ObjectKind::Empty => "axis",
    }
}

/// Whether a command is one of those that start with the pointer.
pub fn gesture_of(id: &str) -> Option<Kind> {
    gesture::kind_of(id)
}
