// SPDX-License-Identifier: MIT OR Apache-2.0
//! Measuring: the ruler of the 3D view and what the panel says about the selection.

use crate::app::{App, Tool};
use crate::i18n::tr;
use crate::theme;
use crate::view::{at, pill, to};
use crate::widgets as w;
use egui::{vec2, Color32, CornerRadius, Pos2, Rect, Stroke, StrokeKind, Ui};
use glam::Vec3;
use nodalia_theme::creator::Look;
use nodalia_theme::for_egui::color;
use relieve_engine::{between, Amount, Mode, Reading};
use relieve_mesh::Selection;
use relieve_scene::{ObjectId, Unit};
use relieve_viewport::{spot_at, Snap, Spot, View};

/// The ruler in the view.
#[derive(Default)]
pub struct Ruler {
    /// Up to three points: a distance, or an angle at the second.
    pub points: Vec<Spot>,
    /// Where the pointer would put the next one.
    next: Option<Spot>,
}

impl Ruler {
    /// Puts a point; after three it starts again.
    fn put(&mut self, s: Spot) {
        if self.points.len() > 2 {
            self.points.clear();
        }
        self.points.push(s);
    }

    /// The points, and the one on its way when there is only one.
    fn path(&self) -> Vec<Vec3> {
        let next = self.next.filter(|_| self.points.len() == 1);
        self.points.iter().chain(&next).map(|s| s.at).collect()
    }
}

/// What the panel said, and about what.
pub struct Said {
    of: (u64, Mode, Vec<ObjectId>, Selection),
    list: Vec<Reading>,
}

/// An amount in a unit; those along the axes one by one.
pub fn text(a: Amount, unit: Unit) -> String {
    match a {
        Amount::Length(v) => unit.length(v),
        Amount::Area(v) => unit.area(v),
        Amount::Volume(v) => unit.volume(v),
        Amount::Angle(v) => format!("{v:.2}°"),
        Amount::Along(v) => {
            let n = v.to_array().map(|v| unit.number(v));
            format!("X {}   Y {}   Z {} {}", n[0], n[1], n[2], unit.sign())
        }
    }
}

/// From `a` to `b` around `mid`, near it.
fn arc(a: Vec3, mid: Vec3, b: Vec3) -> Vec<Vec3> {
    let (u, v) = (a - mid, b - mid);
    let r = u.length().min(v.length()) * 0.3;
    let (u, v) = (u.normalize_or_zero(), v.normalize_or_zero());
    let side = (v - u * u.dot(v)).normalize_or_zero();
    let full = u.angle_between(v);
    if side == Vec3::ZERO || !full.is_finite() {
        return Vec::new();
    }
    (0..=24)
        .map(|i| {
            let (s, c) = (full * i as f32 / 24.0).sin_cos();
            mid + (u * c + side * s) * r
        })
        .collect()
}

impl App {
    /// The pointer with the ruler in the hand.
    pub fn rule(&mut self, ui: &Ui, view: &View, r: &egui::Response) {
        let rect = r.rect;
        let spot =
            |app: &mut App, q: Pos2| spot_at(app.session.scene(), &mut app.ev, view, at(q, rect));
        self.view.ruler.next = r.hover_pos().and_then(|q| spot(self, q));
        if r.drag_started_by(egui::PointerButton::Primary) {
            // From press to release is a distance.
            self.view.ruler.points.clear();
            let from = ui.input(|i| i.pointer.press_origin());
            if let Some(s) = from.and_then(|q| spot(self, q)) {
                self.view.ruler.put(s);
            }
        }
        let done = r.clicked() || r.drag_stopped_by(egui::PointerButton::Primary);
        if let Some(s) = self.view.ruler.next.filter(|_| done) {
            self.view.ruler.put(s);
        }
    }

    /// What the ruler says, in words.
    pub fn ruler_says(&self, unit: Unit) -> Option<String> {
        if self.brush.open || self.tool != Tool::Measure {
            return None;
        }
        let list = between(&self.view.ruler.path());
        if list.is_empty() {
            return Some(tr("Point at two places to measure, or three for an angle"));
        }
        let all: Vec<String> = list
            .iter()
            .map(|r| match r.amount {
                Amount::Along(_) => text(r.amount, unit),
                _ => format!("{}: {}", tr(r.label), text(r.amount, unit)),
            })
            .collect();
        Some(all.join("     "))
    }

    pub fn draw_ruler(&self, ui: &Ui, look: &Look, rect: Rect, view: &View) {
        if self.brush.open || self.tool != Tool::Measure {
            return;
        }
        let p = look.palette;
        let paint = ui.painter().with_clip_rect(rect);
        let unit = self.session.scene().units;
        let on = |v: Vec3| view.project(v).map(|q| to(q.0, rect));
        let ink = color(p.accent_default);
        // A rim, to be seen over anything.
        let rim = color(p.surface_raised);
        let line = |a: Pos2, b: Pos2| {
            paint.line_segment([a, b], Stroke::new(4.0, rim));
            paint.line_segment([a, b], Stroke::new(2.0, ink));
        };
        let path = self.view.ruler.path();
        for s in path.windows(2) {
            if let (Some(a), Some(b)) = (on(s[0]), on(s[1])) {
                line(a, b);
            }
        }
        if let [a, b, c] = path[..] {
            let round: Vec<Pos2> = arc(a, b, c).into_iter().filter_map(on).collect();
            for s in round.windows(2) {
                line(s[0], s[1]);
            }
        }
        let mark = |s: &Spot| {
            let Some(q) = on(s.at) else { return };
            // The shape says what it holds on to.
            match s.snap {
                Snap::Corner | Snap::Middle => {
                    let side = if s.snap == Snap::Corner { 9.0 } else { 7.0 };
                    let r = Rect::from_center_size(q, vec2(side, side));
                    let round = CornerRadius::same(if s.snap == Snap::Corner { 1 } else { 3 });
                    paint.rect(r, round, ink, Stroke::new(1.5, rim), StrokeKind::Outside);
                }
                _ => {
                    paint.circle_filled(q, 5.0, rim);
                    paint.circle_filled(q, 3.5, ink);
                }
            }
        };
        self.view.ruler.points.iter().for_each(&mark);
        if let Some(s) = &self.view.ruler.next {
            mark(s);
        }
        // The names of the lengths, where they do not cover their ends.
        for s in path.windows(2) {
            if let (Some(a), Some(b)) = (on(s[0]), on(s[1])) {
                if a.distance(b) > 90.0 {
                    let d = f64::from(s[0].distance(s[1]));
                    pill(ui, look, a + (b - a) * 0.5, &unit.length(d), false);
                }
            }
        }
    }

    /// The readings of the selection, worked out again when something changed.
    fn readings(&mut self) -> Vec<Reading> {
        let s = &self.session;
        let fresh = self.said.as_ref().is_some_and(|k| {
            k.of.0 == s.revision()
                && k.of.1 == s.mode()
                && k.of.2 == s.selected()
                && k.of.3 == *s.parts()
        });
        // In the middle of a gesture the last ones stay: large meshes take a while.
        if !fresh && !s.is_previewing() {
            let of = (
                s.revision(),
                s.mode(),
                s.selected().to_vec(),
                s.parts().clone(),
            );
            let list = s.measure(&mut self.ev);
            self.said = Some(Said { of, list });
        }
        self.said.as_ref().map_or(Vec::new(), |s| s.list.clone())
    }

    /// The section with them.
    pub fn measurements(&mut self, ui: &mut Ui, look: &Look) {
        let list = self.readings();
        if list.is_empty() {
            return;
        }
        let unit = self.session.scene().units;
        let axes = theme::axes(theme::mode(ui.ctx()).is_dark());
        w::section(ui, look, &tr("Measurements"), |ui| {
            for r in list {
                let Amount::Along(v) = r.amount else {
                    let says = text(r.amount, unit);
                    w::row(ui, look, &tr(r.label), |ui| {
                        w::reading(ui, look, &says, None)
                    });
                    continue;
                };
                let each = ["X", "Y", "Z"].into_iter().zip(axes);
                for (i, ((m, c), v)) in each.zip(v.to_array()).enumerate() {
                    let name = if i == 0 { tr(r.label) } else { String::new() };
                    let mark: Option<(&str, Color32)> = Some((m, c));
                    w::row(ui, look, &name, |ui| {
                        w::reading(ui, look, &unit.length(v), mark);
                    });
                }
            }
        });
    }

    /// The points of the ruler, for programs.
    pub fn ruler_state(&self) -> serde_json::Value {
        let list: Vec<[f32; 3]> = self.view.ruler.points.iter().map(|s| s.at.into()).collect();
        serde_json::json!(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ruler_goes_to_three_and_starts_again() {
        let spot = |x: f32| Spot {
            at: Vec3::X * x,
            snap: Snap::Surface,
        };
        let mut r = Ruler {
            points: Vec::new(),
            next: Some(spot(9.0)),
        };
        assert!(r.path().is_empty());
        r.put(spot(0.0));
        assert_eq!(r.path(), [Vec3::ZERO, Vec3::X * 9.0]);
        r.put(spot(1.0));
        assert_eq!(r.path().len(), 2);
        r.put(spot(2.0));
        assert_eq!(r.path().len(), 3);
        r.put(spot(3.0));
        assert_eq!(r.points.len(), 1);
    }

    #[test]
    fn an_arc_goes_from_side_to_side() {
        let a = arc(Vec3::X * 2.0, Vec3::ZERO, Vec3::Y * 4.0);
        assert!(a[0].distance(Vec3::X * 0.6) < 1e-5);
        assert!(a[24].distance(Vec3::Y * 0.6) < 1e-5);
        assert!(arc(Vec3::X, Vec3::ZERO, Vec3::X).is_empty());
        assert!(arc(Vec3::ZERO, Vec3::ZERO, Vec3::X).is_empty());
    }

    #[test]
    fn amounts_are_said_in_the_unit() {
        let u = Unit::Millimetres;
        assert_eq!(text(Amount::Length(0.5), u), "500.00 mm");
        assert_eq!(text(Amount::Area(1e-6), u), "1.00 mm²");
        assert_eq!(text(Amount::Angle(90.0), u), "90.00°");
        let v = Amount::Along(glam::DVec3::new(1.0, 0.0, 0.25));
        assert_eq!(text(v, Unit::Metres), "X 1.000   Y 0.000   Z 0.250 m");
    }
}
