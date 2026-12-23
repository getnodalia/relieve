// SPDX-License-Identifier: MIT OR Apache-2.0
//! The settings of the last command, to change them after the fact.

use crate::i18n::tr;
use crate::theme;
use crate::widgets::{self as w, Number};
use egui::Ui;
use nodalia_theme::creator::Look;
use relieve_engine::Last;
use serde_json::{json, Value};

#[derive(Clone, Debug)]
pub enum Kind {
    Number(Number),
    Count(u32, u32),
    /// Metres, or factors, along X, Y and Z.
    Three(Number),
    /// Across and up in a texture map.
    Two(Number),
    Flag,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub param: &'static str,
    pub label: &'static str,
    kind: Kind,
    or: Value,
}

fn f(param: &'static str, label: &'static str, kind: Kind, or: Value) -> Field {
    Field {
        param,
        label,
        kind,
        or,
    }
}

/// What can be changed of it.
pub fn fields(last: &Last) -> Vec<Field> {
    use Kind::{Count, Flag, Three, Two};
    let len = || Kind::Number(Number::length());
    let size = || Kind::Number(Number::new(1e-4..=1e6, 0.01, 3).metres());
    let turn = || Kind::Number(Number::degrees());
    let some = || Three(Number::length());
    let zero = json!([0, 0, 0]);
    let p = &last.params;
    match last.id {
        "transform.move" => vec![f("by", "Distance", some(), zero)],
        "transform.rotate" => vec![f("angle", "Angle", turn(), json!(0))],
        "transform.scale" => vec![f(
            "by",
            "Factor",
            Three(Number::new(-1e4..=1e4, 0.01, 3)),
            json!([1, 1, 1]),
        )],
        "object.duplicate" | "mesh.duplicate" => vec![f("by", "Distance", some(), zero)],
        "object.add" => {
            let kind = p["kind"].as_str().unwrap_or("cube");
            let mut out = vec![f("size", "Size", size(), json!(2))];
            if matches!(kind, "cylinder" | "cone" | "monolith") {
                let or = p["size"].as_f64().unwrap_or(2.0);
                out.push(f("height", "Height", size(), json!(or)));
            }
            if matches!(kind, "circle" | "cylinder" | "cone" | "sphere" | "torus") {
                out.push(f("segments", "Segments", Count(3, 256), json!(32)));
            }
            if kind == "grid" {
                out.push(f("segments", "Divisions", Count(1, 256), json!(10)));
            }
            if matches!(kind, "sphere" | "torus") {
                let or = if kind == "sphere" { 16 } else { 12 };
                out.push(f("rings", "Rings", Count(3, 128), json!(or)));
            }
            if kind == "torus" {
                let n = Kind::Number(Number::new(0.01..=0.49, 0.002, 3));
                out.push(f("inner", "Tube", n, json!(0.25)));
            }
            out.push(f("location", "Location", some(), zero));
            out
        }
        "object.shade" => vec![f("angle", "Sharp above", turn(), json!(180))],
        "mesh.extrude" => {
            let mut out = if p.get("by").is_some() {
                vec![f("by", "Distance", some(), zero)]
            } else {
                vec![f("distance", "Distance", len(), json!(0))]
            };
            out.push(f("individual", "Each face alone", Flag, json!(false)));
            out
        }
        "mesh.inset" => vec![
            f("amount", "Width", len(), json!(0.1)),
            f("depth", "Depth", len(), json!(0)),
            f("individual", "Each face alone", Flag, json!(false)),
        ],
        "mesh.bevel" => vec![
            f("width", "Width", size(), json!(0.1)),
            f("segments", "Segments", Count(1, 64), json!(1)),
        ],
        "mesh.loopCut" => vec![
            f("cuts", "Cuts", Count(1, 64), json!(1)),
            f(
                "slide",
                "Slide",
                Kind::Number(Number::new(-1.0..=1.0, 0.01, 3)),
                json!(0),
            ),
        ],
        "mesh.merge" if p.get("distance").is_some() => {
            vec![f("distance", "Distance", size(), json!(0.001))]
        }
        "mesh.remesh" => vec![f("detail", "Detail", Count(2, 512), json!(96))],
        "mesh.smooth" => vec![
            f(
                "factor",
                "Strength",
                Kind::Number(Number::new(0.0..=1.0, 0.01, 2)),
                json!(0.5),
            ),
            f("times", "Times", Count(1, 100), json!(1)),
        ],
        "uv.move" => vec![f(
            "by",
            "Distance",
            Two(Number::new(-1e4..=1e4, 0.002, 3)),
            json!([0, 0]),
        )],
        "uv.rotate" => vec![f("angle", "Angle", turn(), json!(0))],
        "uv.scale" => vec![f(
            "by",
            "Factor",
            Two(Number::new(-1e4..=1e4, 0.01, 3)),
            json!([1, 1]),
        )],
        "uv.relax" => vec![
            f("rounds", "Times", Count(1, 1000), json!(100)),
            f("outline", "Keep the outline", Flag, json!(false)),
        ],
        "uv.pack" => vec![
            f(
                "margin",
                "Margin",
                Kind::Number(Number::new(0.0..=0.2, 0.001, 3)),
                json!(0.01),
            ),
            f("turn", "Turn to fit", Flag, json!(true)),
            f("even", "Even detail", Flag, json!(true)),
        ],
        "uv.unwrap" => {
            // Left to itself it says how it went when it went by the seams.
            let how = match p["method"].as_str() {
                Some(m) => m,
                None if last.result["charts"].is_u64() => "seams",
                None => "charts",
            };
            match how {
                "seams" => vec![
                    f("even", "Even out", Count(0, 100), json!(10)),
                    f(
                        "margin",
                        "Margin",
                        Kind::Number(Number::new(0.0..=0.2, 0.001, 3)),
                        json!(0.01),
                    ),
                ],
                "charts" => vec![
                    f("angle", "Split above", turn(), json!(66)),
                    f(
                        "margin",
                        "Margin",
                        Kind::Number(Number::new(0.0..=0.2, 0.001, 3)),
                        json!(0.01),
                    ),
                ],
                "box" => vec![f(
                    "scale",
                    "Scale",
                    Kind::Number(Number::new(0.001..=1000.0, 0.01, 3)),
                    json!(1),
                )],
                _ => vec![],
            }
        }
        _ => vec![],
    }
}

fn axes<const N: usize>(
    ui: &mut Ui,
    look: &Look,
    f: &Field,
    now: &Value,
    n: &Number,
    names: [&'static str; N],
) -> Option<Value> {
    let mut v: Vec<f64> = (0..N)
        .map(|i| match now {
            Value::Array(a) => a.get(i).and_then(Value::as_f64).unwrap_or(0.0),
            v => v.as_f64().unwrap_or(0.0),
        })
        .collect();
    let inks = theme::axes(theme::mode(ui.ctx()).is_dark());
    let mut hit = false;
    for (i, ((name, ink), v)) in names.into_iter().zip(inks).zip(&mut v).enumerate() {
        let says = if i == 0 { tr(f.label) } else { String::new() };
        hit |= w::row(ui, look, &says, |ui| {
            w::number(ui, look, v, &n.clone().mark(name, ink))
        });
    }
    hit.then(|| json!(v))
}

/// The fields. True if one changed, with the new value in `params`.
pub fn show(ui: &mut Ui, look: &Look, fields: &[Field], params: &mut Value) -> bool {
    if !params.is_object() {
        *params = json!({});
    }
    let mut changed = false;
    for f in fields {
        let now = params
            .get(f.param)
            .filter(|v| !v.is_null())
            .unwrap_or(&f.or)
            .clone();
        let new = match &f.kind {
            Kind::Number(n) => w::row(ui, look, &tr(f.label), |ui| {
                let mut v = now.as_f64().unwrap_or(0.0);
                w::number(ui, look, &mut v, n).then(|| json!(v))
            }),
            Kind::Count(lo, hi) => w::row(ui, look, &tr(f.label), |ui| {
                let mut v = now.as_f64().unwrap_or(1.0);
                let n = Number::new(f64::from(*lo)..=f64::from(*hi), 0.1, 0);
                w::number(ui, look, &mut v, &n).then(|| json!(v.round() as u64))
            }),
            Kind::Flag => w::row(ui, look, &tr(f.label), |ui| {
                let mut v = now.as_bool().unwrap_or(false);
                w::switch(ui, look, &tr(f.label), &mut v).then(|| json!(v))
            }),
            Kind::Three(n) => axes(ui, look, f, &now, n, ["X", "Y", "Z"]),
            Kind::Two(n) => axes(ui, look, f, &now, n, ["U", "V"]),
        };
        if let Some(v) = new {
            params[f.param] = v;
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_field_is_a_parameter_of_its_command() {
        for c in relieve_engine::commands().filter(|c| c.adjustable) {
            for kind in ["cube", "grid", "cone", "sphere", "torus"] {
                for more in [json!({}), json!({"kind": kind, "by": 1, "distance": 1})] {
                    let last = Last {
                        id: c.id,
                        result: json!(null),
                        params: more,
                    };
                    for f in fields(&last) {
                        assert!(
                            c.param_names().any(|p| p == f.param),
                            "{} {}",
                            c.id,
                            f.param
                        );
                    }
                }
            }
        }
    }
}
