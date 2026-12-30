// SPDX-License-Identifier: MIT OR Apache-2.0
//! The properties of what is active, of its material, of the world and of the render. Dragging a
//! value shows it at once; letting go makes it one step in the history.

use crate::app::App;
use crate::i18n::{said, tr, trf};
use crate::menu;
use crate::picker::Ask;
use crate::theme;
use crate::widgets::{self as w, Number};
use egui::{pos2, vec2, Align2, CornerRadius, Rect, Sense, Ui};
use glam::Vec3;
use nodalia_theme::creator::{secondary_button, Look};
use nodalia_theme::for_egui::color;
use relieve_engine::Mode;
use relieve_mesh::modifier::Modifier;
use relieve_mesh::{Axis, BooleanKind, DeformKind};
use relieve_scene::{
    AlphaMode, CameraKind, ImageId, LightKind, Material, Object, ObjectKind, Texture, ToneMap,
    Unit, WorldKind,
};
use serde_json::{json, Value};

/// The kinds of property.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Object,
    Modifiers,
    Material,
    World,
    Render,
}

pub const TABS: [(Tab, &str, &str); 5] = [
    (Tab::Object, "cube", "Object"),
    (Tab::Modifiers, "effects", "Modifiers"),
    (Tab::Material, "material", "Material"),
    (Tab::World, "globe", "World"),
    (Tab::Render, "image", "Render"),
];

/// The names of the modifiers.
const MODIFIERS: [(&str, &str); 11] = [
    ("subdivision", "Subdivision"),
    ("mirror", "Mirror"),
    ("array", "Array"),
    ("solidify", "Thickness"),
    ("bevel", "Bevel"),
    ("displace", "Displace"),
    ("deform", "Deform"),
    ("smooth", "Smooth"),
    ("weld", "Weld"),
    ("triangulate", "Triangulate"),
    ("boolean", "Boolean"),
];

pub fn neat(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

pub fn wide(v: f32) -> f64 {
    neat(f64::from(v))
}

fn unit(hi: f64) -> Number {
    Number::new(0.0..=hi, 0.01, 3)
}

impl App {
    pub fn properties(&mut self, ui: &mut Ui, look: &Look) {
        let mut names = Vec::new();
        for (_, icon, label) in TABS {
            names.push((icon, tr(label)));
        }
        let list: Vec<(&str, &str)> = names.iter().map(|(i, n)| (*i, n.as_str())).collect();
        let on = TABS.iter().position(|t| t.0 == self.tab).unwrap_or(0);
        ui.horizontal(|ui| {
            if let Some(i) = w::choices(ui, look, &list, on) {
                if let Some(t) = TABS.get(i) {
                    self.tab = t.0;
                }
            }
            let name = TABS.get(on).map_or("", |t| t.2);
            ui.label(egui::RichText::new(tr(name)).font(theme::strong(13.0)));
        });
        ui.add_space(6.0);
        w::scroll(ui, ("properties", self.tab as usize), |ui| match self.tab {
            Tab::Object => self.object_page(ui, look),
            Tab::Modifiers => self.modifiers_page(ui, look),
            Tab::Material => self.material_page(ui, look),
            Tab::World => self.world_page(ui, look),
            Tab::Render => self.render_page(ui, look),
        });
    }

    /// Three numbers, one under another. Gives them all when one changed.
    pub fn three(ui: &mut Ui, look: &Look, name: &str, v: Vec3, n: &Number) -> Option<Vec3> {
        let axes = theme::axes(theme::mode(ui.ctx()).is_dark());
        let mut out = v;
        let mut changed = false;
        for (i, (letter, c)) in ["X", "Y", "Z"].into_iter().zip(axes).enumerate() {
            let says = if i == 0 { name } else { "" };
            changed |= w::row(ui, look, says, |ui| {
                let mut f = wide(v[i]);
                let hit = w::number(ui, look, &mut f, &n.clone().mark(letter, c));
                if hit {
                    out[i] = f as f32;
                }
                hit
            });
        }
        changed.then_some(out)
    }

    /// A number that belongs to a setting of a command.
    fn number_of(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        says: &str,
        v: f32,
        n: &Number,
        to: (&'static str, &str, &Value),
    ) {
        let mut f = wide(v);
        if w::row(ui, look, says, |ui| w::number(ui, look, &mut f, n)) {
            let mut p = to.2.clone();
            p[to.1] = json!(neat(f));
            self.change(to.0, p);
        }
    }

    fn object_page(&mut self, ui: &mut Ui, look: &Look) {
        let Some(o) = self.session.active().cloned() else {
            w::hint(ui, look, &tr("Select an object to see its properties"));
            return;
        };
        self.name_row(ui, look, &o);
        // Inside a mesh, what is selected in it matters more than where it is.
        let inside = matches!(self.session.mode(), Mode::Edit(_));
        if inside {
            self.measurements(ui, look);
        }
        let deg = o.transform.rotation.map(f32::to_degrees);
        w::section(ui, look, &tr("Transform"), |ui| {
            let id = json!(o.id);
            if let Some(v) = Self::three(
                ui,
                look,
                &tr("Location"),
                o.transform.location,
                &Number::length(),
            ) {
                self.change(
                    "transform.set",
                    json!({"object": id, "location": v.to_array()}),
                );
            }
            if let Some(v) = Self::three(ui, look, &tr("Rotation"), deg, &Number::degrees()) {
                self.change(
                    "transform.set",
                    json!({"object": id, "rotation": v.to_array()}),
                );
            }
            let n = Number::new(-1e4..=1e4, 0.01, 3);
            if let Some(v) = Self::three(ui, look, &tr("Scale"), o.transform.scale, &n) {
                self.change(
                    "transform.set",
                    json!({"object": id, "scale": v.to_array()}),
                );
            }
        });
        if let Some(size) = self.session.size_of(&mut self.ev, o.id) {
            w::section(ui, look, &tr("Size"), |ui| {
                let n = Number::new(0.0..=1e6, 0.01, 3).metres();
                if let Some(mut v) = Self::three(ui, look, &tr("Along its axes"), size, &n) {
                    // Zero is where a drag passes by; what is flat stays flat.
                    for i in 0..3 {
                        if v[i] <= 0.0 {
                            v[i] = size[i];
                        }
                    }
                    self.change(
                        "transform.size",
                        json!({"object": o.id, "size": v.to_array()}),
                    );
                }
            });
        }
        if !inside {
            self.measurements(ui, look);
        }
        match &o.kind {
            ObjectKind::Light(l) => self.light(ui, look, l),
            ObjectKind::Camera(c) => self.camera(ui, look, &o, c),
            ObjectKind::Mesh(_) => self.mesh(ui, look, &o),
            ObjectKind::Empty => {}
        }
        w::section(ui, look, &tr("Visibility"), |ui| {
            let (mut a, mut b) = (o.visible, o.rendered);
            if w::row(ui, look, &tr("In the view"), |ui| {
                w::switch(ui, look, &tr("In the view"), &mut a)
            }) {
                self.run("object.set", &json!({"object": o.id, "visible": a}));
            }
            if w::row(ui, look, &tr("In pictures"), |ui| {
                w::switch(ui, look, &tr("In pictures"), &mut b)
            }) {
                self.run("object.set", &json!({"object": o.id, "rendered": b}));
            }
        });
    }

    fn name_row(&mut self, ui: &mut Ui, look: &Look, o: &Object) {
        let key = ui.scope_id().with(("name", o.id));
        let mut text = ui
            .data(|d| d.get_temp::<String>(key))
            .unwrap_or_else(|| o.name.clone());
        let r = ui.add(
            egui::TextEdit::singleline(&mut text)
                .frame(w::field(look))
                .char_limit(120)
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(ui.available_width()),
        );
        if r.has_focus() {
            ui.data_mut(|d| d.insert_temp(key, text));
        } else {
            ui.data_mut(|d| d.remove::<String>(key));
            let new = text.trim();
            if r.lost_focus() && !new.is_empty() && new != o.name {
                self.run("object.set", &json!({"object": o.id, "name": new}));
            }
        }
        ui.add_space(4.0);
    }

    fn light(&mut self, ui: &mut Ui, look: &Look, l: &relieve_scene::Light) {
        w::section(ui, look, &tr("Light"), |ui| {
            let kinds = ["point", "sun", "spot", "area"];
            let names = ["Point", "Sun", "Spot", "Area"].map(tr);
            let on = match l.kind {
                LightKind::Point { .. } => 0,
                LightKind::Sun { .. } => 1,
                LightKind::Spot { .. } => 2,
                LightKind::Area { .. } => 3,
            };
            if let Some(i) = w::row(ui, look, &tr("Kind"), |ui| {
                w::pick(ui, look, "light", &names, on)
            }) {
                self.run("light.set", &json!({"type": kinds.get(i)}));
            }
            let mut c = l.color.to_array();
            if w::row(ui, look, &tr("Color"), |ui| {
                w::tint(ui, look, "light color", &mut c)
            }) {
                self.change("light.set", json!({"color": c}));
            }
            let none = json!({});
            let sun = matches!(l.kind, LightKind::Sun { .. });
            let power = Number::new(0.0..=1e7, (f64::from(l.power) * 0.01).max(0.01), 2)
                .unit(if sun { " W/m²" } else { " W" });
            self.number_of(
                ui,
                look,
                &tr("Power"),
                l.power,
                &power,
                ("light.set", "power", &none),
            );
            let len = Number::new(0.0..=1e4, 0.005, 3).metres();
            match l.kind {
                LightKind::Sun { angle } => {
                    let n = Number::new(0.0..=90.0, 0.05, 2).unit("°");
                    self.number_of(
                        ui,
                        look,
                        &tr("Softness"),
                        angle,
                        &n,
                        ("light.set", "angle", &none),
                    );
                }
                LightKind::Point { radius } => {
                    self.number_of(
                        ui,
                        look,
                        &tr("Radius"),
                        radius,
                        &len,
                        ("light.set", "radius", &none),
                    );
                }
                LightKind::Spot {
                    radius,
                    angle,
                    blend,
                } => {
                    self.number_of(
                        ui,
                        look,
                        &tr("Radius"),
                        radius,
                        &len,
                        ("light.set", "radius", &none),
                    );
                    let n = Number::new(1.0..=179.0, 0.5, 1).unit("°");
                    self.number_of(
                        ui,
                        look,
                        &tr("Cone"),
                        angle,
                        &n,
                        ("light.set", "angle", &none),
                    );
                    let mut b = wide(blend);
                    if w::row(ui, look, &tr("Soft edge"), |ui| {
                        w::share(ui, look, &mut b, 0.0..=1.0)
                    }) {
                        self.change("light.set", json!({"blend": b}));
                    }
                }
                LightKind::Area { width, height } => {
                    self.number_of(
                        ui,
                        look,
                        &tr("Width"),
                        width,
                        &len,
                        ("light.set", "width", &none),
                    );
                    self.number_of(
                        ui,
                        look,
                        &tr("Height"),
                        height,
                        &len,
                        ("light.set", "height", &none),
                    );
                }
            }
        });
    }

    fn camera(&mut self, ui: &mut Ui, look: &Look, o: &Object, c: &relieve_scene::Camera) {
        w::section(ui, look, &tr("Lens"), |ui| {
            let none = json!({});
            let names = [tr("Perspective"), tr("Flat")];
            let on = usize::from(matches!(c.kind, CameraKind::Orthographic { .. }));
            if let Some(i) = w::row(ui, look, &tr("Projection"), |ui| {
                w::pick(ui, look, "projection", &names, on)
            }) {
                let to = if i == 0 {
                    json!({"focal": 50})
                } else {
                    json!({"size": 5})
                };
                self.run("camera.set", &to);
            }
            let len = Number::new(1e-4..=1e6, 0.01, 3).metres();
            match c.kind {
                CameraKind::Perspective { focal } => {
                    let n = Number::new(1.0..=1000.0, 0.25, 1).unit(" mm");
                    self.number_of(
                        ui,
                        look,
                        &tr("Focal length"),
                        focal,
                        &n,
                        ("camera.set", "focal", &none),
                    );
                }
                CameraKind::Orthographic { size } => {
                    self.number_of(
                        ui,
                        look,
                        &tr("Width"),
                        size,
                        &len,
                        ("camera.set", "size", &none),
                    );
                }
            }
            let stop = Number::new(0.0..=128.0, 0.05, 2);
            self.number_of(
                ui,
                look,
                &tr("Aperture f/"),
                c.f_stop,
                &stop,
                ("camera.set", "fStop", &none),
            );
            if c.f_stop > 0.0 {
                self.number_of(
                    ui,
                    look,
                    &tr("Focus"),
                    c.focus,
                    &len,
                    ("camera.set", "focus", &none),
                );
            }
        });
        if self.session.scene().camera != Some(o.id)
            && secondary_button(ui, look, &tr("Use this camera"), true).clicked()
        {
            self.run("camera.active", &Value::Null);
        }
    }

    fn mesh(&mut self, ui: &mut Ui, look: &Look, o: &Object) {
        let Some(d) = o.mesh() else { return };
        let ev = self.ev.get(self.session.scene(), o.id, d);
        let (from, now) = (d.mesh.clone(), ev.mesh.clone());
        let topo = self.session.topology(&from);
        w::section(ui, look, &tr("Mesh"), |ui| {
            let mut line = |name: &str, a: usize, b: usize| {
                w::row(ui, look, &tr(name), |ui| {
                    let text = if a == b {
                        a.to_string()
                    } else {
                        trf("{}, {} modified", &[&a.to_string(), &b.to_string()])
                    };
                    ui.label(text);
                });
            };
            line("Vertices", from.vertex_count(), now.vertex_count());
            line("Faces", from.face_count(), now.face_count());
            w::row(ui, look, &tr("Closed"), |ui| {
                ui.label(if topo.is_closed() {
                    tr("Yes")
                } else {
                    trf("No, {} open edges", &[&topo.border_count().to_string()])
                });
            });
            let smooth = (0..from.face_count()).any(|f| from.is_smooth(f));
            let names = [tr("Flat"), tr("Smooth")];
            let list: Vec<(&str, &str)> = names.iter().map(|m| ("", m.as_str())).collect();
            if let Some(i) = w::row(ui, look, &tr("Shading"), |ui| {
                w::choices(ui, look, &list, usize::from(smooth))
            }) {
                self.run("object.shade", &json!({"smooth": i == 1, "angle": 40}));
            }
            let maps = [
                ("seams", "By its seams"),
                ("charts", "Charts"),
                ("box", "Box"),
                ("planar", "Flat, from above"),
                ("sphere", "Sphere"),
            ];
            let has = if from.has_uvs() {
                tr("Unwrapped")
            } else {
                tr("Not yet")
            };
            let mut names = vec![has];
            names.extend(
                maps.iter()
                    .map(|m| trf("Unwrap: {}", &[&tr(m.1).to_lowercase()])),
            );
            if let Some(i) = w::row(ui, look, &tr("Texture map"), |ui| {
                w::pick(ui, look, "unwrap", &names, 0)
            }) {
                if let Some(m) = i.checked_sub(1).and_then(|i| maps.get(i)) {
                    self.run("uv.unwrap", &json!({"method": m.0}));
                }
            }
            if from.has_uvs() && !self.map.open {
                crate::map::show(ui, look, &from);
            }
        });
    }

    fn modifiers_page(&mut self, ui: &mut Ui, look: &Look) {
        let Some(o) = self.session.active().cloned() else {
            w::hint(ui, look, &tr("Select a mesh to see its modifiers"));
            return;
        };
        let Some(d) = o.mesh() else {
            w::hint(ui, look, &tr("Only meshes have modifiers"));
            return;
        };
        let add = secondary_button(ui, look, &tr("Add modifier"), true);
        egui::Popup::menu(&add).show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.set_width(230.0);
            for (id, name) in MODIFIERS {
                if w::menu_row(ui, look, "", &tr(name), "").clicked() {
                    let mut p = json!({"type": id});
                    if id == "boolean" {
                        // What it cuts with would hide the cut.
                        p["hide"] = json!(true);
                    }
                    self.run("modifier.add", &p);
                    ui.close();
                }
            }
        });
        ui.add_space(6.0);
        if d.modifiers.is_empty() {
            w::hint(
                ui,
                look,
                &tr("Modifiers change the shape and leave the mesh as it is, so they can be changed or taken off at any time."),
            );
        }
        let failed: Vec<(usize, String)> = self
            .ev
            .get(self.session.scene(), o.id, d)
            .failed
            .iter()
            .map(|(i, e)| (*i, e.to_string()))
            .collect();
        let count = d.modifiers.len();
        for (i, m) in d.modifiers.iter().enumerate() {
            let frame = egui::Frame::NONE
                .fill(color(look.palette.surface_raised))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::symmetric(10, 6));
            frame.show(ui, |ui| {
                ui.push_id(("modifier", i), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let (r, _) = ui.allocate_exact_size(
                            vec2((ui.available_width() - 26.0 * 5.0 - 6.0).max(20.0), 28.0),
                            Sense::hover(),
                        );
                        crate::outliner::cut(
                            ui,
                            r.left_center(),
                            r.width(),
                            &tr(&m.name),
                            theme::strong(13.0),
                            color(if m.enabled {
                                look.palette.text_primary
                            } else {
                                look.palette.text_disabled
                            }),
                        );
                        ui.add_space(6.0);
                        let eye = if m.enabled { "view" } else { "eye-off" };
                        let says = if m.enabled {
                            tr("Turn off")
                        } else {
                            tr("Turn on")
                        };
                        if w::tool(ui, look, eye, &says, false, w::TALL).clicked() {
                            self.run("modifier.set", &json!({"index": i, "enabled": !m.enabled}));
                        }
                        ui.add_enabled_ui(i > 0, |ui| {
                            if w::tool(ui, look, "chevron-up", &tr("Before"), false, w::TALL)
                                .clicked()
                            {
                                self.run(
                                    "modifier.move",
                                    &json!({"index": i, "to": i.saturating_sub(1)}),
                                );
                            }
                        });
                        ui.add_enabled_ui(i + 1 < count, |ui| {
                            if w::tool(ui, look, "chevron-down", &tr("After"), false, w::TALL)
                                .clicked()
                            {
                                self.run("modifier.move", &json!({"index": i, "to": i + 1}));
                            }
                        });
                        if w::tool(ui, look, "check", &tr("Apply to the mesh"), false, w::TALL)
                            .clicked()
                        {
                            self.run("modifier.apply", &json!({"index": i}));
                        }
                        if w::tool(ui, look, "delete", &tr("Take off"), false, w::TALL).clicked() {
                            self.run("modifier.remove", &json!({"index": i}));
                        }
                    });
                    ui.spacing_mut().item_spacing.y = 5.0;
                    if let Some((_, e)) = failed.iter().find(|f| f.0 == i) {
                        let ink = color(look.palette.status_danger_fg);
                        ui.label(egui::RichText::new(said(e)).size(12.0).color(ink));
                    }
                    self.modifier(ui, look, i, &m.modifier);
                });
            });
            ui.add_space(6.0);
        }
    }

    fn modifier(&mut self, ui: &mut Ui, look: &Look, i: usize, m: &Modifier) {
        const SET: &str = "modifier.set";
        let to = json!({"index": i});
        let len = Number::length();
        let some = |hi: f64| Number::new(1.0..=hi, 0.05, 0);
        // A whole number.
        let count = |app: &mut App, ui: &mut Ui, says: &str, key: &str, v: u32, n: &Number| {
            let mut f = f64::from(v);
            if w::row(ui, look, says, |ui| w::number(ui, look, &mut f, n)) {
                let mut p = to.clone();
                p[key] = json!(f.round().max(0.0) as u32);
                app.change(SET, p);
            }
        };
        match m {
            Modifier::Subdivision { levels, simple } => {
                count(
                    self,
                    ui,
                    &tr("Levels"),
                    "levels",
                    *levels,
                    &Number::new(0.0..=6.0, 0.02, 0),
                );
                let mut v = *simple;
                if w::row(ui, look, &tr("Keep the shape"), |ui| {
                    w::switch(ui, look, &tr("Keep the shape"), &mut v)
                }) {
                    self.run(SET, &json!({"index": i, "simple": v}));
                }
            }
            Modifier::Mirror { axes, weld } => {
                w::row(ui, look, &tr("Axes"), |ui| {
                    let mut now = *axes;
                    for (k, n) in ["X", "Y", "Z"].into_iter().enumerate() {
                        if letter(ui, look, n, axes[k]).clicked() {
                            now[k] = !now[k];
                            self.run(SET, &json!({"index": i, "axes": now}));
                        }
                    }
                });
                self.number_of(
                    ui,
                    look,
                    &tr("Join within"),
                    *weld,
                    &unit(10.0).metres(),
                    (SET, "weld", &to),
                );
            }
            Modifier::Array {
                count: n,
                relative,
                constant,
                weld,
            } => {
                count(self, ui, &tr("Copies"), "count", *n, &some(1000.0));
                let k = Number::new(-1e4..=1e4, 0.01, 3);
                if let Some(v) = Self::three(ui, look, &tr("Step, in sizes"), *relative, &k) {
                    self.change(SET, json!({"index": i, "relative": v.to_array()}));
                }
                if let Some(v) = Self::three(ui, look, &tr("Fixed step"), *constant, &len) {
                    self.change(SET, json!({"index": i, "constant": v.to_array()}));
                }
                self.number_of(
                    ui,
                    look,
                    &tr("Join within"),
                    *weld,
                    &unit(10.0).metres(),
                    (SET, "weld", &to),
                );
            }
            Modifier::Solidify { thickness, offset } => {
                self.number_of(
                    ui,
                    look,
                    &tr("Thickness"),
                    *thickness,
                    &len,
                    (SET, "thickness", &to),
                );
                let k = Number::new(-1.0..=1.0, 0.01, 2);
                self.number_of(
                    ui,
                    look,
                    &tr("To the inside"),
                    *offset,
                    &k,
                    (SET, "offset", &to),
                );
            }
            Modifier::Bevel {
                width,
                segments,
                angle,
            } => {
                self.number_of(
                    ui,
                    look,
                    &tr("Width"),
                    *width,
                    &unit(1e4).metres(),
                    (SET, "width", &to),
                );
                count(
                    self,
                    ui,
                    &tr("Segments"),
                    "segments",
                    *segments,
                    &some(32.0),
                );
                let k = Number::new(0.0..=180.0, 0.5, 1).unit("°");
                self.number_of(
                    ui,
                    look,
                    &tr("Sharp above"),
                    *angle,
                    &k,
                    (SET, "angle", &to),
                );
            }
            Modifier::Displace {
                strength,
                size,
                detail,
                seed,
            } => {
                self.number_of(
                    ui,
                    look,
                    &tr("Strength"),
                    *strength,
                    &len,
                    (SET, "strength", &to),
                );
                let k = Number::new(1e-3..=1e4, 0.01, 3).metres();
                self.number_of(ui, look, &tr("Size"), *size, &k, (SET, "size", &to));
                count(
                    self,
                    ui,
                    &tr("Detail"),
                    "detail",
                    *detail,
                    &Number::new(0.0..=8.0, 0.05, 0),
                );
                count(
                    self,
                    ui,
                    &tr("Pattern"),
                    "seed",
                    *seed,
                    &Number::new(0.0..=1e6, 0.1, 0),
                );
            }
            Modifier::Deform { kind, axis, amount } => {
                let kinds = [DeformKind::Twist, DeformKind::Bend, DeformKind::Taper];
                let names = [tr("Twist"), tr("Bend"), tr("Taper")];
                let on = kinds.iter().position(|k| k == kind).unwrap_or(0);
                if let Some(k) = w::row(ui, look, &tr("Kind"), |ui| {
                    w::pick(ui, look, "deform", &names, on)
                }) {
                    // An angle for one is a share for the other.
                    let start = if k == 2 { 0.5 } else { 45.0 };
                    self.run(
                        SET,
                        &json!({"index": i, "kind": kinds.get(k), "amount": start}),
                    );
                }
                w::row(ui, look, &tr("Axis"), |ui| {
                    for (n, a) in [("X", Axis::X), ("Y", Axis::Y), ("Z", Axis::Z)] {
                        if letter(ui, look, n, *axis == a).clicked() {
                            self.run(SET, &json!({"index": i, "axis": a}));
                        }
                    }
                });
                let k = if *kind == DeformKind::Taper {
                    Number::new(-10.0..=10.0, 0.01, 3)
                } else {
                    Number::degrees()
                };
                self.number_of(ui, look, &tr("Amount"), *amount, &k, (SET, "amount", &to));
            }
            Modifier::Smooth { factor, times } => {
                self.number_of(
                    ui,
                    look,
                    &tr("Strength"),
                    *factor,
                    &unit(1.0),
                    (SET, "factor", &to),
                );
                count(self, ui, &tr("Times"), "times", *times, &some(100.0));
            }
            Modifier::Weld { distance } => {
                self.number_of(
                    ui,
                    look,
                    &tr("Distance"),
                    *distance,
                    &unit(1e3).metres(),
                    (SET, "distance", &to),
                );
            }
            Modifier::Triangulate => {}
            Modifier::Boolean {
                operation,
                with,
                slot,
            } => {
                let kinds = [
                    BooleanKind::Difference,
                    BooleanKind::Union,
                    BooleanKind::Intersection,
                ];
                let names = [tr("Subtract"), tr("Unite"), tr("Intersect")];
                let on = kinds.iter().position(|k| k == operation).unwrap_or(0);
                if let Some(k) = w::row(ui, look, &tr("Operation"), |ui| {
                    w::pick(ui, look, "boolean", &names, on)
                }) {
                    self.run(SET, &json!({"index": i, "operation": kinds.get(k)}));
                }
                let scene = self.session.scene();
                let own = self.session.active().map(|o| o.id).unwrap_or_default();
                let fit =
                    |o: &&Object| o.mesh().is_some() && o.id != own && !scene.needs(o.id, own);
                let (mut ids, mut names) = (vec![None], vec![tr("Choose an object")]);
                for o in scene.objects.iter().filter(fit) {
                    ids.push(Some(o.id));
                    names.push(o.name.clone());
                }
                let on = ids.iter().position(|o| o == with).unwrap_or(0);
                if let Some(k) = w::row(ui, look, &tr("Object"), |ui| {
                    w::pick(ui, look, "boolean with", &names, on)
                }) {
                    self.run(SET, &json!({"index": i, "with": ids.get(k)}));
                }
                count(
                    self,
                    ui,
                    &tr("Material of the cut"),
                    "slot",
                    u32::from(*slot),
                    &Number::new(0.0..=255.0, 0.05, 0),
                );
            }
        }
    }

    fn material_page(&mut self, ui: &mut Ui, look: &Look) {
        let now = self.session.material().cloned();
        let mesh = self.session.active().is_some_and(|o| o.mesh().is_some());
        let all: Vec<(u32, String, Vec3)> = self
            .session
            .scene()
            .materials
            .iter()
            .map(|m| (m.id, m.name.clone(), m.base_color))
            .collect();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let mut names = vec![tr("Plain")];
            names.extend(all.iter().map(|m| m.1.clone()));
            let on = now
                .as_ref()
                .and_then(|m| all.iter().position(|a| a.0 == m.id))
                .map_or(0, |i| i + 1);
            ui.add_enabled_ui(mesh, |ui| {
                let room = ui.available_width() - 2.0 * (w::TALL + 6.0);
                ui.allocate_ui(vec2(room.max(60.0), w::TALL), |ui| {
                    if let Some(i) = w::pick(ui, look, "material", &names, on) {
                        let to = i.checked_sub(1).and_then(|i| all.get(i));
                        let to = to.map_or(json!(false), |m| json!(m.0));
                        self.run("material.assign", &json!({"material": to}));
                    }
                });
            });
            let r = w::tool(ui, look, "plus", &tr("New material"), false, w::TALL);
            egui::Popup::menu(&r).show(|ui| {
                ui.set_width(210.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                if w::menu_row(ui, look, "", &tr("Empty material"), "").clicked() {
                    self.run("material.add", &json!({"assign": mesh}));
                    ui.close();
                }
                w::menu_line(ui, look);
                for ready in relieve_engine::READY {
                    if w::menu_row(ui, look, "", &tr(ready.label), "").clicked() {
                        let p = json!({
                            "kind": ready.id, "assign": mesh, "name": tr(ready.label)
                        });
                        self.run("material.ready", &p);
                        ui.close();
                    }
                }
            });
            ui.add_enabled_ui(now.is_some(), |ui| {
                if w::tool(ui, look, "delete", &tr("Delete material"), false, w::TALL).clicked() {
                    self.run("material.remove", &Value::Null);
                }
            });
        });
        ui.add_space(6.0);
        let Some(m) = now else {
            let text = if mesh {
                tr("This has the plain material. Add one to give it a color.")
            } else {
                tr("Select a mesh to see its material")
            };
            w::hint(ui, look, &text);
            return;
        };
        self.material(ui, look, &m);
    }

    fn material(&mut self, ui: &mut Ui, look: &Look, m: &Material) {
        const SET: &str = "material.set";
        let to = json!({"material": m.id});
        let with = |k: &str, v: Value| {
            let mut p = to.clone();
            p[k] = v;
            p
        };
        let key = ui.scope_id().with(("material name", m.id));
        let mut text = ui
            .data(|d| d.get_temp::<String>(key))
            .unwrap_or_else(|| m.name.clone());
        let r = w::row(ui, look, &tr("Name"), |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut text)
                    .frame(w::field(look))
                    .char_limit(120)
                    .align(egui::Align2::LEFT_CENTER)
                    .desired_width(ui.available_width()),
            )
        });
        if r.has_focus() {
            ui.data_mut(|d| d.insert_temp(key, text));
        } else {
            ui.data_mut(|d| d.remove::<String>(key));
            let new = text.trim();
            if r.lost_focus() && !new.is_empty() && new != m.name {
                self.run(SET, &with("name", json!(new)));
            }
        }
        self.nodes_section(ui, look, m);
        let shares = |app: &mut App, ui: &mut Ui, says: &str, k: &str, v: f32| {
            if app.driven(ui, look, m, says, k) {
                return;
            }
            let mut f = wide(v);
            if w::row(ui, look, says, |ui| w::share(ui, look, &mut f, 0.0..=1.0)) {
                app.change(SET, with(k, json!(neat(f))));
            }
        };
        w::section(ui, look, &tr("Surface"), |ui| {
            let mut c = m.base_color.to_array();
            if !self.driven(ui, look, m, &tr("Color"), "color")
                && w::row(ui, look, &tr("Color"), |ui| {
                    w::tint(ui, look, "base color", &mut c)
                })
            {
                self.change(SET, with("baseColor", json!(c)));
            }
            shares(self, ui, &tr("Metal"), "metallic", m.metallic);
            shares(self, ui, &tr("Roughness"), "roughness", m.roughness);
            shares(self, ui, &tr("Glass"), "transmission", m.transmission);
            let n = Number::new(1.0..=3.0, 0.005, 3);
            self.number_of(ui, look, &tr("Refraction"), m.ior, &n, (SET, "ior", &to));
        });
        if m.transmission > 0.0 {
            w::section(ui, look, &tr("Inside"), |ui| {
                let mut v = m.thin;
                if w::row(ui, look, &tr("Hollow"), |ui| {
                    w::switch(ui, look, &tr("Hollow"), &mut v)
                }) {
                    self.run(SET, &with("thin", json!(v)));
                }
                if m.thin {
                    w::hint(
                        ui,
                        look,
                        &tr("Light goes straight through, as in a window or a bubble."),
                    );
                    return;
                }
                let mut c = m.depth_color.to_array();
                if w::row(ui, look, &tr("Tint"), |ui| {
                    w::tint(ui, look, "depth color", &mut c)
                }) {
                    let mut p = with("depthColor", json!(c));
                    if m.depth <= 0.0 {
                        // A tint alone would not show until its distance is set.
                        p["depth"] = json!(0.1);
                    }
                    self.change(SET, p);
                }
                let n = Number::new(0.0..=1e4, 0.005, 3).metres();
                self.number_of(ui, look, &tr("Tinted at"), m.depth, &n, (SET, "depth", &to));
                let n = Number::new(0.0..=1e4, 0.01, 2);
                self.number_of(ui, look, &tr("Smoke"), m.cloud, &n, (SET, "cloud", &to));
                if m.cloud > 0.0 {
                    let n = Number::new(-0.95..=0.95, 0.01, 2);
                    self.number_of(
                        ui,
                        look,
                        &tr("Forward"),
                        m.cloud_ahead,
                        &n,
                        (SET, "cloudAhead", &to),
                    );
                    if m.ior > 1.0 {
                        w::hint(
                            ui,
                            look,
                            &tr("For smoke or fog in the air, set Refraction to 1."),
                        );
                    }
                }
            });
        }
        w::section(ui, look, &tr("Varnish"), |ui| {
            shares(self, ui, &tr("Amount"), "coat", m.coat);
            if m.coat > 0.0 || m.nodes.surface.contains_key("coat") {
                shares(
                    self,
                    ui,
                    &tr("Roughness"),
                    "coatRoughness",
                    m.coat_roughness,
                );
            }
        });
        w::section(ui, look, &tr("Cloth"), |ui| {
            let mut c = m.sheen.to_array();
            if !self.driven(ui, look, m, &tr("Sheen"), "sheen")
                && w::row(ui, look, &tr("Sheen"), |ui| {
                    w::tint(ui, look, "sheen", &mut c)
                })
            {
                self.change(SET, with("sheen", json!(c)));
            }
            if m.sheen != glam::Vec3::ZERO || m.nodes.surface.contains_key("sheen") {
                shares(
                    self,
                    ui,
                    &tr("Roughness"),
                    "sheenRoughness",
                    m.sheen_roughness,
                );
            }
        });
        w::section(ui, look, &tr("Opacity"), |ui| {
            let names = [tr("Opaque"), tr("Cut out"), tr("See-through")];
            let on = match m.alpha_mode {
                AlphaMode::Opaque => 0,
                AlphaMode::Mask(_) => 1,
                AlphaMode::Blend => 2,
            };
            if let Some(i) = w::row(ui, look, &tr("Alpha"), |ui| {
                w::pick(ui, look, "alpha", &names, on)
            }) {
                let v = [json!("opaque"), json!({"mask": 0.5}), json!("blend")];
                self.run(SET, &with("alphaMode", v[i.min(2)].clone()));
            }
            if on > 0 {
                shares(self, ui, &tr("Opacity"), "alpha", m.alpha);
            }
            if let AlphaMode::Mask(t) = m.alpha_mode {
                let mut f = wide(t);
                if w::row(ui, look, &tr("Threshold"), |ui| {
                    w::share(ui, look, &mut f, 0.0..=1.0)
                }) {
                    self.change(SET, with("alphaMode", json!({"mask": neat(f)})));
                }
            }
            let mut v = m.double_sided;
            if w::row(ui, look, &tr("Both sides"), |ui| {
                w::switch(ui, look, &tr("Both sides"), &mut v)
            }) {
                self.run(SET, &with("doubleSided", json!(v)));
            }
        });
        w::section(ui, look, &tr("Glow"), |ui| {
            let mut c = m.emission.to_array();
            if !self.driven(ui, look, m, &tr("Color"), "emission")
                && w::row(ui, look, &tr("Color"), |ui| {
                    w::tint(ui, look, "emission", &mut c)
                })
            {
                self.change(SET, with("emission", json!(c)));
            }
            let n = Number::new(0.0..=1e5, 0.05, 2);
            self.number_of(
                ui,
                look,
                &tr("Strength"),
                m.emission_strength,
                &n,
                (SET, "emissionStrength", &to),
            );
        });
        w::section(ui, look, &tr("Pictures"), |ui| {
            let slots: [(&'static str, &str, &str, Option<Texture>); 5] = [
                ("base", "baseTexture", "Color", m.base_texture),
                (
                    "roughMetal",
                    "roughMetalTexture",
                    "Rough and metal",
                    m.rough_metal_texture,
                ),
                ("normal", "normalTexture", "Relief", m.normal_texture),
                ("emission", "emissionTexture", "Glow", m.emission_texture),
                (
                    "occlusion",
                    "occlusionTexture",
                    "Shade",
                    m.occlusion_texture,
                ),
            ];
            for (slot, field, says, t) in slots {
                self.picture(ui, look, m, slot, field, &tr(says), t);
                if slot == "normal" && t.is_some() {
                    let n = Number::new(0.0..=10.0, 0.01, 2);
                    self.number_of(
                        ui,
                        look,
                        &tr("Depth"),
                        m.normal_strength,
                        &n,
                        (SET, "normalStrength", &to),
                    );
                }
            }
            let mesh = self.session.active().and_then(|o| o.mesh());
            let bare = mesh.is_some_and(|d| !d.mesh.has_uvs());
            if bare && m.textures().next().is_some() {
                w::hint(
                    ui,
                    look,
                    &tr("The mesh has no texture map yet, so pictures do not show."),
                );
                if secondary_button(ui, look, &tr("Unwrap"), true).clicked() {
                    self.run("uv.unwrap", &json!({}));
                }
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn picture(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        m: &Material,
        slot: &'static str,
        field: &str,
        says: &str,
        t: Option<Texture>,
    ) {
        let off = json!({"material": m.id, "slot": slot, "path": false});
        let image = t.map(|t| t.image);
        self.picture_row(
            ui,
            look,
            says,
            image,
            Ask::Picture(slot),
            ("material.picture", &off),
        );
        if let Some(t) = t {
            w::row(ui, look, "", |ui| {
                let mut v = wide(t.scale.x);
                let n = Number::new(0.001..=1000.0, 0.02, 3).unit("×");
                if w::number(ui, look, &mut v, &n) {
                    let k = v as f32 / t.scale.x.abs().max(1e-6);
                    let mut new = t;
                    new.scale *= k;
                    let mut p = json!({"material": m.id});
                    p[field] = json!(new);
                    self.change("material.set", p);
                }
            });
        }
    }

    /// Shows a picture by its name, to choose another or take it off.
    pub fn picture_row(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        says: &str,
        image: Option<ImageId>,
        ask: Ask,
        off: (&'static str, &Value),
    ) {
        let name = image
            .and_then(|i| self.session.scene().image(i))
            .map(|i| i.name.clone());
        let there = image.is_some();
        w::row(ui, look, says, |ui| {
            let gap = if there { w::TALL + 6.0 } else { 0.0 };
            let (rect, r) =
                ui.allocate_exact_size(vec2(ui.available_width() - gap, w::TALL), Sense::click());
            let text = name.unwrap_or_else(|| tr("Choose…"));
            r.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{says}: {text}"))
            });
            let (rest, over) = w::fills(look);
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(w::ROUND),
                if r.hovered() { over } else { rest },
            );
            let ink = if there {
                look.palette.text_primary
            } else {
                look.palette.text_tertiary
            };
            let at = pos2(rect.left() + 9.0, rect.center().y);
            let font = egui::FontId::proportional(12.5);
            crate::outliner::cut(ui, at, rect.width() - 16.0, &text, font, color(ink));
            if r.clicked() {
                self.ask(ui.ctx(), ask);
            }
            if there && w::tool(ui, look, "close", &tr("Take off"), false, w::TALL).clicked() {
                self.run(off.0, off.1);
            }
        });
    }

    fn world_page(&mut self, ui: &mut Ui, look: &Look) {
        let now = self.session.scene().world;
        let names = [tr("One color"), tr("Sky"), tr("Picture")];
        let on = match now.kind {
            WorldKind::Flat => 0,
            WorldKind::Sky => 1,
            WorldKind::Picture => 2,
        };
        if let Some(i) = w::row(ui, look, &tr("Background"), |ui| {
            w::pick(ui, look, "world", &names, on)
        }) {
            let kind = ["flat", "sky", "picture"].get(i);
            // There is nothing to show until one is chosen.
            if i == 2 && now.picture.is_none() {
                self.ask(ui.ctx(), Ask::Sky);
            } else {
                self.run("world.set", &json!({ "kind": kind }));
            }
        }
        ui.add_space(5.0);
        if on == 2 {
            let off = json!({ "path": false });
            let off = ("world.picture", &off);
            self.picture_row(ui, look, &tr("Picture"), now.picture, Ask::Sky, off);
            ui.add_space(5.0);
            let n = Number::new(-3600.0..=3600.0, 1.0, 1).unit("°");
            self.number_of(
                ui,
                look,
                &tr("Turn"),
                now.turn,
                &n,
                ("world.set", "turn", &json!({})),
            );
            ui.add_space(5.0);
        }
        let sky = [
            ("Up", "zenith", now.zenith),
            ("Horizon", "horizon", now.horizon),
            ("Ground", "ground", now.ground),
        ];
        let flat = [("Color", "horizon", now.horizon)];
        let list = [&flat[..], &sky[..], &[]][on];
        for (says, key, c) in list {
            let mut c = c.to_array();
            if w::row(ui, look, &tr(says), |ui| w::tint(ui, look, key, &mut c)) {
                let mut p = json!({});
                p[*key] = json!(c);
                self.change("world.set", p);
            }
            ui.add_space(5.0);
        }
        let n = Number::new(0.0..=1e4, 0.01, 2);
        self.number_of(
            ui,
            look,
            &tr("Strength"),
            now.strength,
            &n,
            ("world.set", "strength", &json!({})),
        );
        ui.add_space(8.0);
        w::section(ui, look, &tr("Scene"), |ui| {
            let names = ["Millimeters", "Centimeters", "Meters", "Inches", "Feet"].map(tr);
            let units = self.session.scene().units;
            let on = Unit::ALL.iter().position(|u| *u == units).unwrap_or(2);
            if let Some(u) = w::row(ui, look, &tr("Units"), |ui| {
                w::pick(ui, look, "units", &names, on)
            })
            .and_then(|i| Unit::ALL.get(i))
            {
                self.run("scene.units", &json!({ "unit": u.sign() }));
            }
        });
    }

    fn render_page(&mut self, ui: &mut Ui, look: &Look) {
        const SET: &str = "render.set";
        let r = self.session.scene().render;
        let whole = |app: &mut App, ui: &mut Ui, says: &str, key: &str, v: u32, n: &Number| {
            let mut f = f64::from(v);
            if w::row(ui, look, says, |ui| w::number(ui, look, &mut f, n)) {
                let mut p = json!({});
                p[key] = json!(f.round() as u32);
                app.change(SET, p);
            }
        };
        w::section(ui, look, &tr("Picture"), |ui| {
            let px = Number::new(1.0..=16384.0, 1.0, 0).unit(" px");
            whole(self, ui, &tr("Width"), "width", r.width, &px);
            whole(self, ui, &tr("Height"), "height", r.height, &px);
            let sizes = [(1920, 1080), (3840, 2160), (1080, 1080), (1080, 1350)];
            let mut names = vec![tr("Usual sizes")];
            names.extend(sizes.iter().map(|(a, b)| format!("{a} × {b}")));
            let on = sizes
                .iter()
                .position(|s| *s == (r.width, r.height))
                .map_or(0, |i| i + 1);
            if let Some(i) = w::row(ui, look, "", |ui| w::pick(ui, look, "size", &names, on)) {
                if let Some((a, b)) = i.checked_sub(1).and_then(|i| sizes.get(i)) {
                    self.run(SET, &json!({"width": a, "height": b}));
                }
            }
            let mut v = r.transparent;
            if w::row(ui, look, &tr("No background"), |ui| {
                w::switch(ui, look, &tr("No background"), &mut v)
            }) {
                self.run(SET, &json!({"transparent": v}));
            }
        });
        w::section(ui, look, &tr("Quality"), |ui| {
            whole(
                self,
                ui,
                &tr("Samples"),
                "samples",
                r.samples,
                &Number::new(1.0..=65536.0, 1.0, 0),
            );
            whole(
                self,
                ui,
                &tr("Bounces"),
                "bounces",
                r.bounces,
                &Number::new(0.0..=32.0, 0.05, 0),
            );
            let mut v = r.clean;
            if w::row(ui, look, &tr("Remove noise"), |ui| {
                w::switch(ui, look, &tr("Remove noise"), &mut v)
            }) {
                self.run(SET, &json!({"clean": v}));
            }
        });
        w::section(ui, look, &tr("Color"), |ui| {
            let n = Number::new(-20.0..=20.0, 0.02, 2).unit(" EV");
            self.number_of(
                ui,
                look,
                &tr("Exposure"),
                r.exposure,
                &n,
                (SET, "exposure", &json!({})),
            );
            let names = [tr("Filmic"), tr("As it is")];
            let on = usize::from(r.tone == ToneMap::Standard);
            if let Some(i) = w::row(ui, look, &tr("Tone"), |ui| {
                w::pick(ui, look, "tone", &names, on)
            }) {
                self.run(
                    SET,
                    &json!({"tone": if i == 0 { "filmic" } else { "standard" }}),
                );
            }
        });
        if secondary_button(ui, look, &tr("Render image"), true)
            .on_hover_text(menu::named("render.image"))
            .clicked()
        {
            self.start("render.image");
        }
    }
}

/// A letter that is on or off.
fn letter(ui: &mut Ui, look: &Look, says: &str, on: bool) -> egui::Response {
    let p = &look.palette;
    let (rect, r) = ui.allocate_exact_size(vec2(30.0, w::TALL), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, says));
    let (rest, over) = w::fills(look);
    let (fill, ink) = match (on, r.hovered()) {
        (true, _) => (color(p.accent_default), color(p.text_on_accent)),
        (_, true) => (over, color(p.text_primary)),
        _ => (rest, color(p.text_secondary)),
    };
    let rect: Rect = rect;
    ui.painter()
        .rect_filled(rect, CornerRadius::same(w::ROUND), fill);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        says,
        theme::medium(12.5),
        ink,
    );
    r
}
