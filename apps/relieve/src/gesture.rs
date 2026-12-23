// SPDX-License-Identifier: MIT OR Apache-2.0
//! Work done with the pointer: moving, turning, scaling, extruding… Each step of the pointer becomes
//! the parameters of a command, so that the hand and a script do exactly the same.

use crate::i18n::{tr, trf};
use glam::{Mat4, Quat, Vec2, Vec3};
use relieve_mesh::{Mesh, Topology};
use relieve_scene::Unit;
use relieve_viewport::View;
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Move,
    Rotate,
    Scale,
    Extrude,
    Inset,
    Bevel,
    Cut,
}

/// The gesture a command is done with, for those that have one.
pub fn kind_of(id: &str) -> Option<Kind> {
    Some(match id {
        "transform.move" | "object.duplicate" | "mesh.duplicate" => Kind::Move,
        "transform.rotate" => Kind::Rotate,
        "transform.scale" => Kind::Scale,
        "mesh.extrude" => Kind::Extrude,
        "mesh.inset" => Kind::Inset,
        "mesh.bevel" => Kind::Bevel,
        "mesh.loopCut" => Kind::Cut,
        _ => return None,
    })
}

/// Along what it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lock {
    Free,
    Axis(usize),
    /// Everything but this axis.
    Plane(usize),
}

/// The mesh there was before a loop cut, to find edges in.
#[derive(Clone)]
pub struct Before {
    pub mesh: Arc<Mesh>,
    pub topo: Arc<Topology>,
}

#[derive(Clone)]
pub struct Gesture {
    pub kind: Kind,
    pub id: &'static str,
    pub pivot: Vec3,
    pub lock: Lock,
    /// Along the object's own axes.
    pub local: bool,
    /// What was typed, which counts instead of the pointer.
    pub typed: String,
    /// Faces across a bevel, or how many cuts.
    pub steps: u32,
    /// How far proportional editing reaches; none with 0.
    pub near: f32,
    /// Whether a button is held, so that letting it go ends it.
    pub held: bool,
    /// The edge a loop cut crosses.
    pub edge: Option<(u32, u32)>,
    /// Whether that edge is settled and the pointer slides the cut.
    pub sliding: bool,
    pub before: Option<Before>,
    /// Whether what is done is done inside a mesh.
    pub editing: bool,
    /// The place of the active object.
    pub place: Mat4,
    /// How it is turned.
    pub turn: Quat,
    /// Where the faces to extrude look, in the object.
    pub normal: Vec3,
    from: Vec2,
    last: Vec2,
    /// How far the pointer went, slower with Shift.
    moved: Vec2,
    /// Radians the pointer went around the pivot.
    around: f32,
    /// In steps instead of freely.
    pub snap: bool,
    /// Metres and degrees of each step.
    pub step: f32,
    pub turn_step: f32,
    /// What lengths are typed and shown in.
    pub unit: Unit,
    fine: bool,
}

/// How the pointer is held.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hold {
    pub snap: bool,
    pub fine: bool,
}

fn step(v: f32, by: f32, on: bool) -> f32 {
    if on {
        (v / by).round() * by
    } else {
        v
    }
}

/// Few enough decimals for a person to read.
fn neat(v: f32) -> f64 {
    (f64::from(v) * 1e5).round() / 1e5
}

fn list(v: Vec3) -> Value {
    json!([neat(v.x), neat(v.y), neat(v.z)])
}

/// Adds keys to a number. True if they were for one.
pub fn type_number(typed: &mut String, text: &str) -> bool {
    let mut any = false;
    for c in text.chars() {
        let c = if c == ',' { '.' } else { c };
        let ok = match c {
            '0'..='9' => typed.len() < 12,
            '.' => !typed.contains('.') && typed.len() < 12,
            '-' => {
                match typed.strip_prefix('-') {
                    Some(rest) => *typed = rest.to_owned(),
                    None => typed.insert(0, '-'),
                }
                any = true;
                false
            }
            _ => false,
        };
        if ok {
            typed.push(c);
            any = true;
        }
    }
    any
}

impl Gesture {
    pub fn new(id: &'static str, kind: Kind, at: Vec2, pivot: Vec3) -> Gesture {
        Gesture {
            kind,
            id,
            pivot,
            lock: Lock::Free,
            local: false,
            typed: String::new(),
            steps: 1,
            near: 0.0,
            held: false,
            edge: None,
            sliding: false,
            before: None,
            editing: false,
            place: Mat4::IDENTITY,
            turn: Quat::IDENTITY,
            normal: Vec3::Z,
            from: at,
            last: at,
            moved: Vec2::ZERO,
            around: 0.0,
            snap: false,
            step: 0.1,
            turn_step: 15.0,
            unit: Unit::Metres,
            fine: false,
        }
    }

    /// The pointer went somewhere.
    pub fn point(&mut self, view: &View, at: Vec2, hold: Hold) {
        let k = if hold.fine { 0.1 } else { 1.0 };
        self.moved += (at - self.last) * k;
        if let Some((mid, _)) = view.project(self.pivot) {
            let (a, b) = (self.last - mid, at - mid);
            if a.length() > 3.0 && b.length() > 3.0 {
                // The surface has Y down, so this is the other way round.
                self.around -= a.angle_to(b) * k;
            }
        }
        self.last = at;
        self.snap = hold.snap;
        self.fine = hold.fine;
    }

    /// Starts to count from here again, as when the edge to cut is settled.
    pub fn restart(&mut self) {
        self.from = self.last;
        self.moved = Vec2::ZERO;
        self.around = 0.0;
    }

    /// An axis key: once for the world's, twice for the object's own, a third time for none.
    pub fn press_axis(&mut self, lock: Lock) {
        if self.lock != lock {
            self.lock = lock;
            self.local = self.kind == Kind::Extrude;
        } else if !self.local {
            self.local = true;
        } else {
            self.lock = Lock::Free;
            self.local = false;
        }
    }

    /// A key for a number. True if it was one.
    pub fn type_in(&mut self, text: &str) -> bool {
        type_number(&mut self.typed, text)
    }

    fn number(&self) -> Option<f32> {
        self.typed.parse::<f32>().ok().filter(|n| n.is_finite())
    }

    /// What was typed as a length, in metres.
    fn typed_length(&self) -> Option<f32> {
        self.number()
            .map(|n| (f64::from(n) * self.unit.metres()) as f32)
    }

    /// An axis in the world.
    pub fn axis(&self, i: usize) -> Vec3 {
        let a = Vec3::AXES.get(i).copied().unwrap_or(Vec3::Z);
        if self.local {
            self.turn * a
        } else {
            a
        }
    }

    /// Metres per unit of the object, more or less.
    fn size(&self) -> f32 {
        let d = self.place.determinant().abs().cbrt();
        if d.is_finite() && d > 1e-9 {
            d
        } else {
            1.0
        }
    }

    /// How far along `axis` the pointer went, in lengths of it.
    fn along(&self, view: &View, axis: Vec3) -> f32 {
        let scale = view.scale_at(self.pivot);
        let len = axis.length().max(1e-9);
        let reach = 40.0 * scale / len;
        let to = |k: f32| view.project(self.pivot + axis * k).map(|p| p.0);
        if let (Some(a), Some(b)) = (to(0.0), to(reach)) {
            let d = (b - a) / reach;
            // An axis that looks at the eye hardly moves on the surface.
            if d.length() * scale / len > 0.12 {
                return self.moved.dot(d) / d.length_squared();
            }
        }
        -self.moved.y * scale / len
    }

    /// The step of the pointer in the world, when moving.
    fn shift(&self, view: &View) -> Vec3 {
        let typed = self.typed_length();
        match self.lock {
            Lock::Axis(i) => {
                let a = self.axis(i);
                a * typed.unwrap_or_else(|| step(self.along(view, a), self.step, self.snap))
            }
            Lock::Free | Lock::Plane(_) if typed.is_some() => {
                self.axis(usize::from(self.lock == Lock::Plane(0))) * typed.unwrap_or(0.0)
            }
            Lock::Free => {
                let k = view.scale_at(self.pivot);
                let a = view.axes();
                let by = a.x_axis * self.moved.x * k - a.y_axis * self.moved.y * k;
                Vec3::from(by.to_array().map(|v| step(v, self.step, self.snap)))
            }
            Lock::Plane(i) => {
                let n = self.axis(i);
                let Some((mid, _)) = view.project(self.pivot) else {
                    return Vec3::ZERO;
                };
                let (o, d) = view.ray(mid + self.moved);
                let facing = d.dot(n);
                if facing.abs() < 0.02 {
                    return Vec3::ZERO;
                }
                let by = o + d * ((self.pivot - o).dot(n) / facing) - self.pivot;
                let on = |j: usize| step(by.dot(self.axis(j)), self.step, self.snap);
                (0..3)
                    .filter(|j| *j != i)
                    .map(|j| self.axis(j) * on(j))
                    .sum()
            }
        }
    }

    fn degrees(&self, view: &View) -> f32 {
        if let Some(n) = self.number() {
            return n;
        }
        let facing = match self.lock {
            Lock::Axis(i) | Lock::Plane(i) => self.axis(i).dot(view.ahead()) <= 0.0,
            Lock::Free => true,
        };
        let a = self.around.to_degrees();
        step(
            if facing { a } else { -a },
            if self.fine {
                self.turn_step / 3.0
            } else {
                self.turn_step
            },
            self.snap,
        )
    }

    /// Pixels nearer (below 0) to the pivot or farther from it.
    fn away(&self, view: &View) -> (f32, f32) {
        let mid = view.project(self.pivot).map_or(self.from, |p| p.0);
        let start = (self.from - mid).length();
        let to = self.from + self.moved - mid;
        let way = (self.from - mid).normalize_or(Vec2::X);
        (start, to.dot(way))
    }

    fn factor(&self, view: &View) -> f32 {
        if let Some(n) = self.number() {
            return n;
        }
        let (start, now) = self.away(view);
        step((now + 20.0) / (start + 20.0), 0.1, self.snap)
    }

    /// A length in the object's own units.
    fn length(&self, view: &View, out: bool) -> f32 {
        if let Some(n) = self.typed_length() {
            return n.max(0.0);
        }
        let (start, now) = self.away(view);
        let d = if out { now - start } else { start - now };
        let v = d * view.scale_at(self.pivot) / self.size();
        step(v, 0.05, self.snap).max(0.0)
    }

    fn slide(&self) -> f32 {
        match self.number() {
            Some(n) => n.clamp(-1.0, 1.0),
            None if self.sliding => step(self.moved.x / 120.0, 0.1, self.snap).clamp(-1.0, 1.0),
            None => 0.0,
        }
    }

    /// The parameters of its command, where the pointer is now.
    pub fn params(&self, view: &View) -> Value {
        let mut v = match self.kind {
            Kind::Move => {
                let by = self.shift(view);
                match (self.id, self.lock) {
                    ("mesh.duplicate", _) => {
                        json!({ "by": list(self.place.inverse().transform_vector3(by)) })
                    }
                    ("transform.move", Lock::Axis(_) | Lock::Plane(_)) if self.local => {
                        json!({ "by": list(self.turn.inverse() * by), "local": true })
                    }
                    _ => json!({ "by": list(by) }),
                }
            }
            Kind::Rotate => {
                let angle = neat(self.degrees(view));
                match self.lock {
                    Lock::Free => json!({ "angle": angle, "axis": list(-view.ahead()) }),
                    Lock::Axis(i) | Lock::Plane(i) => {
                        let a = Vec3::AXES.get(i).copied().unwrap_or(Vec3::Z);
                        json!({ "angle": angle, "axis": list(a), "local": self.local })
                    }
                }
            }
            Kind::Scale => {
                let k = self.factor(view);
                let mut by = match self.lock {
                    Lock::Axis(_) => Vec3::ONE,
                    _ => Vec3::splat(k),
                };
                match self.lock {
                    Lock::Axis(i) => by[i.min(2)] = k,
                    Lock::Plane(i) => by[i.min(2)] = 1.0,
                    Lock::Free => {}
                }
                json!({ "by": list(by) })
            }
            Kind::Extrude => match self.lock {
                Lock::Free => {
                    let along = self.place.transform_vector3(self.normal);
                    let d = self
                        .typed_length()
                        .unwrap_or_else(|| step(self.along(view, along), self.step, self.snap));
                    json!({ "distance": neat(d) })
                }
                _ => {
                    let by = self.place.inverse().transform_vector3(self.shift(view));
                    json!({ "by": list(by) })
                }
            },
            Kind::Inset => json!({ "amount": neat(self.length(view, false)) }),
            Kind::Bevel => json!({
                "width": neat(self.length(view, true).max(1e-4)), "segments": self.steps
            }),
            Kind::Cut => {
                let (a, b) = self.edge.unwrap_or_default();
                json!({ "edge": [a, b], "cuts": self.steps, "slide": neat(self.slide()) })
            }
        };
        if self.near > 0.0 && self.editing && self.id.starts_with("transform.") {
            v["proportional"] = json!(neat(self.near));
        }
        v
    }

    /// Whether it is far enough along to be shown.
    pub fn is_ready(&self) -> bool {
        self.kind != Kind::Cut || self.edge.is_some()
    }

    /// What it is doing, in a few words.
    pub fn says(&self, view: &View) -> String {
        let p = self.params(view);
        let len = |v: &Value| self.unit.length(v.as_f64().unwrap_or(0.0));
        let by = || {
            let l = |i: usize| self.unit.number(p["by"][i].as_f64().unwrap_or(0.0));
            format!("X {}   Y {}   Z {} {}", l(0), l(1), l(2), self.unit.sign())
        };
        let mut out = match self.kind {
            Kind::Move => by(),
            Kind::Rotate => format!("{:.1}°", p["angle"].as_f64().unwrap_or(0.0)),
            Kind::Scale => format!("× {:.3}", self.factor(view)),
            Kind::Extrude => match p.get("distance") {
                Some(d) => len(d),
                None => by(),
            },
            Kind::Inset => len(&p["amount"]),
            Kind::Bevel => trf(
                "{}, segments: {}",
                &[&len(&p["width"]), &self.steps.to_string()],
            ),
            Kind::Cut if !self.is_ready() => tr("Point at an edge to cut across"),
            Kind::Cut => trf("cuts: {}", &[&self.steps.to_string()]),
        };
        if let Lock::Axis(i) | Lock::Plane(i) = self.lock {
            let name = ["X", "Y", "Z"].get(i).copied().unwrap_or("");
            let how = match (matches!(self.lock, Lock::Plane(_)), self.local) {
                (false, false) => "along {}",
                (false, true) => "along its own {}",
                (true, false) => "without {}",
                (true, true) => "without its own {}",
            };
            out += &format!("   {}", trf(how, &[name]));
        }
        if self.near > 0.0 && self.editing {
            out += &format!("   ◌ {}", self.unit.length(f64::from(self.near)));
        }
        out
    }

    /// What the wheel changes in it.
    pub fn wheel(&mut self, up: bool) {
        match self.kind {
            Kind::Bevel | Kind::Cut => {
                self.steps = if up {
                    (self.steps + 1).min(64)
                } else {
                    self.steps.saturating_sub(1).max(1)
                };
            }
            _ if self.near > 0.0 => {
                self.near = (self.near * if up { 1.15 } else { 1.0 / 1.15 }).clamp(1e-3, 1e4);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use relieve_viewport::{Eye, Side};

    fn front() -> View {
        let mut eye = Eye {
            target: Vec3::ZERO,
            ..Eye::default()
        };
        eye.look_from(Side::Front);
        eye.view(Vec2::new(900.0, 600.0))
    }

    fn near(v: &Value, want: [f32; 3]) {
        for (i, w) in want.iter().enumerate() {
            let got = v[i].as_f64().unwrap() as f32;
            assert!((got - w).abs() < 2e-3, "{v} is not {want:?}");
        }
    }

    #[test]
    fn what_is_moved_follows_the_pointer() {
        let v = front();
        let k = v.scale_at(Vec3::ZERO);
        let mut g = Gesture::new(
            "transform.move",
            Kind::Move,
            Vec2::new(450.0, 300.0),
            Vec3::ZERO,
        );
        g.point(&v, Vec2::new(550.0, 250.0), Hold::default());
        near(&g.params(&v)["by"], [100.0 * k, 0.0, 50.0 * k]);
        g.press_axis(Lock::Axis(2));
        near(&g.params(&v)["by"], [0.0, 0.0, 50.0 * k]);
        g.press_axis(Lock::Plane(2));
        // Seen edge on, that plane gives nothing to hold on to.
        near(&g.params(&v)["by"], [0.0; 3]);
        g.press_axis(Lock::Axis(0));
        assert!(g.type_in("-1,5") && !g.type_in("q"));
        near(&g.params(&v)["by"], [-1.5, 0.0, 0.0]);
    }

    #[test]
    fn its_own_axes_are_turned() {
        let v = front();
        let mut g = Gesture::new("transform.move", Kind::Move, Vec2::ZERO, Vec3::ZERO);
        g.turn = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        g.press_axis(Lock::Axis(0));
        g.press_axis(Lock::Axis(0));
        g.type_in("2");
        let p = g.params(&v);
        near(&p["by"], [2.0, 0.0, 0.0]);
        assert_eq!(p["local"], true);
        g.press_axis(Lock::Axis(0));
        assert_eq!((g.lock, g.local), (Lock::Free, false));
    }

    #[test]
    fn lengths_are_typed_in_the_unit() {
        let v = front();
        let mut g = Gesture::new("transform.move", Kind::Move, Vec2::ZERO, Vec3::ZERO);
        g.unit = Unit::Millimetres;
        g.press_axis(Lock::Axis(0));
        g.type_in("250");
        near(&g.params(&v)["by"], [0.25, 0.0, 0.0]);
        assert!(g.says(&v).starts_with("X 250.00   Y 0.00   Z 0.00 mm"));
        let mut b = Gesture::new("mesh.bevel", Kind::Bevel, Vec2::ZERO, Vec3::ZERO);
        b.unit = Unit::Inches;
        b.type_in("2");
        let w = b.params(&v)["width"].as_f64().unwrap();
        assert!((w - 0.0508).abs() < 1e-6, "{w}");
        // Neither angles nor factors are lengths.
        let mut r = Gesture::new("transform.scale", Kind::Scale, Vec2::ZERO, Vec3::ZERO);
        r.unit = Unit::Millimetres;
        r.type_in("2");
        near(&r.params(&v)["by"], [2.0; 3]);
    }

    #[test]
    fn turning_goes_with_the_hand() {
        let v = front();
        let mid = v.project(Vec3::ZERO).unwrap().0;
        let mut g = Gesture::new(
            "transform.rotate",
            Kind::Rotate,
            mid + Vec2::X * 100.0,
            Vec3::ZERO,
        );
        g.point(&v, mid - Vec2::Y * 100.0, Hold::default());
        let p = g.params(&v);
        assert!((p["angle"].as_f64().unwrap() - 90.0).abs() < 0.1, "{p}");
        // From the front, the eye is on −Y.
        near(&p["axis"], [0.0, -1.0, 0.0]);
        g.press_axis(Lock::Axis(1));
        assert!((g.params(&v)["angle"].as_f64().unwrap() + 90.0).abs() < 0.1);
    }

    #[test]
    fn steps_and_sizes() {
        let v = front();
        let mid = v.project(Vec3::ZERO).unwrap().0;
        let mut g = Gesture::new(
            "transform.scale",
            Kind::Scale,
            mid + Vec2::X * 80.0,
            Vec3::ZERO,
        );
        g.point(
            &v,
            mid + Vec2::X * 180.0,
            Hold {
                snap: true,
                fine: false,
            },
        );
        near(&g.params(&v)["by"], [2.0; 3]);
        g.press_axis(Lock::Plane(1));
        near(&g.params(&v)["by"], [2.0, 1.0, 2.0]);
        let mut b = Gesture::new("mesh.bevel", Kind::Bevel, mid, Vec3::ZERO);
        b.wheel(true);
        b.wheel(true);
        b.wheel(false);
        assert_eq!(b.params(&v)["segments"], 2);
    }
}
