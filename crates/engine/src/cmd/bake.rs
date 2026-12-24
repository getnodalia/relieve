// SPDX-License-Identifier: MIT OR Apache-2.0
//! Commands that make pictures of what materials, light and finer meshes do to a surface.

use super::{edit, Command, Needs};
use crate::params::Params;
use crate::{Baking, Done, EngineError, Session};
use relieve_render::{Bake, Onto, MAX_PATHS, MIN_PATHS};
use relieve_scene::Material;
use serde_json::{json, Value};

pub(super) const LIST: &[Command] = &[
    edit(
        "object.bake",
        "Turn nodes into pictures…",
        "Object",
        "",
        Needs::Objects,
        "size: how many pixels wide the pictures are (1024)",
        |s, p| run(s, "object.bake", p),
    ),
    edit(
        "object.bakeShade",
        "Shade into a picture…",
        "Object",
        "",
        Needs::Objects,
        "size: how many pixels wide the picture is (1024); paths: how many looks per pixel (64); \
         distance: how far off things still shade, in metres (half as far as the object is wide)",
        |s, p| run(s, "object.bakeShade", p),
    ),
    edit(
        "object.bakeLight",
        "Light into a picture…",
        "Object",
        "",
        Needs::Objects,
        "size: how many pixels wide the picture is (1024); paths: how many looks per pixel (64)",
        |s, p| run(s, "object.bakeLight", p),
    ),
    edit(
        "object.bakeDetail",
        "Detail from finer meshes…",
        "Object",
        "",
        Needs::Objects,
        "size: how many pixels wide the pictures are (1024); distance: how far off the finer \
         surface may be, in metres (a tenth of the size of the object); color: whether its \
         materials come along (true); shade: whether its shade does (true); paths: how many looks \
         per pixel for that (64). The active object gets it from the others that are selected",
        |s, p| run(s, "object.bakeDetail", p),
    ),
];

/// How many paths per pixel there are if nothing else is said.
const PATHS: u32 = 64;

/// Reads what a command is to make.
pub(crate) fn prepare(
    s: &Session,
    b: &mut Baking,
    c: &Command,
    params: &Value,
) -> Result<(), EngineError> {
    let p = Params(params);
    b.size = super::file::pictures(p, "size", 1)?;
    if c.id == "object.bake" {
        return Ok(());
    }
    let what = match c.id {
        "object.bakeShade" => Onto::Shade,
        "object.bakeLight" => Onto::Light,
        "object.bakeDetail" => {
            let mesh = |id: &u32| b.scene.object(*id).is_some_and(|o| o.mesh().is_some());
            let mut from: Vec<u32> = b.chosen.iter().copied().filter(mesh).collect();
            let to = from.pop().filter(|to| b.chosen.last() == Some(to));
            let Some(to) = to.filter(|_| !from.is_empty()) else {
                return Err(
                    "select the finer meshes first and the one that gets their detail \
                            last"
                        .into(),
                );
            };
            b.chosen = vec![to];
            Onto::Detail {
                from,
                color: p.flag("color", true)?,
                shade: p.flag("shade", true)?,
            }
        }
        id => return Err(EngineError(format!("“{id}” makes no pictures"))),
    };
    let far = p.number("distance")?.unwrap_or(0.0);
    if far < 0.0 {
        return Err("“distance” cannot be less than 0".into());
    }
    b.onto = Some(Bake {
        what,
        size: b.size,
        paths: p.count("paths", PATHS, MIN_PATHS, MAX_PATHS)?,
        far,
    });
    dress(s, b);
    Ok(())
}

/// Gives a material to every part of the chosen objects that has none, for the pictures need one.
fn dress(s: &Session, b: &mut Baking) {
    let mut new = None;
    for id in &b.chosen {
        let Some(d) = b.scene.object(*id).and_then(|o| o.mesh()) else {
            continue;
        };
        let last = (0..d.mesh.face_count()).map(|f| d.mesh.material(f)).max();
        let need = last.map_or(0, |m| m as usize + 1);
        if d.slots.len() >= need && d.slots.iter().all(Option::is_some) {
            continue;
        }
        let m = *new.get_or_insert_with(|| {
            b.scene.add_material(Material {
                name: s.called("Material"),
                ..Material::default()
            })
        });
        if let Some(d) = b.scene.object_mut(*id).and_then(|o| o.mesh_mut()) {
            d.slots.resize(need.max(d.slots.len()), None);
            for slot in d.slots.iter_mut().filter(|s| s.is_none()) {
                *slot = Some(m);
            }
        }
    }
}

/// Makes the pictures, or takes those that were made elsewhere.
fn run(s: &mut Session, id: &str, p: Params<'_>) -> Done {
    let baked = match s.baked.take() {
        Some(b) => b,
        None => s.baking(id, p.0)?.run()?,
    };
    let old: Vec<u32> = s.scene().images.iter().map(|i| i.id).collect();
    *s.scene_mut() = baked.scene;
    super::look::drop_pictures(s);
    let new = s.scene().images.iter().filter(|i| !old.contains(&i.id));
    let pictures = new.count();
    s.warnings = baked.warnings;
    Ok(json!({ "pictures": pictures, "warnings": s.warnings }))
}
