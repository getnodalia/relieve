// SPDX-License-Identifier: MIT OR Apache-2.0
//! What there is in the scene, as a tree.

use crate::app::App;
use crate::i18n::tr;
use crate::theme;
use crate::view::icon_of;
use crate::widgets::{self as w, icon};
use egui::{pos2, vec2, Align2, CornerRadius, Key, Rect, Sense, Ui};
use nodalia_theme::creator::Look;
use nodalia_theme::for_egui::color;
use relieve_engine::Mode;
use relieve_scene::ObjectId;
use serde_json::json;
use std::collections::{HashMap, HashSet};

const ROW: f32 = 26.0;

/// A name being changed.
#[derive(Clone, Debug)]
pub struct Renaming {
    pub id: ObjectId,
    pub text: String,
    pub fresh: bool,
}

impl App {
    /// Each object that shows in the tree with how deep it is and whether others hang from it.
    fn tree(&self) -> Vec<(ObjectId, usize, bool)> {
        let scene = self.session.scene();
        let mut kids: HashMap<Option<ObjectId>, Vec<ObjectId>> = HashMap::new();
        for o in &scene.objects {
            kids.entry(o.parent).or_default().push(o.id);
        }
        let find = self.find.trim().to_lowercase();
        if !find.is_empty() {
            let hit = scene
                .objects
                .iter()
                .filter(|o| o.name.to_lowercase().contains(&find));
            return hit.map(|o| (o.id, 0, false)).collect();
        }
        let mut out = Vec::new();
        let mut todo: Vec<(ObjectId, usize)> = Vec::new();
        let roots = kids.get(&None).into_iter().flatten().rev();
        todo.extend(roots.map(|i| (*i, 0)));
        while let Some((id, deep)) = todo.pop() {
            let below = kids.get(&Some(id));
            out.push((id, deep, below.is_some()));
            if !self.folded.contains(&id) && deep < 200 {
                todo.extend(below.into_iter().flatten().rev().map(|i| (*i, deep + 1)));
            }
        }
        out
    }

    pub fn outliner(&mut self, ui: &mut Ui, look: &Look) {
        let p = look.palette;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let wide = ui.available_width() - w::TALL - 4.0;
            let field = egui::TextEdit::singleline(&mut self.find)
                .hint_text(tr("Search the scene"))
                .desired_width(wide)
                .align(egui::Align2::LEFT_CENTER)
                .min_size(vec2(0.0, w::TALL))
                .frame(w::field(look));
            ui.add(field);
            let add = w::tool(ui, look, "plus", &tr("Add"), false, w::TALL);
            egui::Popup::menu(&add).show(|ui| self.add_menu(ui, look));
        });
        ui.add_space(6.0);
        let rows = self.tree();
        let selected: HashSet<ObjectId> = self.session.selected().iter().copied().collect();
        let active = self.session.active().map(|o| o.id);
        let editing = matches!(self.session.mode(), Mode::Edit(_));
        let mut act: Vec<(&'static str, serde_json::Value)> = Vec::new();
        let order: Vec<ObjectId> = rows.iter().map(|r| r.0).collect();
        ui.spacing_mut().item_spacing.y = 0.0;
        let area = egui::ScrollArea::vertical().auto_shrink([false, false]);
        area.show_rows(ui, ROW, rows.len(), |ui, range| {
            for (id, deep, kids) in rows.get(range).unwrap_or_default() {
                let (id, kids) = (*id, *kids);
                let Some(o) = self.session.scene().object(id) else {
                    continue;
                };
                let (name, visible, kind) = (o.name.clone(), o.visible, icon_of(&o.kind));
                let shown = self.session.scene().is_shown(id);
                let camera = self.session.scene().camera == Some(id);
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                let r = ui.interact(
                    rect,
                    ui.scope_id().with(("object", id)),
                    Sense::click_and_drag(),
                );
                let on = selected.contains(&id);
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::TreeItem, true, on, &name));
                let body = rect.shrink2(vec2(0.0, 1.0));
                let fill = if on {
                    Some(color(p.accent_subtle))
                } else if r.hovered() {
                    Some(color(p.control_bg_hover))
                } else {
                    None
                };
                if let Some(f) = fill {
                    ui.painter().rect_filled(body, CornerRadius::same(7), f);
                }
                let mut x = rect.left() + 6.0 + *deep as f32 * 14.0;
                if kids {
                    let q = Rect::from_center_size(pos2(x + 5.0, rect.center().y), vec2(16.0, ROW));
                    let t = ui.interact(q, ui.scope_id().with(("fold", id)), Sense::click());
                    let shut = self.folded.contains(&id);
                    t.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::Button, true, !shut, tr("Unfold"))
                    });
                    let mark = if shut {
                        "chevron-right"
                    } else {
                        "chevron-down"
                    };
                    let q = Rect::from_center_size(q.center(), vec2(10.0, 10.0));
                    icon(ui, q, mark, color(p.text_tertiary));
                    if t.clicked() && !self.folded.remove(&id) {
                        self.folded.insert(id);
                    }
                }
                x += 14.0;
                let ink = if !shown {
                    color(p.text_disabled)
                } else if active == Some(id) {
                    color(p.accent_text)
                } else {
                    color(p.text_primary)
                };
                let q = Rect::from_center_size(pos2(x + 8.0, rect.center().y), vec2(15.0, 15.0));
                let soft = if on { ink } else { color(p.text_secondary) };
                icon(ui, q, kind, if shown { soft } else { ink });
                x += 22.0;
                let end = rect.right() - 28.0 - if camera { 18.0 } else { 0.0 };
                let room = Rect::from_min_max(pos2(x, rect.top()), pos2(end, rect.bottom()));
                if self.renaming.as_ref().is_some_and(|n| n.id == id) {
                    if let Some(new) = self.rename_field(ui, look, room) {
                        act.push(("object.set", json!({"object": id, "name": new})));
                    }
                } else {
                    let mut job = egui::text::LayoutJob::simple_singleline(
                        name,
                        if active == Some(id) {
                            theme::medium(13.0)
                        } else {
                            egui::FontId::proportional(13.0)
                        },
                        ink,
                    );
                    job.wrap = egui::text::TextWrapping::truncate_at_width(room.width());
                    let g = ui.painter().layout_job(job);
                    let y = rect.center().y - g.size().y / 2.0;
                    ui.painter().galley(pos2(x, y), g, ink);
                }
                if camera {
                    let q = Rect::from_center_size(
                        pos2(rect.right() - 36.0, rect.center().y),
                        vec2(13.0, 13.0),
                    );
                    icon(ui, q, "check", color(p.accent_default));
                }
                // The eye shows when it says something: under the pointer or when it is shut.
                let eye = Rect::from_center_size(
                    pos2(rect.right() - 15.0, rect.center().y),
                    vec2(22.0, ROW),
                );
                let e = ui.interact(eye, ui.scope_id().with(("eye", id)), Sense::click());
                let says = if visible { tr("Hide") } else { tr("Show") };
                e.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, true, visible, &says)
                });
                if !visible || r.hovered() || e.hovered() {
                    let q = Rect::from_center_size(eye.center(), vec2(15.0, 15.0));
                    let name = if visible { "preview" } else { "eye-off" };
                    icon(ui, q, name, color(p.text_tertiary));
                }
                if e.clicked() {
                    act.push(("object.set", json!({"object": id, "visible": !visible})));
                }
                // One object hung from another by dropping it there.
                r.dnd_set_drag_payload(id);
                if let Some(from) = r.dnd_release_payload::<ObjectId>() {
                    if *from != id && !editing {
                        act.push(("select.objects", json!({"objects": [*from]})));
                        act.push(("object.parent", json!({"to": id})));
                    }
                } else if r.dnd_hover_payload::<ObjectId>().is_some_and(|f| *f != id) {
                    ui.painter().rect_stroke(
                        body,
                        CornerRadius::same(7),
                        egui::Stroke::new(1.5, color(p.accent_default)),
                        egui::StrokeKind::Inside,
                    );
                }
                if r.double_clicked() {
                    self.renaming = self.session.scene().object(id).map(|o| Renaming {
                        id,
                        text: o.name.clone(),
                        fresh: true,
                    });
                } else if r.clicked() {
                    if editing {
                        act.push(("mode.toggle", json!({"edit": false})));
                    }
                    let mods = ui.input(|i| i.modifiers);
                    let list = if let (true, Some(a)) = (mods.shift, active) {
                        let at = |i: ObjectId| order.iter().position(|o| *o == i);
                        match (at(a), at(id)) {
                            // The one that was active stays so, at the end.
                            (Some(a), Some(b)) if a <= b => {
                                order[a..=b].iter().rev().copied().collect()
                            }
                            (Some(a), Some(b)) => order[b..=a].to_vec(),
                            _ => vec![id],
                        }
                    } else {
                        vec![id]
                    };
                    act.push((
                        "select.objects",
                        json!({"objects": list, "add": mods.command, "toggle": mods.command}),
                    ));
                }
                if r.secondary_clicked() && !on {
                    act.push(("select.objects", json!({"objects": [id]})));
                }
                r.context_menu(|ui| self.object_menu(ui, look));
            }
            if rows.is_empty() {
                let text = if self.find.trim().is_empty() {
                    tr("The scene is empty")
                } else {
                    tr("Nothing with that name")
                };
                w::hint(ui, look, &text);
            }
        });
        for (id, v) in act {
            self.run(id, &v);
        }
    }

    fn rename_field(&mut self, ui: &mut Ui, look: &Look, room: Rect) -> Option<String> {
        let n = self.renaming.as_mut()?;
        let edit = egui::TextEdit::singleline(&mut n.text)
            .frame(
                w::field(look)
                    .inner_margin(egui::Margin::symmetric(5, 2))
                    .fill(color(look.palette.surface_window)),
            )
            .char_limit(120);
        let r = ui.put(room.shrink2(vec2(0.0, 2.0)), edit);
        if std::mem::take(&mut n.fresh) {
            r.request_focus();
            return None;
        }
        if !r.lost_focus() {
            return None;
        }
        let n = self.renaming.take()?;
        let kept = !ui.input(|i| i.key_pressed(Key::Escape));
        let new = n.text.trim().to_owned();
        (kept && !new.is_empty()).then_some(new)
    }

    /// What can be added, for popups.
    pub fn add_menu(&mut self, ui: &mut Ui, look: &Look) {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.set_min_width(200.0);
        for it in crate::menu::items("Add") {
            if it.apart {
                w::menu_line(ui, look);
            }
            if w::menu_row(ui, look, it.icon, &it.label, "").clicked() {
                self.start(it.id);
                ui.close();
            }
        }
    }

    /// What can be done to the selection.
    pub fn object_menu(&mut self, ui: &mut Ui, look: &Look) {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.set_min_width(230.0);
        let groups: [&[&'static str]; 5] = [
            &["object.duplicate", "object.join", "object.hide"],
            &["ui.unite", "ui.subtract", "ui.intersect"],
            &["object.shade", "ui.shadeFlat", "transform.origin"],
            &["object.parent", "camera.active"],
            &["object.delete"],
        ];
        for (i, g) in groups.into_iter().enumerate() {
            if i > 0 {
                w::menu_line(ui, look);
            }
            for id in g {
                self.menu_command(ui, look, id);
            }
        }
    }

    /// A row that does something, dimmed while it cannot.
    pub fn menu_command(&mut self, ui: &mut Ui, look: &Look, id: &'static str) {
        let (label, keys) = crate::menu::label_of(id);
        let live = self.can(id);
        ui.add_enabled_ui(live, |ui| {
            let keys = if keys.is_empty() {
                String::new()
            } else {
                crate::menu::written(keys)
            };
            if w::menu_row(ui, look, "", &label, &keys).clicked() {
                self.start(id);
                ui.close();
            }
        });
    }
}

/// A line of text at the left of its row, cut where the room ends.
pub fn cut(ui: &Ui, at: egui::Pos2, wide: f32, text: &str, font: egui::FontId, ink: egui::Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(wide);
    let g = ui.painter().layout_job(job);
    let r = Align2::LEFT_CENTER.anchor_size(at, g.size());
    ui.painter().galley(r.min, g, ink);
}
