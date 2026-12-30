// SPDX-License-Identifier: MIT OR Apache-2.0
//! The small pieces panels are made of.

use crate::theme::{medium, strong};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Frame, Id, Margin, Popup, Rect, Response, Role,
    Sense, Ui, WidgetInfo,
};
use nodalia_theme::creator::Look;
use nodalia_theme::for_egui::color;
use nodalia_theme::icons;
use relieve_scene::Unit;
use std::ops::RangeInclusive;

/// The corner of fields and rows.
pub const ROUND: u8 = 8;
/// The height of fields.
pub const TALL: f32 = 26.0;
/// How wide the names of properties are.
const NAMES: f32 = 104.0;

pub fn icon(ui: &Ui, rect: Rect, name: &str, ink: Color32) {
    let found = icons::get(name);
    debug_assert!(found.is_some(), "there is no icon “{name}”");
    if let Some(i) = found {
        icons::paint(ui.painter(), rect, i, icons::Style::bold(ink));
    }
}

/// The colour of a field at rest and under the pointer.
pub fn fills(look: &Look) -> (Color32, Color32) {
    let [a, b, _] = nodalia_theme::for_egui::control_fills(&look.palette);
    (color(a), color(b))
}

fn ring(ui: &Ui, look: &Look, rect: Rect, r: &Response) {
    if r.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.5),
            CornerRadius::same(ROUND + 2),
            egui::Stroke::new(2.0, color(look.palette.border_focus)),
            egui::StrokeKind::Outside,
        );
    }
}

/// A square button with an icon. Its name shows on hover, as nothing else says it.
pub fn tool(ui: &mut Ui, look: &Look, name: &str, says: &str, on: bool, size: f32) -> Response {
    let p = &look.palette;
    let (rect, r) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let live = ui.is_enabled();
    r.widget_info(|| WidgetInfo::selected(Role::Button, live, on, says));
    let (fill, ink) = if on {
        (color(p.accent_subtle), color(p.accent_text))
    } else if r.hovered() {
        (fills(look).1, color(p.text_primary))
    } else {
        (Color32::TRANSPARENT, color(p.text_secondary))
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(ROUND), fill);
    ring(ui, look, rect, &r);
    let side = (size * 0.6).round();
    icon(
        ui,
        Rect::from_center_size(rect.center(), vec2(side, side)),
        name,
        ink,
    );
    r.on_hover_text(says)
}

/// A few choices side by side, of which one holds: the icon and the name of each. With no icon
/// the name is written.
pub fn choices(ui: &mut Ui, look: &Look, of: &[(&str, &str)], on: usize) -> Option<usize> {
    let p = &look.palette;
    let widths: Vec<f32> = of
        .iter()
        .map(|(icon, name)| {
            if icon.is_empty() {
                let g =
                    ui.painter()
                        .layout_no_wrap((*name).to_owned(), medium(12.5), Color32::WHITE);
                g.size().x + 20.0
            } else {
                30.0
            }
        })
        .collect();
    let all = vec2(widths.iter().sum::<f32>() + 4.0, TALL);
    let (rect, _) = ui.allocate_exact_size(all, Sense::hover());
    let id = ui.next_auto_id();
    ui.skip_ahead_auto_ids(1);
    ui.painter()
        .rect_filled(rect, CornerRadius::same(ROUND), fills(look).0);
    let mut x = rect.left() + 2.0;
    let mut picked = None;
    for (i, ((name, says), w)) in of.iter().zip(widths).enumerate() {
        let cell = Rect::from_min_size(pos2(x, rect.top() + 2.0), vec2(w, TALL - 4.0));
        x += w;
        let mut r = ui.interact(cell, id.with(i), Sense::click());
        r.widget_info(|| WidgetInfo::selected(Role::Button, true, i == on, *says));
        let ink = if i == on {
            ui.painter()
                .rect_filled(cell, CornerRadius::same(ROUND - 2), color(p.accent_default));
            color(p.text_on_accent)
        } else if r.hovered() {
            color(p.text_primary)
        } else {
            color(p.text_secondary)
        };
        ring(ui, look, cell, &r);
        if name.is_empty() {
            ui.painter().text(
                cell.center(),
                Align2::CENTER_CENTER,
                says,
                medium(12.5),
                ink,
            );
        } else {
            icon(
                ui,
                Rect::from_center_size(cell.center(), vec2(16.0, 16.0)),
                name,
                ink,
            );
            r = r.on_hover_text(*says);
        }
        if r.clicked() {
            picked = Some(i);
        }
    }
    picked.filter(|i| *i != on)
}

/// A row of a menu: an icon if it has one, the name, and the keys.
pub fn menu_row(ui: &mut Ui, look: &Look, name: &str, says: &str, keys: &str) -> Response {
    let p = &look.palette;
    let wide = ui.available_width().max(210.0);
    let (rect, r) = ui.allocate_exact_size(vec2(wide, 28.0), Sense::click());
    let live = ui.is_enabled();
    r.widget_info(|| WidgetInfo::labeled(Role::Button, live, says));
    if live && (r.hovered() || r.has_focus()) {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(ROUND), color(p.control_bg_hover));
    }
    let ink = |c| {
        if live {
            color(c)
        } else {
            color(p.text_disabled)
        }
    };
    let mut x = rect.left() + 10.0;
    if !name.is_empty() {
        let at = Rect::from_center_size(pos2(x + 8.0, rect.center().y), vec2(16.0, 16.0));
        icon(ui, at, name, ink(p.text_secondary));
        x += 26.0;
    }
    ui.painter().text(
        pos2(x, rect.center().y),
        Align2::LEFT_CENTER,
        says,
        medium(13.0),
        ink(p.text_primary),
    );
    if !keys.is_empty() {
        ui.painter().text(
            pos2(rect.right() - 10.0, rect.center().y),
            Align2::RIGHT_CENTER,
            keys,
            egui::FontId::proportional(12.0),
            ink(p.text_tertiary),
        );
    }
    r
}

/// Makes a menu as wide as its longest label asks for, with room for keys if `keys`.
pub fn menu_wide<'a>(ui: &mut Ui, labels: impl IntoIterator<Item = &'a str>, keys: bool) {
    let long = labels
        .into_iter()
        .map(|t| {
            let g = ui
                .painter()
                .layout_no_wrap(t.to_owned(), medium(13.0), Color32::WHITE);
            g.size().x
        })
        .fold(0.0, f32::max);
    let more = if keys { 110.0 } else { 20.0 };
    ui.set_width((long + 36.0 + more).clamp(210.0, 420.0));
}

/// The line between groups of a menu.
pub fn menu_line(ui: &mut Ui, look: &Look) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    ui.painter().hline(
        rect.x_range().shrink(6.0),
        rect.center().y,
        egui::Stroke::new(1.0, color(look.palette.border_subtle)),
    );
}

/// One of many: the chosen one on a field that opens the list.
pub fn pick(ui: &mut Ui, look: &Look, id: &str, of: &[String], on: usize) -> Option<usize> {
    let p = &look.palette;
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), TALL), Sense::click());
    let says = of.get(on).cloned().unwrap_or_default();
    r.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, says.clone()));
    let popup = Id::unique(("relieve pick", id));
    let open = Popup::is_id_open(ui.ctx(), popup);
    let (rest, over) = fills(look);
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(ROUND),
        if open || r.hovered() { over } else { rest },
    );
    ring(ui, look, rect, &r);
    let text = ui
        .painter()
        .with_clip_rect(rect.with_max_x(rect.right() - 24.0));
    text.text(
        pos2(rect.left() + 9.0, rect.center().y),
        Align2::LEFT_CENTER,
        says,
        egui::FontId::proportional(12.5),
        color(p.text_primary),
    );
    icon(
        ui,
        Rect::from_center_size(pos2(rect.right() - 13.0, rect.center().y), vec2(12.0, 12.0)),
        "chevron-down",
        color(p.text_secondary),
    );
    let mut picked = None;
    Popup::menu(&r).id(popup).show(|ui| {
        ui.set_width(rect.width().max(222.0) - 12.0);
        ui.spacing_mut().item_spacing.y = 1.0;
        egui::ScrollArea::vertical()
            .max_height(320.0)
            .show(ui, |ui| {
                for (i, name) in of.iter().enumerate() {
                    let mark = if i == on { "check" } else { "" };
                    if menu_row(ui, look, mark, name, "").clicked() {
                        picked = Some(i);
                        ui.close();
                    }
                }
            });
    });
    picked.filter(|i| *i != on)
}

/// How a number is shown and changed.
#[derive(Clone, Debug)]
pub struct Number {
    pub unit: &'static str,
    pub range: RangeInclusive<f64>,
    pub speed: f64,
    pub decimals: usize,
    /// It is in metres, and shown in the unit of the scene.
    length: bool,
    /// A letter before it, in its colour.
    pub mark: Option<(&'static str, Color32)>,
}

impl Number {
    pub fn new(range: RangeInclusive<f64>, speed: f64, decimals: usize) -> Number {
        Number {
            unit: "",
            range,
            speed,
            decimals,
            length: false,
            mark: None,
        }
    }

    pub fn length() -> Number {
        Number::new(-1e6..=1e6, 0.01, 3).metres()
    }

    /// Makes it a length.
    pub fn metres(mut self) -> Number {
        self.length = true;
        self
    }

    pub fn degrees() -> Number {
        Number::new(-36000.0..=36000.0, 0.5, 1).unit("°")
    }

    pub fn unit(mut self, unit: &'static str) -> Number {
        self.unit = unit;
        self
    }

    pub fn mark(mut self, m: &'static str, c: Color32) -> Number {
        self.mark = Some((m, c));
        self
    }
}

/// A number that can be dragged or typed, as wide as there is room. True when it changed.
pub fn number(ui: &mut Ui, look: &Look, v: &mut f64, how: &Number) -> bool {
    let (rest, over) = fills(look);
    let wide = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(wide, TALL), Sense::hover());
    let hot = ui.rect_contains_pointer(rect);
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(ROUND),
        if hot { over } else { rest },
    );
    let mut inner = rect;
    if let Some((m, c)) = how.mark {
        ui.painter().text(
            pos2(rect.left() + 9.0, rect.center().y),
            Align2::LEFT_CENTER,
            m,
            strong(11.5),
            c,
        );
        inner = inner.with_min_x(rect.left() + 22.0);
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(
        egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
    ));
    child.spacing_mut().interact_size.y = TALL;
    let all = &mut child.visuals_mut().widgets;
    for w in [&mut all.inactive, &mut all.hovered, &mut all.active] {
        w.weak_bg_fill = Color32::TRANSPARENT;
        w.bg_fill = Color32::TRANSPARENT;
        w.bg_stroke = egui::Stroke::NONE;
    }
    // No −0, which turns out of a rotation read back.
    if v.abs() < 1e-6 {
        *v = 0.0;
    }
    if how.length {
        let unit = shown_unit(child.ctx());
        let k = unit.metres();
        let was = *v / k;
        let mut now = was;
        // A centimetre for each point would be coarse for what is made in millimetres.
        let speed = how.speed
            * match unit {
                Unit::Millimetres => 100.0,
                Unit::Centimetres => 10.0,
                Unit::Metres => 1.0,
                Unit::Inches => 5.0,
                Unit::Feet => 2.0,
            };
        child.add_sized(
            inner.size(),
            egui::DragValue::new(&mut now)
                .speed(speed)
                .range(how.range.start() / k..=how.range.end() / k)
                .max_decimals(unit.decimals())
                .suffix(format!(" {}", unit.sign()))
                .custom_parser(move |t| unit.read(t).map(|m| m / k))
                .update_while_editing(false),
        );
        if now != was {
            *v = now * k;
        }
        return now != was;
    }
    let was = *v;
    child.add_sized(
        inner.size(),
        egui::DragValue::new(v)
            .speed(how.speed)
            .range(how.range.clone())
            .max_decimals(how.decimals)
            .suffix(how.unit)
            .update_while_editing(false),
    );
    *v != was
}

fn unit_key() -> Id {
    Id::unique("relieve unit")
}

/// The unit lengths are shown in.
pub fn shown_unit(ctx: &egui::Context) -> Unit {
    ctx.data(|d| d.get_temp(unit_key())).unwrap_or_default()
}

/// Shows lengths in this unit from now on.
pub fn show_in(ctx: &egui::Context, unit: Unit) {
    ctx.data_mut(|d| d.insert_temp(unit_key(), unit));
}

/// The text of something that is only read, where a control would be.
pub fn reading(ui: &mut Ui, look: &Look, text: &str, mark: Option<(&str, Color32)>) {
    let size = vec2(ui.available_width(), 20.0);
    let (rect, r) = ui.allocate_exact_size(size, Sense::hover());
    r.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    let mut at = pos2(rect.left(), rect.center().y);
    if let Some((m, c)) = mark {
        ui.painter()
            .text(at, Align2::LEFT_CENTER, m, strong(11.5), c);
        at.x += 16.0;
    }
    ui.painter().text(
        at,
        Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(12.5),
        color(look.palette.text_primary),
    );
}

/// A share from 0 to 1: a bar to drag and its number.
pub fn share(ui: &mut Ui, look: &Look, v: &mut f64, range: RangeInclusive<f64>) -> bool {
    let was = *v;
    let all = ui.available_width();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add(
            nodalia_theme::slider::Slider::new(v, range.clone())
                .show_value(false)
                .width(all - 60.0)
                .height(20.0),
        );
        let mut how = Number::new(range, 0.005, 3);
        how.unit = "";
        ui.allocate_ui(vec2(54.0, TALL), |ui| number(ui, look, v, &how));
    });
    *v != was
}

/// On or off.
pub fn switch(ui: &mut Ui, look: &Look, says: &str, on: &mut bool) -> bool {
    let p = &look.palette;
    let (rect, r) = ui.allocate_exact_size(vec2(36.0, TALL), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, *on, says));
    let bar = Rect::from_center_size(rect.center(), vec2(34.0, 20.0));
    let t = ui.ctx().animate_bool(r.id, *on);
    let off = fills(look).1;
    ui.painter().rect_filled(
        bar,
        CornerRadius::same(10),
        off.lerp_to_gamma(color(p.accent_default), t),
    );
    ring(ui, look, bar, &r);
    ui.painter().circle_filled(
        pos2(bar.left() + 10.0 + 14.0 * t, bar.center().y),
        7.5,
        Color32::WHITE,
    );
    if r.clicked() {
        *on = !*on;
    }
    r.clicked()
}

/// A colour in light, not in screen values. True when it changed.
pub fn tint(ui: &mut Ui, look: &Look, id: &str, rgb: &mut [f32; 3]) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), TALL), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::ColorWell, true, id));
    let top = rgb.iter().fold(1.0f32, |a, b| a.max(*b));
    let show = egui::Rgba::from_rgb(rgb[0] / top, rgb[1] / top, rgb[2] / top);
    // On a field of its own, or white would be lost on a white panel.
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(ROUND), fills(look).0);
    p.rect_filled(rect.shrink(3.0), CornerRadius::same(ROUND - 3), show);
    ring(ui, look, rect, &r);
    let popup = Id::unique(("relieve tint", id));
    let key = popup.with("hsva");
    let mut changed = false;
    Popup::menu(&r)
        .id(popup)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(210.0);
            // Grey has no hue of its own, so what was chosen is kept while this is open.
            let kept = ui.data(|d| d.get_temp::<egui::ecolor::Hsva>(key));
            let near = |h: &egui::ecolor::Hsva| {
                let c = h.to_rgb();
                (0..3).all(|i| (c[i] - rgb[i]).abs() < 2e-3)
            };
            let mut hsva = kept
                .filter(near)
                .unwrap_or_else(|| egui::ecolor::Hsva::from_rgb(*rgb));
            ui.spacing_mut().slider_width = 200.0;
            if egui::color_picker::color_picker_hsva_2d(
                ui,
                &mut hsva,
                egui::color_picker::Alpha::Opaque,
            ) {
                *rgb = hsva.to_rgb();
                changed = true;
            }
            ui.data_mut(|d| d.insert_temp(key, hsva));
        });
    changed
}

/// A name at the left and its control at the right.
pub fn row<R>(ui: &mut Ui, look: &Look, name: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (rect, _) = ui.allocate_exact_size(vec2(NAMES, TALL), Sense::hover());
        let text = ui.painter().layout(
            name.to_owned(),
            egui::FontId::proportional(12.5),
            color(look.palette.text_secondary),
            NAMES,
        );
        ui.painter().galley(
            pos2(rect.left(), rect.center().y - text.size().y / 2.0),
            text,
            Color32::PLACEHOLDER,
        );
        add(ui)
    })
    .inner
}

/// A named group that folds.
pub fn section(ui: &mut Ui, look: &Look, name: &str, add: impl FnOnce(&mut Ui)) {
    let p = &look.palette;
    let id = Id::unique(("relieve section", name));
    let mut open = ui.data_mut(|d| *d.get_persisted_mut_or(id, true));
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, open, name));
    let mark = if open {
        "chevron-down"
    } else {
        "chevron-right"
    };
    let at = Rect::from_center_size(pos2(rect.left() + 6.0, rect.center().y), vec2(11.0, 11.0));
    icon(ui, at, mark, color(p.text_tertiary));
    ui.painter().text(
        pos2(rect.left() + 18.0, rect.center().y),
        Align2::LEFT_CENTER,
        name,
        strong(13.0),
        color(p.text_primary),
    );
    if r.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_persisted(id, open));
    }
    if open {
        ui.spacing_mut().item_spacing.y = 5.0;
        add(ui);
        ui.add_space(8.0);
    }
}

/// A field for text.
pub fn field(look: &Look) -> Frame {
    Frame::NONE
        .fill(fills(look).0)
        .corner_radius(CornerRadius::same(ROUND))
        .inner_margin(Margin::symmetric(8, 5))
}

/// A quiet line, for where there is nothing to show.
pub fn hint(ui: &mut Ui, look: &Look, text: &str) {
    ui.add_space(4.0);
    ui.label(egui::RichText::new(text).color(color(look.palette.text_secondary)));
    ui.add_space(4.0);
}

/// Scrolls what is given, with the bar in the margin of the island and not over the contents.
pub fn scroll(ui: &mut Ui, id: impl egui::AsIdSalt, add: impl FnOnce(&mut Ui)) {
    let wide = ui.available_width();
    let rect = ui.available_rect_before_wrap();
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.with_max_x(rect.right() + 8.0))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    egui::ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            ui.set_max_width(wide);
            add(ui);
        });
}
