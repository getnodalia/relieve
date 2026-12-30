// SPDX-License-Identifier: MIT OR Apache-2.0
//! Materials, the world and the settings of a render.

use super::{edit, Command, Needs};
use crate::measure::{between, told};
use crate::params::{patched, Params};
use crate::session::Mode;
use crate::{Done, EngineError, Session};
use glam::Vec3;
use relieve_scene::nodes::Out;
use relieve_scene::{Around, Evaluator, Image, Material, MaterialId, Texture, WorldKind};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

pub(super) const LIST: &[Command] = &[
    edit(
        "material.add",
        "New material",
        "",
        "",
        Needs::Nothing,
        "assign: gives it to what is selected (true); and its settings",
        add,
    )
    .open(),
    edit(
        "material.set",
        "Set material",
        "",
        "",
        Needs::Nothing,
        "material: its number or name (that of the active object); and its settings",
        set,
    )
    .open(),
    edit(
        "material.assign",
        "Assign material",
        "",
        "",
        Needs::Selection,
        "material: its number or name, or false for the plain one",
        |s, p| {
            let id = match p.get("material") {
                Some(Value::Bool(false)) => None,
                Some(v) => Some(find(s, v)?),
                None => return Err("give “material”".into()),
            };
            assign(s, id)?;
            Ok(json!({ "material": id }))
        },
    ),
    edit(
        "material.remove",
        "Delete material",
        "",
        "",
        Needs::Nothing,
        "material: its number or name (that of the active object)",
        remove,
    ),
    edit(
        "material.picture",
        "Set picture",
        "",
        "",
        Needs::Nothing,
        "material: its number or name (that of the active object); \
         slot: base, roughMetal, normal, emission or occlusion (base); \
         path: a png or jpg file, or false to take it off",
        picture,
    ),
    edit(
        "world.set",
        "Set world",
        "",
        "",
        Needs::Nothing,
        "kind: sky, flat or picture; horizon: its colour; zenith: its colour; ground: its colour; \
         strength: how strong; turn: degrees the picture is turned to the left",
        |s, p| {
            let mut w = patched(&s.scene().world, p.0, &[])?;
            if !(w.horizon + w.zenith + w.ground).is_finite() || !w.strength.is_finite() {
                return Err("the world needs finite numbers".into());
            }
            if !w.turn.is_finite() {
                return Err("the world needs finite numbers".into());
            }
            if w.picture.is_some_and(|i| s.scene().image(i).is_none()) {
                return Err("there is no such picture; “world.picture” brings one".into());
            }
            if w.kind == WorldKind::Picture && w.picture.is_none() {
                return Err("the world has no picture; “world.picture” brings one".into());
            }
            w.turn = w.turn.rem_euclid(360.0);
            for c in [&mut w.horizon, &mut w.zenith, &mut w.ground] {
                *c = c.clamp(Vec3::ZERO, Vec3::splat(100.0));
            }
            w.strength = w.strength.clamp(0.0, 1e5);
            s.scene_mut().world = w;
            drop_pictures(s);
            Ok(json!(w))
        },
    ),
    edit(
        "world.picture",
        "Set world picture",
        "",
        "",
        Needs::Nothing,
        "path: a picture of all directions, twice as wide as high, as an hdr, exr, png or jpg \
         file, or false to take it off",
        world_picture,
    ),
    edit(
        "render.set",
        "Set render",
        "",
        "",
        Needs::Nothing,
        "width: pixels across; height: pixels down; samples: paths per pixel; \
         bounces: of the light; exposure: stops; tone: filmic or standard; \
         transparent: without the background; clean: without noise",
        |s, p| {
            let mut r = patched(&s.scene().render, p.0, &[])?;
            r.tidy();
            s.scene_mut().render = r;
            Ok(json!(r))
        },
    ),
    edit(
        "scene.units",
        "Set units",
        "",
        "",
        Needs::Nothing,
        "unit: what lengths are shown and typed in, one of mm, cm, m, in, ft; \
         commands always take metres",
        |s, p| {
            let u = p.unit("unit")?.ok_or("give “unit”")?;
            s.scene_mut().units = u;
            Ok(json!({ "unit": u.sign() }))
        },
    ),
    edit(
        "measure",
        "Measure",
        "",
        "",
        Needs::Nothing,
        "points: two or more places to go through; without them, measures what is selected",
        measure,
    )
    .quiet(),
];

fn measure(s: &mut Session, p: Params<'_>) -> Done {
    let list = match p.get("points") {
        Some(v) => {
            let points: Vec<Vec3> = serde_json::from_value(v.clone())
                .map_err(|_| "“points” must be a list of places, each [x, y, z]")?;
            if points.len() < 2 || points.iter().any(|p| !p.is_finite()) {
                return Err("“points” must have two places or more".into());
            }
            between(&points)
        }
        None => s.measure(&mut Evaluator::default()),
    };
    Ok(told(&list))
}

fn find(s: &Session, v: &Value) -> Result<MaterialId, EngineError> {
    let m = match v {
        Value::String(n) => s.scene().materials.iter().find(|m| m.name == *n),
        v => v
            .as_u64()
            .and_then(|i| u32::try_from(i).ok())
            .and_then(|i| s.scene().material(i)),
    };
    m.map(|m| m.id)
        .ok_or_else(|| EngineError(format!("there is no material {v}")))
}

impl Session {
    /// The material the active object shows, or the selected face in edit mode.
    pub fn material(&self) -> Option<&Material> {
        let d = self.active()?.mesh()?;
        let slot = match self.mode() {
            Mode::Edit(_) => self
                .parts()
                .faces
                .first()
                .map_or(0, |f| d.mesh.material(*f as usize)),
            Mode::Object => 0,
        };
        self.scene().material(d.slot(slot)?)
    }
}

pub(super) fn target(s: &Session, p: Params<'_>) -> Result<MaterialId, EngineError> {
    match p.get("material") {
        Some(v) => find(s, v),
        None => s.material().map(|m| m.id).ok_or_else(|| {
            "the active object has no material; add one, or name one in “material”".into()
        }),
    }
}

pub(super) fn assign(s: &mut Session, id: Option<MaterialId>) -> Result<(), EngineError> {
    if let Mode::Edit(o) = s.mode() {
        let faces = s.parts().faces.clone();
        if faces.is_empty() {
            return Err("select the faces that should have it".into());
        }
        let Some(d) = s.scene_mut().object_mut(o).and_then(|o| o.mesh_mut()) else {
            return Err("the object being edited is gone".into());
        };
        if d.slots.is_empty() {
            d.slots.push(None);
        }
        let i = d.slots.iter().position(|s| *s == id);
        let i = i.unwrap_or_else(|| {
            d.slots.push(id);
            d.slots.len() - 1
        });
        let slot = u16::try_from(i).map_err(|_| "the object has too many materials")?;
        let mut m = (*d.mesh).clone();
        m.set_material(slot, |f| faces.contains(&(f as u32)));
        d.mesh = Arc::new(m);
        return Ok(());
    }
    let mut any = false;
    for o in s.selected().to_vec() {
        if let Some(d) = s.scene_mut().object_mut(o).and_then(|o| o.mesh_mut()) {
            d.slots = vec![id];
            any = true;
        }
    }
    if any {
        Ok(())
    } else {
        Err("only a mesh can have a material; select one".into())
    }
}

pub(super) fn checked(s: &Session, mut m: Material) -> Result<Material, EngineError> {
    m.tidy();
    for t in m.textures() {
        if !t.offset.is_finite() || !t.scale.is_finite() || !t.rotation.is_finite() {
            return Err("a picture must be placed with finite numbers".into());
        }
    }
    if let Some(i) = m.images().find(|i| s.scene().image(*i).is_none()) {
        return Err(EngineError(format!("there is no picture {i}")));
    }
    m.nodes.compile(&Out::ALL)?;
    Ok(m)
}

fn add(s: &mut Session, p: Params<'_>) -> Done {
    let start = Material {
        name: s.called("Material"),
        ..Material::default()
    };
    let m = checked(s, patched(&start, p.0, &["assign"])?)?;
    let id = s.scene_mut().add_material(m);
    if p.flag("assign", true)? && s.active().is_some_and(|o| o.mesh().is_some()) {
        assign(s, Some(id))?;
    }
    Ok(json!({ "material": id }))
}

pub(super) fn put(s: &mut Session, m: Material) {
    if let Some(old) = s.scene_mut().materials.iter_mut().find(|o| o.id == m.id) {
        *old = m;
    }
}

fn set(s: &mut Session, p: Params<'_>) -> Done {
    let id = target(s, p)?;
    let old = s.scene().material(id).cloned().unwrap_or_default();
    let mut m = checked(s, patched(&old, p.0, &["material"])?)?;
    if m.name.trim().is_empty() {
        m.name = old.name;
    }
    put(s, m);
    Ok(json!({ "material": id }))
}

fn remove(s: &mut Session, p: Params<'_>) -> Done {
    let id = target(s, p)?;
    let scene = s.scene_mut();
    scene.materials.retain(|m| m.id != id);
    for d in scene.objects.iter_mut().filter_map(|o| o.mesh_mut()) {
        for slot in d.slots.iter_mut().filter(|s| **s == Some(id)) {
            *slot = None;
        }
    }
    drop_pictures(s);
    Ok(Value::Null)
}

/// Forgets pictures that neither a material nor the world shows.
pub(super) fn drop_pictures(s: &mut Session) {
    let scene = s.scene_mut();
    let used: HashSet<u32> = scene
        .materials
        .iter()
        .flat_map(|m| m.images())
        .chain(scene.world.picture)
        .collect();
    scene.images.retain(|i| used.contains(&i.id));
}

/// Brings in the picture file that `path` says; `None` if it says to take one off.
pub(super) fn bring(
    s: &mut Session,
    p: Params<'_>,
    check: impl Fn(&Image) -> Result<(), String>,
) -> Result<Option<u32>, EngineError> {
    if p.get("path") == Some(&Value::Bool(false)) {
        return Ok(None);
    }
    let path = PathBuf::from(p.need_text("path")?);
    let fail = |e: std::io::Error| EngineError(format!("{}: {e}", path.display()));
    if std::fs::metadata(&path).map_err(fail)?.len() > 1 << 30 {
        return Err("the picture is larger than 1 GB".into());
    }
    let bytes = std::fs::read(&path).map_err(fail)?;
    let name = path
        .file_name()
        .map_or_else(|| "Picture".into(), |n| n.to_string_lossy().into_owned());
    let i = s.scene_mut().add_image(&name, bytes);
    if let Some(i) = s.scene().image(i) {
        check(i)?;
    }
    Ok(Some(i))
}

fn world_picture(s: &mut Session, p: Params<'_>) -> Done {
    let image = bring(s, p, |i| Around::read(i).map(|_| ()))?;
    let w = &mut s.scene_mut().world;
    w.picture = image;
    if image.is_some() {
        // Its own light is right as it is; the strength was for another.
        if w.kind != WorldKind::Picture {
            w.strength = 1.0;
        }
        w.kind = WorldKind::Picture;
    } else if w.kind == WorldKind::Picture {
        w.kind = WorldKind::Sky;
    }
    drop_pictures(s);
    Ok(json!({ "image": image }))
}

fn picture(s: &mut Session, p: Params<'_>) -> Done {
    let id = target(s, p)?;
    let slot = p.choice(
        "slot",
        &["base", "roughMetal", "normal", "emission", "occlusion"],
    )?;
    let image = bring(s, p, |i| i.decode().map(|_| ()))?;
    let mut m = s.scene().material(id).cloned().unwrap_or_default();
    let at = match slot {
        "roughMetal" => &mut m.rough_metal_texture,
        "normal" => &mut m.normal_texture,
        "emission" => &mut m.emission_texture,
        "occlusion" => &mut m.occlusion_texture,
        _ => &mut m.base_texture,
    };
    *at = image.map(|image| Texture {
        image,
        ..at.unwrap_or_default()
    });
    // A picture multiplies the number beside it, which would hide it if it were dark or zero.
    if image.is_some() {
        match slot {
            "base" => m.base_color = Vec3::ONE,
            "roughMetal" => (m.roughness, m.metallic) = (1.0, 1.0),
            "emission" => m.emission = Vec3::ONE,
            _ => {}
        }
    }
    put(s, m);
    drop_pictures(s);
    Ok(json!({ "material": id, "image": image }))
}
