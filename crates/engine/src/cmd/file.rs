// SPDX-License-Identifier: MIT OR Apache-2.0
//! Documents, files, renders and the history.

use super::{edit, Command, Needs};
use crate::params::Params;
use crate::{Done, EngineError, Session};
use relieve_io::{ExportOptions, Format, ImportOptions};
use relieve_scene::{MaterialId, Object, ObjectId, ObjectKind, Scene, EXTENSION};
use serde_json::json;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

pub(super) const LIST: &[Command] = &[
    edit(
        "file.new",
        "New",
        "File",
        "Ctrl+N",
        Needs::Nothing,
        "start: what it starts with, one of cube, empty, or a sample (cube); \
         unit: what lengths are shown in, one of mm, cm, m, in, ft (m); \
         discard: true to lose unsaved changes (false)",
        new,
    )
    .quiet(),
    edit(
        "file.open",
        "Open…",
        "File",
        "Ctrl+O",
        Needs::Nothing,
        "path: a .relieve file, or one that can be imported; \
         unit: for those, what the numbers in obj, stl and ply are and what lengths are shown \
         in, one of mm, cm, m, in, ft (m); \
         discard: true to lose unsaved changes (false)",
        open,
    )
    .quiet(),
    edit(
        "file.save",
        "Save",
        "File",
        "Ctrl+S",
        Needs::Nothing,
        "path: where, unless it has a place already",
        save,
    )
    .quiet(),
    edit(
        "file.import",
        "Import…",
        "File",
        "",
        Needs::ObjectMode,
        "path: a glb, gltf, obj, stl or ply file; yUp: whether Y is up in it (what is usual); \
         scale: metres per unit (1)",
        import,
    ),
    edit(
        "file.export",
        "Export…",
        "File",
        "Ctrl+Shift+E",
        Needs::Nothing,
        "path: a glb, gltf, obj, stl or ply file; selected: only what is selected (false); \
         yUp: whether Y is up in it (what is usual); text: STL and PLY as text (false); \
         scale: metres per unit in obj, stl and ply (1)",
        export,
    )
    .quiet(),
    edit(
        "render.image",
        "Render image",
        "Render",
        "F12",
        Needs::Nothing,
        "path: a png or exr file; samples: paths per pixel (the scene's); \
         width: pixels across (the scene's); height: pixels down (the scene's)",
        render,
    )
    .quiet(),
    edit(
        "edit.undo",
        "Undo",
        "Edit",
        "Ctrl+Z",
        Needs::Undo,
        "",
        |s, _| s.step(true),
    )
    .quiet(),
    edit(
        "edit.redo",
        "Redo",
        "Edit",
        "Ctrl+Shift+Z",
        Needs::Redo,
        "",
        |s, _| s.step(false),
    )
    .quiet(),
];

fn guard(s: &Session, p: Params<'_>) -> Result<(), EngineError> {
    if s.is_unsaved() && !p.flag("discard", false)? {
        return Err("there are unsaved changes; save them, or give “discard”: true".into());
    }
    Ok(())
}

fn new(s: &mut Session, p: Params<'_>) -> Done {
    guard(s, p)?;
    let mut scene = match p.text("start")?.unwrap_or("cube") {
        "empty" => Scene::new(),
        "cube" => crate::starting(),
        name => crate::sample(name).ok_or_else(|| {
            EngineError(format!(
                "there is no start “{name}”; there are cube, empty, {}",
                crate::SAMPLES.map(|s| s.0).join(", ")
            ))
        })?,
    };
    if let Some(u) = p.unit("unit")? {
        scene.units = u;
    }
    for m in &mut scene.materials {
        m.name = s.called(&m.name);
    }
    for o in &mut scene.objects {
        o.name = s.called(&o.name);
        if let ObjectKind::Mesh(d) = &mut o.kind {
            for m in &mut d.modifiers {
                m.name = s.called(&m.name);
            }
        }
    }
    s.replace(scene, None);
    Ok(json!({ "objects": s.scene().objects.len() }))
}

fn is_own(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}

fn open(s: &mut Session, p: Params<'_>) -> Done {
    guard(s, p)?;
    let path = PathBuf::from(p.need_text("path")?);
    if is_own(&path) {
        let scene = relieve_scene::load(&path)?;
        s.replace(scene, Some(path));
    } else {
        let unit = p.unit("unit")?.unwrap_or_default();
        // glTF is in metres, whatever is said.
        let own = matches!(Format::of(&path)?, Format::Glb | Format::Gltf);
        let options = ImportOptions {
            y_up: None,
            scale: if own { 1.0 } else { unit.metres() as f32 },
        };
        let mut i = relieve_io::import(&path, &options)?;
        i.scene.units = unit;
        s.replace(i.scene, None);
        s.warnings = i.warnings;
    }
    Ok(json!({ "objects": s.scene().objects.len(), "warnings": s.warnings }))
}

fn save(s: &mut Session, p: Params<'_>) -> Done {
    let path = match p.text("path")?.filter(|t| !t.is_empty()) {
        Some(t) => {
            let path = PathBuf::from(t);
            if is_own(&path) {
                path
            } else if path.extension().is_none() {
                path.with_extension(EXTENSION)
            } else {
                return Err(EngineError(format!(
                    "documents end in .{EXTENSION}; to write another kind of file, export it"
                )));
            }
        }
        None => s
            .path
            .clone()
            .ok_or("the document has no place yet; give “path”")?,
    };
    relieve_scene::save(s.scene(), &path)?;
    s.mark_saved(path.clone());
    Ok(json!({ "path": path }))
}

/// Adds everything in `from` to `to`, with new numbers, and returns those of the objects.
fn join(to: &mut Scene, from: Scene) -> Vec<ObjectId> {
    let mut ids: HashMap<u32, u32> = HashMap::new();
    // The world stays as it is, so a picture that only lit the other one is left out.
    let used: HashSet<u32> = from.materials.iter().flat_map(|m| m.images()).collect();
    for i in from.images.into_iter().filter(|i| used.contains(&i.id)) {
        let bytes = std::sync::Arc::unwrap_or_clone(i.bytes);
        ids.insert(i.id, to.add_image(&i.name, bytes));
    }
    for mut m in from.materials {
        let old = m.id;
        for t in [
            &mut m.base_texture,
            &mut m.rough_metal_texture,
            &mut m.normal_texture,
            &mut m.emission_texture,
            &mut m.occlusion_texture,
        ] {
            *t = t.and_then(|mut t| {
                t.image = *ids.get(&t.image)?;
                Some(t)
            });
        }
        m.nodes.renumber(|i| ids.get(&i).copied());
        ids.insert(old, to.add_material(m));
    }
    let mut parents = Vec::new();
    for mut o in from.objects {
        if let Some(d) = o.mesh_mut() {
            for s in &mut d.slots {
                *s = s.and_then(|m| ids.get(&m).copied());
            }
        }
        let new = to.add(&o.name, o.kind, o.transform, None);
        if let Some(n) = to.object_mut(new) {
            n.visible = o.visible;
            n.rendered = o.rendered;
        }
        ids.insert(o.id, new);
        parents.push((new, o.parent));
    }
    for (o, p) in &parents {
        let p = p.and_then(|p| ids.get(&p).copied());
        if let Some(o) = to.object_mut(*o) {
            o.parent = p;
        }
    }
    parents.into_iter().map(|p| p.0).collect()
}

fn import(s: &mut Session, p: Params<'_>) -> Done {
    let path = PathBuf::from(p.need_text("path")?);
    let options = ImportOptions {
        y_up: p.get("yUp").map(|_| p.flag("yUp", true)).transpose()?,
        scale: p.size("scale", 1.0)?,
    };
    let (scene, warnings) = if is_own(&path) {
        (relieve_scene::load(&path)?, Vec::new())
    } else {
        let i = relieve_io::import(&path, &options)?;
        (i.scene, i.warnings)
    };
    if s.scene().objects.len() + scene.objects.len() > relieve_scene::MAX_OBJECTS {
        return Err("the scene would have too many objects".into());
    }
    let ids = join(s.scene_mut(), scene);
    let new: HashSet<ObjectId> = ids.iter().copied().collect();
    let tops: Vec<ObjectId> = s
        .scene()
        .objects
        .iter()
        .filter(|o| new.contains(&o.id) && o.parent.is_none_or(|p| !new.contains(&p)))
        .map(|o| o.id)
        .collect();
    s.set_selected(tops);
    s.warnings = warnings;
    Ok(json!({ "objects": ids, "warnings": s.warnings }))
}

fn export(s: &mut Session, p: Params<'_>) -> Done {
    let path = PathBuf::from(p.need_text("path")?);
    let only = if p.flag("selected", false)? {
        s.selected().to_vec()
    } else {
        Vec::new()
    };
    if only.is_empty() && p.flag("selected", false)? {
        return Err("nothing is selected".into());
    }
    let options = ExportOptions {
        y_up: p.get("yUp").map(|_| p.flag("yUp", true)).transpose()?,
        text: p.flag("text", false)?,
        scale: p.size("scale", 1.0)?,
        only,
    };
    let files = relieve_io::export(s.scene(), &path, &options)?;
    s.warnings = flattened(s.scene(), &path, &options.only);
    Ok(json!({ "files": files, "warnings": s.warnings }))
}

/// Says which materials lost their nodes in a file that has materials but no nodes.
fn flattened(scene: &Scene, path: &Path, only: &[ObjectId]) -> Vec<String> {
    let ending = path.extension().unwrap_or_default().to_ascii_lowercase();
    if !["glb", "gltf", "obj"].iter().any(|e| ending == *e) {
        return Vec::new();
    }
    let sent = |o: &&Object| only.is_empty() || only.contains(&o.id);
    let used: BTreeSet<MaterialId> = (scene.objects.iter().filter(sent))
        .filter_map(Object::mesh)
        .flat_map(|d| d.slots.iter().flatten().copied())
        .collect();
    let lost = used.iter().filter_map(|id| scene.material(*id));
    lost.filter(|m| !m.nodes.surface.is_empty())
        .map(|m| format!("“{}” was written without what its nodes make", m.name))
        .collect()
}

fn render(s: &mut Session, p: Params<'_>) -> Done {
    let path = PathBuf::from(p.need_text("path")?);
    let ending = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    let exr = match ending.as_deref() {
        Some("png") => false,
        Some("exr") => true,
        _ => return Err("the picture must be a .png or .exr file".into()),
    };
    let mut scene = s.scene().clone();
    let r = &mut scene.render;
    r.samples = p.count("samples", r.samples, 1, 65_536)?;
    r.width = p.count("width", r.width, 1, 16_384)?;
    r.height = p.count("height", r.height, 1, 16_384)?;
    let started = std::time::Instant::now();
    let film = relieve_render::render(&scene, &AtomicBool::new(false), |_, _| {})?;
    let bytes = if exr {
        relieve_render::encode_exr(&film, &scene.render)?
    } else {
        relieve_render::encode_png(&film, &scene.render)?
    };
    relieve_scene::write_atomic(&path, &bytes)
        .map_err(|e| EngineError(format!("{}: {e}", path.display())))?;
    Ok(json!({
        "path": path, "width": film.width, "height": film.height, "samples": film.passes,
        "seconds": started.elapsed().as_secs_f32()
    }))
}
