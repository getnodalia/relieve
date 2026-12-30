// SPDX-License-Identifier: MIT OR Apache-2.0
//! The nodes of a material, drawn as boxes with threads between them, to work on them by hand.

use crate::app::App;
use crate::i18n::tr;
use crate::swatches::Swatches;
use crate::theme;
use crate::widgets as w;
use egui::{pos2, vec2, Color32, CornerRadius, CursorIcon, Id, Key, PointerButton};
use egui::{Pos2, Rect, Sense, Stroke, Ui};
use glam::{Vec2, Vec3};
use nodalia_theme::creator::Look;
use nodalia_theme::for_egui::color;
use relieve_scene::nodes::{
    fitting, kinds, surface_sockets, Blend, Graph, Kind, Link, Math, Node, NodeId, Socket,
    SocketKind, Space,
};
use relieve_scene::Material;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const WIDE: f32 = 176.0;
const HEAD: f32 = 28.0;
const ROW: f32 = 22.0;
const LOW: f32 = 7.0;
/// How high the preview of a node is.
pub const SHOWN: f32 = 60.0;
/// How near a socket has to be to be picked.
const NEAR: f32 = 11.0;

/// A node, or the surface.
type Which = Option<NodeId>;

/// Where a box and its sockets are, in the measure of the graph.
struct Card {
    id: Which,
    rect: Rect,
    /// Where the preview is.
    shown: Option<Rect>,
    outs: Vec<(&'static Socket, f32)>,
    ins: Vec<(&'static Socket, f32)>,
}

/// The inputs a node has use for.
pub fn inputs(n: &Node) -> impl Iterator<Item = &'static Socket> + '_ {
    let alone = matches!(n.kind, Kind::Math { how } if !how.takes_two());
    let all = n.kind.info().inputs.iter();
    all.filter(move |s| !alone || s.id != "b" || n.links.contains_key("b"))
}

/// What a node is called: what it does, where that says more than its kind.
pub fn title(k: &Kind) -> String {
    match k {
        Kind::Math { how } => Math::ALL.iter().find(|m| m.0 == *how).map(|m| tr(m.2)),
        Kind::Mix { how } if *how != Blend::Mix => {
            Blend::ALL.iter().find(|m| m.0 == *how).map(|m| tr(m.2))
        }
        _ => None,
    }
    .unwrap_or_else(|| tr(k.info().label))
}

fn cards(g: &Graph, previews: bool) -> Vec<Card> {
    let card = |id: Which, at: Vec2, outs: &'static [Socket], ins: Vec<&'static Socket>| {
        let min = pos2(at.x, at.y);
        let mut y = min.y + HEAD;
        let shown = (previews && !outs.is_empty()).then(|| {
            let r = Rect::from_min_size(pos2(min.x + 8.0, y), vec2(WIDE - 16.0, SHOWN));
            y += SHOWN + 5.0;
            r
        });
        let mut place = |s: &'static Socket| {
            y += ROW;
            (s, y - ROW / 2.0)
        };
        let outs: Vec<_> = outs.iter().map(&mut place).collect();
        let ins: Vec<_> = ins.into_iter().map(&mut place).collect();
        let rect = Rect::from_min_max(min, pos2(min.x + WIDE, y + LOW));
        Card {
            id,
            rect,
            shown,
            outs,
            ins,
        }
    };
    let mut all = vec![card(None, g.at, &[], surface_sockets().iter().collect())];
    all.extend(
        g.nodes
            .iter()
            .map(|n| card(Some(n.id), n.at, n.kind.info().outputs, inputs(n).collect())),
    );
    all
}

/// What there is at a point.
#[derive(Clone, Copy, Debug)]
enum Hit {
    Out(NodeId, &'static Socket),
    In(Which, &'static Socket),
    /// The number of an input, beside its socket.
    Number(Which, &'static Socket),
    Card(Which),
}

fn hit(cards: &[Card], g: &Graph, p: Pos2, near: f32) -> Option<Hit> {
    // What is drawn last is on top.
    for c in cards.iter().rev() {
        let on = |x: f32, y: f32| p.distance(pos2(x, y)) < near;
        if let Some((s, _)) = c.outs.iter().find(|s| on(c.rect.right(), s.1)) {
            return c.id.map(|id| Hit::Out(id, s));
        }
        if let Some((s, _)) = c.ins.iter().find(|s| on(c.rect.left(), s.1)) {
            return Some(Hit::In(c.id, s));
        }
        if c.rect.contains(p) {
            let row = c.ins.iter().find(|s| (s.1 - p.y).abs() < ROW / 2.0);
            let free = row.filter(|(s, _)| {
                s.kind == SocketKind::Number && s.id != "height" && !linked(g, c.id, s.id)
            });
            return Some(match free {
                Some((s, _)) => Hit::Number(c.id, s),
                None => Hit::Card(c.id),
            });
        }
    }
    None
}

fn link_of<'a>(g: &'a Graph, to: Which, input: &str) -> Option<&'a Link> {
    match to {
        None => g.surface.get(input),
        Some(id) => g.node(id)?.links.get(input),
    }
}

fn linked(g: &Graph, to: Which, input: &str) -> bool {
    link_of(g, to, input).is_some()
}

/// The number of an input of the surface in the material itself, and its name there.
fn own(m: &Material, input: &str) -> Option<(&'static str, Vec3)> {
    let one = |k, v| Some((k, Vec3::splat(v)));
    match input {
        "color" => Some(("baseColor", m.base_color)),
        "metallic" => one("metallic", m.metallic),
        "roughness" => one("roughness", m.roughness),
        "alpha" => one("alpha", m.alpha),
        "coat" => one("coat", m.coat),
        "coatRoughness" => one("coatRoughness", m.coat_roughness),
        "sheen" => Some(("sheen", m.sheen)),
        "emission" => Some(("emission", m.emission)),
        _ => None,
    }
}

fn value_of(m: &Material, to: Which, s: &Socket) -> Vec3 {
    match to {
        None => own(m, s.id).map_or(s.value, |o| o.1),
        Some(id) => m.nodes.node(id).map_or(s.value, |n| n.value(s)),
    }
}

/// How much a number changes for each point the pointer goes.
fn pace(s: &Socket, v: f32) -> f32 {
    let span = s.range[1] - s.range[0];
    if span <= 2.0 {
        span / 160.0
    } else {
        v.abs().max(0.2) * 0.012
    }
}

enum Press {
    Pan,
    Box(Vec2),
    /// Moves what is selected.
    Move(Vec2),
    /// A thread being pulled from an output, or from an input backwards.
    Pull(Pull),
    Number {
        to: Which,
        socket: &'static Socket,
        value: f32,
    },
}

/// The fixed end of a thread, and the input it was taken from.
#[derive(Clone, Debug)]
struct Pull {
    end: End,
    off: Option<(Which, &'static str)>,
}

#[derive(Clone, Debug)]
enum End {
    From(NodeId, &'static Socket),
    To(Which, &'static Socket),
}

/// Where a new node goes, and the thread that waits for it.
struct Adding {
    at: Vec2,
    screen: Pos2,
    pull: Option<Pull>,
    find: String,
    fresh: bool,
}

/// The editor.
pub struct GraphView {
    pub open: bool,
    pub previews: bool,
    mid: Vec2,
    zoom: f32,
    pub rect: Rect,
    selected: BTreeSet<Which>,
    /// The material that is shown.
    of: Option<u32>,
    press: Option<Press>,
    spent: bool,
    adding: Option<Adding>,
    swatches: Swatches,
}

impl Default for GraphView {
    fn default() -> Self {
        GraphView {
            open: false,
            previews: true,
            mid: Vec2::ZERO,
            zoom: 1.0,
            rect: Rect::ZERO,
            selected: BTreeSet::new(),
            of: None,
            press: None,
            spent: false,
            adding: None,
            swatches: Swatches::default(),
        }
    }
}

impl GraphView {
    fn to(&self, p: Pos2) -> Pos2 {
        self.rect.center() + (p - pos2(self.mid.x, self.mid.y)) * self.zoom
    }

    fn at(&self, p: Pos2) -> Pos2 {
        pos2(self.mid.x, self.mid.y) + (p - self.rect.center()) / self.zoom
    }

    fn zoom_at(&mut self, by: f32, p: Pos2) {
        let was = self.at(p);
        self.zoom = (self.zoom * by).clamp(0.15, 2.5);
        let d = was - self.at(p);
        self.mid += Vec2::new(d.x, d.y);
    }

    /// Shows all the nodes, not larger than they are.
    fn fit(&mut self, g: &Graph) {
        let all = cards(g, self.previews)
            .iter()
            .fold(Rect::NOTHING, |r, c| r.union(c.rect));
        self.mid = Vec2::new(all.center().x, all.center().y);
        let room = (self.rect.size() - vec2(36.0, 24.0)).max(vec2(20.0, 20.0));
        let zoom = (room.x / all.width()).min(room.y / all.height());
        self.zoom = zoom.clamp(0.15, 1.0);
    }

    /// The nodes that are selected.
    pub fn chosen(&self) -> Vec<NodeId> {
        self.selected.iter().flatten().copied().collect()
    }

    /// Selects only these.
    pub fn choose(&mut self, ids: impl IntoIterator<Item = NodeId>) {
        self.selected = ids.into_iter().map(Some).collect();
    }
}

fn numbers(v: Vec2) -> Value {
    json!([v.x.round(), v.y.round()])
}

/// A number as short as it can be read.
fn short(v: f32) -> String {
    let digits = match v.abs() {
        a if a >= 1000.0 => 0,
        a if a >= 100.0 => 1,
        a if a >= 10.0 => 2,
        _ => 3,
    };
    let t = format!("{v:.digits$}");
    if t.contains('.') {
        t.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        t
    }
}

fn thread(paint: &egui::Painter, a: Pos2, b: Pos2, zoom: f32, how: Stroke) {
    let bow = ((b.x - a.x).abs() * 0.5).clamp(20.0 * zoom, 120.0 * zoom);
    let points = [a, a + vec2(bow, 0.0), b - vec2(bow, 0.0), b];
    paint.add(egui::epaint::CubicBezierShape::from_points_stroke(
        points,
        false,
        Color32::TRANSPARENT,
        how,
    ));
}

impl App {
    /// Whether what a key asks for is meant for the nodes, being under the pointer.
    pub fn graph_takes(&mut self, id: &str) -> bool {
        if !self.graph.open {
            return false;
        }
        let at = self.pointer().filter(|p| self.graph.rect.contains(*p));
        let (Some(at), Some(m)) = (at, self.session.material().cloned()) else {
            return false;
        };
        let nodes = self.graph.chosen();
        match id {
            "object.delete" | "mesh.delete" => self.graph_delete(m.id, &nodes),
            "object.duplicate" | "mesh.duplicate" => self.graph_copy(m.id, &nodes),
            "select.all" => self.graph.choose(m.nodes.nodes.iter().map(|n| n.id)),
            "select.none" => self.graph.selected.clear(),
            "view.frame" | "view.all" => self.graph.fit(&m.nodes),
            "object.add" => self.graph_add_at(at, None),
            // These are for the scene, which the pointer is not over.
            "transform.move" | "transform.rotate" | "transform.scale" => {}
            _ => return false,
        }
        true
    }

    pub fn graph_delete(&mut self, material: u32, nodes: &[NodeId]) {
        if !nodes.is_empty() {
            self.run(
                "node.remove",
                &json!({ "material": material, "nodes": nodes }),
            );
        }
    }

    pub fn graph_copy(&mut self, material: u32, nodes: &[NodeId]) {
        if nodes.is_empty() {
            return;
        }
        let p = json!({ "material": material, "nodes": nodes, "by": [40, 40] });
        if let Some(v) = self.done("node.duplicate", &p) {
            let new: Vec<NodeId> = serde_json::from_value(v["nodes"].clone()).unwrap_or_default();
            self.graph.choose(new);
        }
    }

    fn graph_add_at(&mut self, screen: Pos2, pull: Option<Pull>) {
        let p = self.graph.at(screen);
        self.graph.adding = Some(Adding {
            at: Vec2::new(p.x, p.y),
            screen,
            pull,
            find: String::new(),
            fresh: true,
        });
    }

    /// The island with the nodes in it.
    pub fn show_graph(&mut self, ui: &mut Ui, look: &Look, island: Rect) {
        let p = look.palette;
        let round = CornerRadius::same(nodalia_theme::creator::layout::ISLAND_RADIUS);
        ui.painter()
            .rect_filled(island, round, color(p.surface_panel));
        let head = Rect::from_min_size(island.min, vec2(island.width(), 40.0));
        let rect = Rect::from_min_max(pos2(island.left(), head.bottom()), island.max);
        self.graph.rect = rect;
        let m = self.session.material().cloned();
        if self.graph.of != m.as_ref().map(|m| m.id) {
            self.graph.of = m.as_ref().map(|m| m.id);
            self.graph.selected.clear();
            self.graph.press = None;
            self.graph.adding = None;
            if let Some(m) = &m {
                self.graph.fit(&m.nodes);
            }
        }
        self.graph_head(ui, look, head, m.as_ref());
        let r = ui.interact(rect, ui.scope_id().with("nodes"), Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, tr("Nodes")));
        let paint = ui.painter().with_clip_rect(rect);
        let low = CornerRadius {
            nw: 0,
            ne: 0,
            ..round
        };
        paint.rect_filled(rect, low, color(p.surface_window));
        if let Some(m) = &m {
            let here = |id: &Which| id.is_none_or(|id| m.nodes.node(id).is_some());
            self.graph.selected.retain(here);
            let all = cards(&m.nodes, self.graph.previews);
            self.graph_input(ui, &r, m, &all);
        }
        // What was just done is drawn as it is now.
        let m = self.session.material().cloned();
        if let Some(m) = &m {
            let all = cards(&m.nodes, self.graph.previews);
            if self.graph.previews && !m.nodes.is_empty() {
                let size = self.session.active().and_then(|o| o.mesh()?.mesh.bounds());
                let images = &self.session.scene().images;
                self.graph.swatches.want(ui.ctx(), m, size, images);
            }
            self.graph_draw(ui, look, m, &all);
        }
        self.graph_adding(ui, look, m.as_ref());
        let says = match &m {
            None if self.session.active().is_some_and(|o| o.mesh().is_some()) => {
                tr("Give this a material to work on its nodes")
            }
            None => tr("Select a mesh to see its material"),
            Some(m) if m.nodes.is_empty() => {
                tr("Nodes make patterns by themselves: right click adds one")
            }
            Some(_) => return,
        };
        let at = pos2(rect.center().x, rect.bottom() - 26.0);
        crate::view::pill(ui, look, at, &says, false);
    }

    fn graph_head(&mut self, ui: &mut Ui, look: &Look, rect: Rect, m: Option<&Material>) {
        let mut ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(vec2(8.0, 7.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.add_enabled_ui(m.is_some(), |ui| {
            let r = w::tool(ui, look, "plus", &tr("Add node"), false, w::TALL);
            if r.clicked() {
                let at = self.graph.rect.min + vec2(30.0, 24.0);
                self.graph_add_at(at, None);
            }
        });
        let name = m.map_or_else(|| tr("Nodes"), |m| m.name.clone());
        let at = pos2(ui.cursor().left() + 6.0, rect.center().y);
        let ink = color(look.palette.text_primary);
        let room = (rect.right() - at.x - 150.0).max(0.0);
        crate::outliner::cut(ui, at, room, &name, theme::strong(13.0), ink);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if w::tool(ui, look, "fit", &tr("Frame all"), false, w::TALL).clicked() {
                if let Some(m) = m {
                    self.graph.fit(&m.nodes);
                }
            }
            let on = self.graph.previews;
            if w::tool(ui, look, "image", &tr("Previews"), on, w::TALL).clicked() {
                self.graph.previews = !on;
            }
            let nodes = self.graph.chosen();
            ui.add_enabled_ui(!nodes.is_empty(), |ui| {
                let Some(m) = m else { return };
                if w::tool(ui, look, "delete", &tr("Delete nodes"), false, w::TALL).clicked() {
                    self.graph_delete(m.id, &nodes);
                }
                if w::tool(ui, look, "copy", &tr("Duplicate nodes"), false, w::TALL).clicked() {
                    self.graph_copy(m.id, &nodes);
                }
            });
        });
    }

    fn graph_input(&mut self, ui: &Ui, r: &egui::Response, m: &Material, all: &[Card]) {
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let mods = ui.input(|i| i.modifiers);
        if self.graph.spent {
            self.graph.spent = ui.input(|i| i.pointer.any_down());
            return;
        }
        let near = NEAR / self.graph.zoom.min(1.0);
        let find = |g: &GraphView, q: Pos2| hit(all, &m.nodes, g.at(q), near);
        if r.drag_started() {
            let from = ui.input(|i| i.pointer.press_origin()).or(pointer);
            let left = r.drag_started_by(PointerButton::Primary) && !mods.alt;
            self.graph.press = match from.filter(|_| left) {
                Some(q) => Some(self.graph_press(find(&self.graph, q), m, q, mods.shift)),
                None => Some(Press::Pan),
            };
        }
        if self.graph.press.is_some() && ui.input(|i| i.key_pressed(Key::Escape)) {
            self.graph.press = None;
            self.graph.spent = true;
            return self.session.cancel();
        }
        self.graph_drag(ui, r, m, pointer);
        if r.drag_stopped() {
            self.graph_drop(m, all, pointer, mods.shift);
        }
        if let Some(q) = pointer.filter(|_| r.contains_pointer()) {
            if self.graph.press.is_none() {
                match find(&self.graph, q) {
                    Some(Hit::Number(..)) => ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal),
                    Some(Hit::Out(..) | Hit::In(..)) => {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    _ => {}
                }
            }
            self.graph_wheel(ui, q);
        }
        if r.clicked() {
            if let Some(q) = r.interact_pointer_pos() {
                match find(&self.graph, q) {
                    Some(Hit::Card(id) | Hit::Number(id, _) | Hit::In(id, _)) => {
                        self.graph_pick(id, mods.shift)
                    }
                    Some(Hit::Out(id, _)) => self.graph_pick(Some(id), mods.shift),
                    None if !mods.shift => self.graph.selected.clear(),
                    None => {}
                }
            }
        }
        if r.secondary_clicked() {
            if let Some(q) = r.interact_pointer_pos() {
                self.graph_add_at(q, None);
            }
        }
    }

    fn graph_wheel(&mut self, ui: &Ui, q: Pos2) {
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
            self.graph.zoom_at(pinch, q);
        } else if lines {
            self.graph
                .zoom_at((wheel.y * 0.18).clamp(-2.0, 2.0).exp(), q);
        } else if wheel != egui::Vec2::ZERO {
            let d = wheel / self.graph.zoom;
            self.graph.mid -= Vec2::new(d.x, d.y);
        }
    }

    fn graph_pick(&mut self, id: Which, add: bool) {
        let s = &mut self.graph.selected;
        if !add {
            s.clear();
        } else if s.remove(&id) {
            return;
        }
        s.insert(id);
        self.tab = crate::properties::Tab::Material;
    }

    /// What a press on something begins.
    fn graph_press(&mut self, on: Option<Hit>, m: &Material, q: Pos2, shift: bool) -> Press {
        let p = self.graph.at(q);
        let p = Vec2::new(p.x, p.y);
        match on {
            None => Press::Box(p),
            Some(Hit::Out(id, s)) => Press::Pull(Pull {
                end: End::From(id, s),
                off: None,
            }),
            Some(Hit::In(to, s)) => {
                // A thread that is there comes off with the pointer.
                let from = link_of(&m.nodes, to, s.id).and_then(|l| {
                    let outs = m.nodes.node(l.node)?.kind.info().outputs;
                    Some((l.node, outs.iter().find(|o| o.id == l.out)?))
                });
                Press::Pull(match from {
                    Some((id, out)) => Pull {
                        end: End::From(id, out),
                        off: Some((to, s.id)),
                    },
                    None => Pull {
                        end: End::To(to, s),
                        off: None,
                    },
                })
            }
            Some(Hit::Number(to, s)) => {
                self.graph_pick(to, false);
                Press::Number {
                    to,
                    socket: s,
                    value: value_of(m, to, s).x,
                }
            }
            Some(Hit::Card(id)) => {
                if !self.graph.selected.contains(&id) {
                    self.graph_pick(id, shift);
                }
                Press::Move(p)
            }
        }
    }

    fn graph_drag(&mut self, ui: &Ui, r: &egui::Response, m: &Material, pointer: Option<Pos2>) {
        let g = &mut self.graph;
        let (d, zoom) = (r.drag_delta(), g.zoom);
        let change = match &mut g.press {
            None | Some(Press::Box(_) | Press::Pull(_)) => return,
            Some(Press::Pan) => {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                g.mid -= Vec2::new(d.x, d.y) / zoom;
                return;
            }
            Some(Press::Move(from)) => {
                let from = *from;
                let Some(q) = pointer else { return };
                let p = g.at(q);
                let by = Vec2::new(p.x, p.y) - from;
                ("node.move", self.graph_move(m, by))
            }
            Some(Press::Number { to, socket, value }) => {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                *value += d.x * pace(socket, *value);
                *value = value.clamp(socket.range[0], socket.range[1]);
                let v = json!((f64::from(*value) * 1e4).round() / 1e4);
                match to {
                    Some(id) => (
                        "node.set",
                        json!({ "material": m.id, "node": id, "values": { socket.id: v } }),
                    ),
                    None => {
                        let Some((name, _)) = own(m, socket.id) else {
                            return;
                        };
                        ("material.set", json!({ "material": m.id, name: v }))
                    }
                }
            }
        };
        // It is kept when the pointer lets go, as with the fields of the panel.
        self.change(change.0, change.1);
    }

    fn graph_move(&self, m: &Material, by: Vec2) -> Value {
        json!({
            "material": m.id, "nodes": self.graph.chosen(), "by": numbers(by),
            "surface": self.graph.selected.contains(&None),
        })
    }

    fn graph_drop(&mut self, m: &Material, all: &[Card], pointer: Option<Pos2>, add: bool) {
        let (Some(press), Some(q)) = (self.graph.press.take(), pointer) else {
            return;
        };
        let p = self.graph.at(q);
        match press {
            Press::Box(a) => {
                let area = Rect::from_two_pos(pos2(a.x, a.y), p);
                if !add {
                    self.graph.selected.clear();
                }
                let within = all.iter().filter(|c| area.intersects(c.rect));
                self.graph.selected.extend(within.map(|c| c.id));
            }
            Press::Pull(pull) => {
                let near = NEAR * 1.5 / self.graph.zoom.min(1.0);
                let on = hit(all, &m.nodes, p, near);
                self.graph_tie(m, &pull, on, q);
            }
            Press::Pan | Press::Move(_) | Press::Number { .. } => {}
        }
    }

    /// Ends pulling a thread over something.
    fn graph_tie(&mut self, m: &Material, pull: &Pull, on: Option<Hit>, q: Pos2) {
        let inputs = |to: Which| match to {
            None => Some(surface_sockets()),
            Some(id) => m.nodes.node(id).map(|n| n.kind.info().inputs),
        };
        let ends = match (&pull.end, on) {
            (End::From(id, s), Some(Hit::In(to, i))) => Some(((*id, s.id), (to, i.id))),
            (End::From(id, s), Some(Hit::Card(to) | Hit::Number(to, _))) if to != Some(*id) => {
                // Over a node it goes where it suits, or to the row it is on.
                let row = match on {
                    Some(Hit::Number(_, i)) => Some(i),
                    _ => inputs(to).and_then(|l| fitting(l, s.kind)),
                };
                row.map(|i| ((*id, s.id), (to, i.id)))
            }
            (End::To(to, i), Some(Hit::Out(id, s))) => Some(((id, s.id), (*to, i.id))),
            (End::To(to, i), Some(Hit::Card(Some(id)) | Hit::Number(Some(id), _)))
                if *to != Some(id) =>
            {
                let outs = m.nodes.node(id).map_or(&[][..], |n| n.kind.info().outputs);
                let same = outs.iter().find(|o| o.kind == i.kind);
                let best = same.or(outs.first());
                best.map(|s| ((id, s.id), (*to, i.id)))
            }
            _ => None,
        };
        let material = m.id;
        match (ends, pull.off) {
            (Some(((from, out), (to, input))), off) if off != Some((to, input)) => {
                let mut p = json!({
                    "material": material, "from": from, "out": out, "input": input
                });
                if let Some(to) = to {
                    p["to"] = json!(to);
                }
                if let Some((node, name)) = off {
                    p["off"] = json!([node, name]);
                }
                self.run("node.link", &p);
            }
            (Some(_), _) => {}
            (None, Some((to, input))) => {
                let mut p = json!({ "material": material, "input": input });
                if let Some(to) = to {
                    p["to"] = json!(to);
                }
                self.run("node.unlink", &p);
            }
            (None, None) if on.is_none() && self.graph.rect.contains(q) => {
                self.graph_add_at(q, Some(pull.clone()));
            }
            _ => {}
        }
    }

    fn graph_draw(&mut self, ui: &mut Ui, look: &Look, m: &Material, all: &[Card]) {
        let g = &self.graph;
        let (z, rect) = (g.zoom, g.rect);
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        let ui = &ui;
        let paint = ui.painter().clone();
        let p = &look.palette;
        let dark = theme::is_dark(*p);
        self.graph_dots(&paint, dark);
        // Where a socket is, to run threads to it.
        let end_in = |to: Which, input: &str| {
            let c = all.iter().find(|c| c.id == to)?;
            let y = c.ins.iter().find(|s| s.0.id == input)?.1;
            Some(g.to(pos2(c.rect.left(), y)))
        };
        let end_out = |id: NodeId, out: &str| {
            let c = all.iter().find(|c| c.id == Some(id))?;
            let s = c.outs.iter().find(|s| s.0.id == out)?;
            Some((g.to(pos2(c.rect.right(), s.1)), s.0.kind))
        };
        let pull = match &g.press {
            Some(Press::Pull(p)) => Some(p),
            _ => g.adding.as_ref().and_then(|a| a.pull.as_ref()),
        };
        let inner = m.nodes.nodes.iter();
        let links = inner
            .flat_map(|n| n.links.iter().map(|l| (Some(n.id), l)))
            .chain(m.nodes.surface.iter().map(|l| (None, l)));
        for (to, (input, l)) in links {
            if pull.is_some_and(|p| p.off == Some((to, input.as_str()))) {
                continue;
            }
            let (Some((a, kind)), Some(b)) = (end_out(l.node, &l.out), end_in(to, input)) else {
                continue;
            };
            let on = g.selected.contains(&to) || g.selected.contains(&Some(l.node));
            let ink = theme::socket(kind, dark);
            let ink = if on { ink } else { ink.gamma_multiply(0.6) };
            thread(&paint, a, b, z, Stroke::new((2.4 * z).max(1.0), ink));
        }
        for c in all {
            if rect.intersects(Rect::from_min_max(g.to(c.rect.min), g.to(c.rect.max)).expand(8.0)) {
                self.graph_card(ui, look, m, c);
            }
        }
        if let Some(pull) = pull {
            let there = match &g.press {
                Some(Press::Pull(_)) => ui.input(|i| i.pointer.latest_pos()),
                _ => g.adding.as_ref().map(|a| a.screen),
            };
            let ends = match (&pull.end, there) {
                (End::From(id, s), Some(q)) => end_out(*id, s.id).map(|a| (a.0, q, s.kind)),
                (End::To(to, s), Some(q)) => end_in(*to, s.id).map(|b| (q, b, s.kind)),
                _ => None,
            };
            if let Some((a, b, kind)) = ends {
                let ink = theme::socket(kind, dark);
                thread(&paint, a, b, z, Stroke::new((2.4 * z).max(1.0), ink));
            }
        }
        if let (Some(Press::Box(a)), Some(q)) = (&g.press, ui.input(|i| i.pointer.latest_pos())) {
            let b = Rect::from_two_pos(g.to(pos2(a.x, a.y)), q);
            let c = color(p.accent_default).gamma_multiply(0.18);
            paint.rect_filled(b, CornerRadius::same(4), c);
        }
    }

    /// The dots behind, that show how far it is and where it goes.
    fn graph_dots(&self, paint: &egui::Painter, dark: bool) {
        let g = &self.graph;
        let mut step = 24.0;
        while step * g.zoom < 18.0 {
            step *= 2.0;
        }
        let ink = theme::hex(if dark { 0x34363E } else { 0xC9CCD5 });
        let ink = color(ink);
        let (lo, hi) = (g.at(g.rect.min), g.at(g.rect.max));
        let mut y = (lo.y / step).ceil() * step;
        while y < hi.y {
            let mut x = (lo.x / step).ceil() * step;
            while x < hi.x {
                paint.circle_filled(g.to(pos2(x, y)), 1.1, ink);
                x += step;
            }
            y += step;
        }
    }

    fn graph_card(&self, ui: &Ui, look: &Look, m: &Material, c: &Card) {
        let g = &self.graph;
        let (z, p) = (g.zoom, &look.palette);
        let dark = theme::is_dark(*p);
        let paint = ui.painter();
        let place = |r: Rect| Rect::from_min_max(g.to(r.min), g.to(r.max));
        let r = place(c.rect);
        let round = CornerRadius::same((10.0 * z).round().clamp(2.0, 24.0) as u8);
        if g.selected.contains(&c.id) {
            let grow = CornerRadius::same((12.0 * z).round().clamp(3.0, 28.0) as u8);
            paint.rect_filled(r.expand(2.0), grow, color(p.accent_default));
        }
        paint.rect_filled(r, round, color(p.surface_raised));
        let node = c.id.and_then(|id| m.nodes.node(id));
        // Too small to be read.
        let words = z > 0.42;
        let ink = color(p.text_primary);
        let quiet = color(p.text_secondary);
        let mid = |y: f32| g.to(pos2(c.rect.left(), y)).y;
        if words {
            let says = node.map_or_else(|| tr("Surface"), |n| title(&n.kind));
            let at = pos2(r.left() + 10.0 * z, mid(c.rect.top() + HEAD / 2.0));
            let font = theme::strong(12.5 * z);
            crate::outliner::cut(ui, at, r.width() - 20.0 * z, &says, font, ink);
        }
        if let Some(s) = c.shown.map(place) {
            let low = CornerRadius::same((6.0 * z).round().clamp(1.0, 16.0) as u8);
            match c.id.and_then(|id| g.swatches.get(id)) {
                Some(t) => {
                    let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                    let shape = egui::epaint::RectShape::filled(s, low, Color32::WHITE);
                    paint.add(shape.with_texture(t, all));
                }
                None => {
                    paint.rect_filled(s, low, w::fills(look).0);
                }
            }
        }
        let font = egui::FontId::proportional(11.5 * z);
        let dot = |at: Pos2, kind| {
            let size = (4.6 * z).max(2.0);
            paint.circle_filled(at, size + (1.6 * z).max(0.8), color(p.surface_raised));
            paint.circle_filled(at, size, theme::socket(kind, dark));
        };
        for (s, y) in &c.outs {
            if words {
                let at = pos2(r.right() - 12.0 * z, mid(*y));
                let align = egui::Align2::RIGHT_CENTER;
                paint.text(at, align, tr(s.label), font.clone(), quiet);
            }
            dot(pos2(r.right(), mid(*y)), s.kind);
        }
        for (s, y) in &c.ins {
            if words {
                self.graph_input_row(ui, look, m, c, (s, mid(*y)));
            }
            dot(pos2(r.left(), mid(*y)), s.kind);
        }
    }

    /// The name of an input and what it is now.
    fn graph_input_row(&self, ui: &Ui, look: &Look, m: &Material, c: &Card, row: (&Socket, f32)) {
        let (s, y) = row;
        let (z, p) = (self.graph.zoom, &look.palette);
        let (left, right) = (self.graph.to(c.rect.min).x, self.graph.to(c.rect.max).x);
        let paint = ui.painter();
        let font = egui::FontId::proportional(11.5 * z);
        let (ink, quiet) = (color(p.text_primary), color(p.text_secondary));
        let mut room = right - left - 24.0 * z;
        if !linked(&m.nodes, c.id, s.id) && s.id != "height" {
            let v = value_of(m, c.id, s);
            let at = Rect::from_min_max(
                pos2(left + 8.0 * z, y - (ROW / 2.0 - 1.5) * z),
                pos2(right - 8.0 * z, y + (ROW / 2.0 - 1.5) * z),
            );
            let end = pos2(at.right() - 6.0 * z, y);
            let align = egui::Align2::RIGHT_CENTER;
            let round = CornerRadius::same((5.0 * z).round().clamp(1.0, 14.0) as u8);
            match (s.kind, s.space) {
                (SocketKind::Number, _) => {
                    paint.rect_filled(at, round, w::fills(look).0);
                    let span = s.range[1] - s.range[0];
                    if span <= 4.0 {
                        let t = ((v.x - s.range[0]) / span).clamp(0.0, 1.0);
                        let part = at.with_max_x(at.left() + at.width() * t);
                        let part = paint.with_clip_rect(part.intersect(paint.clip_rect()));
                        part.rect_filled(at, round, color(p.accent_subtle));
                    }
                    let r = paint.text(end, align, short(v.x), font.clone(), ink);
                    room = r.left() - left - 22.0 * z;
                }
                (SocketKind::Color, _) => {
                    let top = v.max_element().max(1.0);
                    let c = egui::Rgba::from_rgb(v.x / top, v.y / top, v.z / top);
                    let box_ = Rect::from_min_max(
                        pos2(right - 44.0 * z, at.top() + 1.5 * z),
                        pos2(right - 8.0 * z, at.bottom() - 1.5 * z),
                    );
                    paint.rect_filled(box_.expand(z), round, w::fills(look).0);
                    paint.rect_filled(box_, round, c);
                    room = box_.left() - left - 18.0 * z;
                }
                (_, Some(space)) => {
                    let says = tr(space_name(space));
                    let ink = color(p.text_tertiary);
                    let r = paint.text(end, align, says, font.clone(), ink);
                    room = r.left() - left - 22.0 * z;
                }
                _ => {
                    let says = [v.x, v.y, v.z].map(short).join("  ");
                    let r = paint.text(end, align, says, font.clone(), ink);
                    room = r.left() - left - 22.0 * z;
                }
            }
        }
        let at = pos2(left + 14.0 * z, y);
        crate::outliner::cut(ui, at, room.max(0.0), &tr(s.label), font, quiet);
    }

    /// The list of nodes to add, where it was asked for.
    fn graph_adding(&mut self, ui: &mut Ui, look: &Look, m: Option<&Material>) {
        let (Some(mut a), Some(m)) = (self.graph.adding.take(), m) else {
            return;
        };
        let mut open = true;
        let mut chosen = None;
        let id = Id::unique("relieve add node");
        egui::Popup::new(id, ui.ctx().clone(), a.screen, ui.layer_id())
            .kind(egui::PopupKind::Menu)
            .align(egui::RectAlign::BOTTOM_START)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .open_bool(&mut open)
            .show(|ui| {
                ui.set_width(210.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                let r = ui.add(
                    egui::TextEdit::singleline(&mut a.find)
                        .hint_text(tr("Find a node"))
                        .frame(w::field(look))
                        .char_limit(60)
                        .desired_width(ui.available_width()),
                );
                if std::mem::take(&mut a.fresh) {
                    r.request_focus();
                }
                let enter = ui.input(|i| i.key_pressed(Key::Enter));
                ui.add_space(4.0);
                let find = a.find.trim().to_lowercase();
                egui::ScrollArea::vertical()
                    .max_height(300.0)
                    .min_scrolled_height(300.0)
                    // It keeps its size, so that the field stays where it is while typing.
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        for group in GROUPS {
                            let fits = |k: &&relieve_scene::nodes::KindInfo| {
                                let name = tr(k.label).to_lowercase();
                                k.group == group && (name.contains(&find) || k.id.contains(&find))
                            };
                            let mut first = true;
                            for k in kinds().iter().filter(fits) {
                                if std::mem::take(&mut first) {
                                    ui.add_space(3.0);
                                    let t =
                                        egui::RichText::new(tr(group)).font(theme::strong(11.5));
                                    ui.horizontal(|ui| {
                                        ui.add_space(10.0);
                                        ui.label(t.color(color(look.palette.text_tertiary)));
                                    });
                                }
                                let hit = w::menu_row(ui, look, "", &tr(k.label), "").clicked();
                                if hit || (enter && chosen.is_none() && !find.is_empty()) {
                                    chosen = Some(k.id);
                                }
                            }
                        }
                    });
            });
        let Some(kind) = chosen else {
            if open {
                self.graph.adding = Some(a);
            }
            return;
        };
        let mut p = json!({ "material": m.id, "kind": kind });
        let mut at = a.at - Vec2::new(0.0, HEAD / 2.0);
        match a.pull.map(|p| p.end) {
            Some(End::From(id, s)) => p["from"] = json!([id, s.id]),
            Some(End::To(to, s)) => {
                p["feeds"] = json!([to, s.id]);
                at.x -= WIDE;
            }
            None => {}
        }
        p["at"] = numbers(at);
        if let Some(v) = self.done("node.add", &p) {
            let id = v["node"].as_u64().and_then(|n| NodeId::try_from(n).ok());
            self.graph.choose(id);
            self.tab = crate::properties::Tab::Material;
        }
    }
}

/// The groups of kinds, in the order they are shown.
const GROUPS: [&str; 3] = ["Pattern", "Change", "Start"];

/// What a way to name a point is called.
pub fn space_name(s: Space) -> &'static str {
    match s {
        Space::Map => "Texture map",
        Space::Object => "Object",
        Space::Whole => "Whole object",
        Space::Normal => "Direction",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph() -> Graph {
        let mut g = Graph {
            at: Vec2::new(500.0, 0.0),
            ..Graph::default()
        };
        let n = g.add(Kind::Noise, Vec2::ZERO).unwrap();
        let from = Link {
            node: n,
            out: "value".into(),
        };
        g.link(from, None, "roughness").unwrap();
        g
    }

    #[test]
    fn sockets_and_numbers_are_found_where_they_are_drawn() {
        let g = graph();
        let all = cards(&g, true);
        let noise = &all[1];
        let at = |p: Pos2| hit(&all, &g, p, NEAR);
        let out = at(pos2(noise.rect.right(), noise.outs[0].1));
        assert!(matches!(out, Some(Hit::Out(1, s)) if s.id == "value"));
        let into = at(pos2(noise.rect.left(), noise.ins[0].1));
        assert!(matches!(into, Some(Hit::In(Some(1), s)) if s.id == "place"));
        let scale = at(pos2(noise.rect.center().x, noise.ins[1].1));
        assert!(matches!(scale, Some(Hit::Number(Some(1), s)) if s.id == "scale"));
        assert!(matches!(at(pos2(60.0, 10.0)), Some(Hit::Card(Some(1)))));
        // A linked input has no number to change.
        let rough = all[0].ins.iter().find(|s| s.0.id == "roughness").unwrap();
        let on = at(pos2(all[0].rect.center().x, rough.1));
        assert!(matches!(on, Some(Hit::Card(None))));
        assert!(at(pos2(300.0, 400.0)).is_none());
    }

    #[test]
    fn numbers_are_short() {
        for (v, t) in [
            (0.5, "0.5"),
            (0.0, "0"),
            (1234.5, "1234"),
            (12.345, "12.35"),
        ] {
            assert_eq!(short(v).len(), t.len(), "{v}");
        }
        assert_eq!(short(100.0), "100");
    }

    #[test]
    fn every_group_is_listed() {
        for k in kinds() {
            assert!(GROUPS.contains(&k.group), "{}", k.group);
        }
    }
}
