// SPDX-License-Identifier: MIT OR Apache-2.0
//! The part of the material page that is about its nodes.

use crate::app::{App, LOOKS};
use crate::graph::{inputs, space_name, title};
use crate::i18n::tr;
use crate::picker::Ask;
use crate::properties::{neat, wide};
use crate::widgets::{self as w, Number};
use egui::Ui;
use glam::Vec3;
use nodalia_theme::creator::{secondary_button, Look};
use relieve_scene::nodes::{
    Blend, Kind, Math, Node, Socket, SocketKind, Space, Stop, Wave, MAX_STOPS,
};
use relieve_scene::{Material, Wrap};
use serde_json::{json, Value};

const SET: &str = "node.set";
const SPACES: [Space; 4] = [Space::Object, Space::Whole, Space::Map, Space::Normal];
const WRAPS: [(Wrap, &str); 3] = [
    (Wrap::Repeat, "Repeat"),
    (Wrap::Mirror, "Mirrored"),
    (Wrap::Clamp, "Keep its edge"),
];

/// The number box that suits an input.
fn number_for(s: &Socket) -> Number {
    let (lo, hi) = (f64::from(s.range[0]), f64::from(s.range[1]));
    let fine = hi - lo <= 25.0;
    Number::new(lo..=hi, if fine { (hi - lo) / 400.0 } else { 0.02 }, 3)
}

/// The colour halfway along the widest gap, for a new stop.
fn between(stops: &[Stop]) -> Option<(usize, Stop)> {
    let gap = |i: &usize| stops[*i + 1].at - stops[*i].at;
    let i = (0..stops.len().checked_sub(1)?).max_by(|a, b| gap(a).total_cmp(&gap(b)))?;
    let (a, b) = (stops[i], stops[i + 1]);
    let mid = Stop {
        at: (a.at + b.at) / 2.0,
        color: a.color.lerp(b.color, 0.5),
    };
    Some((i + 1, mid))
}

impl App {
    /// If an input of the surface comes from the nodes, says so instead of showing its number.
    pub fn driven(&mut self, ui: &mut Ui, look: &Look, m: &Material, says: &str, on: &str) -> bool {
        if !m.nodes.surface.contains_key(on) {
            return false;
        }
        self.linked_row(ui, look, says, &json!({ "material": m.id, "input": on }));
        true
    }

    fn linked_row(&mut self, ui: &mut Ui, look: &Look, says: &str, off: &Value) {
        w::row(ui, look, says, |ui| {
            let gap = w::TALL + 6.0;
            ui.allocate_ui(egui::vec2(ui.available_width() - gap, w::TALL), |ui| {
                w::reading(ui, look, &tr("From the nodes"), None);
            });
            if w::tool(ui, look, "link-off", &tr("Unlink"), false, w::TALL).clicked() {
                self.run("node.unlink", off);
            }
        });
    }

    /// What there is about nodes on the page of a material.
    pub fn nodes_section(&mut self, ui: &mut Ui, look: &Look, m: &Material) {
        let chosen = self.graph.chosen();
        if let ([id], true) = (chosen.as_slice(), self.graph.open) {
            if let Some(n) = m.nodes.node(*id) {
                w::section(ui, look, &title(&n.kind), |ui| {
                    self.node(ui, look, m, n);
                });
            }
        }
        if m.nodes.surface.contains_key("height") {
            w::section(ui, look, &tr("Relief"), |ui| {
                self.driven(ui, look, m, &tr("Height"), "height");
                let mut f = wide(m.nodes.depth);
                let n = Number::new(-10.0..=10.0, 0.0005, 4).metres();
                if w::row(ui, look, &tr("Depth"), |ui| w::number(ui, look, &mut f, &n)) {
                    let p = json!({ "material": m.id, "depth": neat(f) });
                    self.change("node.relief", p);
                }
            });
        }
        if !self.graph.open {
            let says = if m.nodes.is_empty() {
                tr("Make patterns with nodes")
            } else {
                tr("Open the nodes")
            };
            if secondary_button(ui, look, &says, true).clicked() {
                self.arrange(LOOKS);
            }
            ui.add_space(6.0);
        }
    }

    fn node(&mut self, ui: &mut Ui, look: &Look, m: &Material, n: &Node) {
        self.node_settings(ui, look, m, n);
        for s in inputs(n) {
            let says = tr(s.label);
            if n.links.contains_key(s.id) {
                let off = json!({ "material": m.id, "to": n.id, "input": s.id });
                self.linked_row(ui, look, &says, &off);
                continue;
            }
            let v = n.value(s);
            let new = match (s.kind, s.space) {
                (_, Some(space)) => {
                    w::row(ui, look, &says, |ui| {
                        w::reading(ui, look, &tr(space_name(space)), None);
                    });
                    None
                }
                (SocketKind::Number, _) => {
                    let mut f = wide(v.x);
                    let share = s.range == [0.0, 1.0];
                    w::row(ui, look, &says, |ui| {
                        if share {
                            w::share(ui, look, &mut f, 0.0..=1.0)
                        } else {
                            w::number(ui, look, &mut f, &number_for(s))
                        }
                    })
                    .then(|| json!(neat(f)))
                }
                (SocketKind::Color, _) => {
                    let mut c = v.to_array();
                    let hit = w::row(ui, look, &says, |ui| w::tint(ui, look, s.id, &mut c));
                    hit.then(|| json!(c))
                }
                (SocketKind::Vector, _) => {
                    let new = Self::three(ui, look, &says, v, &number_for(s));
                    new.map(|v: Vec3| json!(v.to_array().map(|x| neat(wide(x)))))
                }
            };
            if let Some(v) = new {
                let p = json!({ "material": m.id, "node": n.id, "values": { s.id: v } });
                self.change(SET, p);
            }
        }
    }

    fn node_settings(&mut self, ui: &mut Ui, look: &Look, m: &Material, n: &Node) {
        let with = |k: &str, v: Value| json!({ "material": m.id, "node": n.id, k: v });
        // One of several, by where it is in the list.
        let one = |ui: &mut Ui, says: &str, names: Vec<String>, on: Option<usize>| {
            w::row(ui, look, says, |ui| {
                w::pick(ui, look, "node setting", &names, on.unwrap_or(0))
            })
        };
        let flag = |app: &mut App, ui: &mut Ui, says: String, key: &str, v: bool| {
            let mut v = v;
            if w::row(ui, look, &says, |ui| w::switch(ui, look, &says, &mut v)) {
                app.run(SET, &with(key, json!(v)));
            }
        };
        match &n.kind {
            Kind::Place { space } => {
                let names = SPACES.iter().map(|s| tr(space_name(*s))).collect();
                let on = SPACES.iter().position(|s| s == space);
                if let Some(s) = one(ui, &tr("From"), names, on).and_then(|i| SPACES.get(i)) {
                    self.run(SET, &with("space", json!(s)));
                }
            }
            Kind::Picture {
                image,
                wrap,
                nearest,
                data,
            } => {
                let off = json!({ "material": m.id, "node": n.id, "path": false });
                let ask = Ask::Node(m.id, n.id);
                let off = ("node.picture", &off);
                self.picture_row(ui, look, &tr("Picture"), *image, ask, off);
                let names = WRAPS.iter().map(|x| tr(x.1)).collect();
                let on = WRAPS.iter().position(|x| x.0 == wrap[0]);
                if let Some(x) = one(ui, &tr("Past its edge"), names, on).and_then(|i| WRAPS.get(i))
                {
                    self.run(SET, &with("wrap", json!([x.0, x.0])));
                }
                flag(self, ui, tr("Sharp pixels"), "nearest", *nearest);
                flag(self, ui, tr("Holds numbers"), "data", *data);
            }
            Kind::Waves { shape } => {
                let all = [Wave::Bands, Wave::Rings];
                let names = vec![tr("Bands"), tr("Rings")];
                let on = all.iter().position(|x| x == shape);
                if let Some(x) = one(ui, &tr("Shape"), names, on).and_then(|i| all.get(i)) {
                    self.run(SET, &with("shape", json!(x)));
                }
            }
            Kind::Gradient { round } => {
                flag(self, ui, tr("From the middle"), "round", *round);
            }
            Kind::Math { how } => {
                let names = Math::ALL.iter().map(|x| tr(x.2)).collect();
                let on = Math::ALL.iter().position(|x| x.0 == *how);
                let new = one(ui, &tr("Does"), names, on).and_then(|i| Math::ALL.get(i));
                if let Some(x) = new {
                    self.run(SET, &with("how", json!(x.0)));
                }
            }
            Kind::Mix { how } => {
                let names = Blend::ALL.iter().map(|x| tr(x.2)).collect();
                let on = Blend::ALL.iter().position(|x| x.0 == *how);
                let new = one(ui, &tr("Does"), names, on).and_then(|i| Blend::ALL.get(i));
                if let Some(x) = new {
                    self.run(SET, &with("how", json!(x.0)));
                }
            }
            Kind::Ramp { stops, soft } => {
                self.ramp(ui, look, stops, &with);
                flag(self, ui, tr("Soft"), "soft", *soft);
            }
            _ => {}
        }
    }

    /// The colours of a ramp, one to a row.
    fn ramp(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        stops: &[Stop],
        with: &dyn Fn(&str, Value) -> Value,
    ) {
        for (i, s) in stops.iter().enumerate() {
            let says = if i == 0 { tr("Colors") } else { String::new() };
            w::row(ui, look, &says, |ui| {
                let room = ui.available_width() - w::TALL - 12.0;
                let mut new = *s;
                let mut hit = false;
                ui.allocate_ui(egui::vec2(room * 0.45, w::TALL), |ui| {
                    let mut c = s.color.to_array();
                    if w::tint(ui, look, &format!("stop {i}"), &mut c) {
                        new.color = Vec3::from_array(c);
                        hit = true;
                    }
                });
                ui.allocate_ui(egui::vec2(room * 0.55, w::TALL), |ui| {
                    // Between its neighbours, so that they keep their order.
                    let lo = i.checked_sub(1).and_then(|i| stops.get(i));
                    let lo = lo.map_or(0.0, |s| wide(s.at));
                    let hi = stops.get(i + 1).map_or(1.0, |s| wide(s.at));
                    let mut f = wide(s.at);
                    let n = Number::new(lo..=hi.max(lo), 0.003, 3);
                    if w::number(ui, look, &mut f, &n) {
                        new.at = neat(f) as f32;
                        hit = true;
                    }
                });
                if hit {
                    let mut all = stops.to_vec();
                    all[i] = new;
                    self.change(SET, with("stops", json!(all)));
                }
                ui.add_enabled_ui(stops.len() > 2, |ui| {
                    if w::tool(ui, look, "close", &tr("Take off"), false, w::TALL).clicked() {
                        let mut all = stops.to_vec();
                        all.remove(i);
                        self.run(SET, &with("stops", json!(all)));
                    }
                });
            });
        }
        if stops.len() < MAX_STOPS {
            w::row(ui, look, "", |ui| {
                if secondary_button(ui, look, &tr("Add color"), true).clicked() {
                    if let Some((i, s)) = between(stops) {
                        let mut all = stops.to_vec();
                        all.insert(i, s);
                        self.run(SET, &with("stops", json!(all)));
                    }
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_colour_goes_in_the_widest_gap() {
        let at = |at: f32| Stop {
            at,
            color: Vec3::splat(at),
        };
        let (i, s) = between(&[at(0.0), at(0.2), at(1.0)]).unwrap();
        assert_eq!(i, 2);
        assert!((s.at - 0.6).abs() < 1e-6 && (s.color.x - 0.6).abs() < 1e-6);
        assert!(between(&[]).is_none());
    }
}
