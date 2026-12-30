// SPDX-License-Identifier: MIT OR Apache-2.0
//! Writing glTF 2.0.

use crate::gltf_read::LUMENS;
use crate::util::{chosen, picture_files, turn_normals, used_materials, y_to_z};
use crate::{bad, ExportOptions, IoError, Output};
use glam::{Mat4, Vec2, Vec3};
use relieve_mesh::Mesh;
use relieve_scene::{
    AlphaMode, Camera, CameraKind, Evaluator, Light, LightKind, Material, ObjectId, ObjectKind,
    Scene, Texture, Wrap,
};
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashMap};
use std::f32::consts::TAU;
use std::sync::Arc;

#[derive(Default)]
struct Writer {
    blob: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    textures: Vec<Value>,
    samplers: Vec<Value>,
    used: BTreeSet<&'static str>,
}

impl Writer {
    fn view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        while !self.blob.len().is_multiple_of(4) {
            self.blob.push(0);
        }
        let mut v = json!({
            "buffer": 0, "byteOffset": self.blob.len(), "byteLength": bytes.len()
        });
        if let Some(t) = target {
            v["target"] = json!(t);
        }
        self.blob.extend_from_slice(bytes);
        self.views.push(v);
        self.views.len() - 1
    }

    fn floats<const N: usize>(&mut self, v: &[[f32; N]], limits: bool) -> usize {
        let bytes: Vec<u8> = v.iter().flatten().flat_map(|f| f.to_le_bytes()).collect();
        let view = self.view(&bytes, Some(34962));
        let mut a = json!({
            "bufferView": view, "componentType": 5126, "count": v.len(), "type": format!("VEC{N}")
        });
        if limits {
            let by = |pick: fn(f32, f32) -> f32| -> Vec<f32> {
                (0..N)
                    .map(|k| v.iter().map(|p| p[k]).reduce(pick).unwrap_or(0.0))
                    .collect()
            };
            a["min"] = json!(by(f32::min));
            a["max"] = json!(by(f32::max));
        }
        self.accessors.push(a);
        self.accessors.len() - 1
    }

    fn indices(&mut self, v: &[u32], small: bool) -> usize {
        let bytes: Vec<u8> = if small {
            v.iter().flat_map(|i| (*i as u16).to_le_bytes()).collect()
        } else {
            v.iter().flat_map(|i| i.to_le_bytes()).collect()
        };
        let view = self.view(&bytes, Some(34963));
        self.accessors.push(json!({
            "bufferView": view, "componentType": if small { 5123 } else { 5125 },
            "count": v.len(), "type": "SCALAR"
        }));
        self.accessors.len() - 1
    }

    /// The primitives of a mesh, one per slot in use. `materials` is where each slot's is.
    fn mesh(&mut self, mesh: &Mesh, angle: f32, materials: &[Option<usize>]) -> Vec<Value> {
        let turn = y_to_z().inverse();
        let mut normals = mesh.corner_normals(angle);
        turn_normals(&mut normals, turn);
        let mut out = Vec::new();
        let slots: BTreeSet<u16> = (0..mesh.face_count()).map(|f| mesh.material(f)).collect();
        for slot in slots {
            let mut known: HashMap<[u32; 8], u32> = HashMap::new();
            let (mut at, mut ns, mut uvs) = (Vec::new(), Vec::new(), Vec::new());
            let mut ids = Vec::new();
            for f in (0..mesh.face_count()).filter(|f| mesh.material(*f) == slot) {
                let r = mesh.range(f);
                mesh.triangles_of(f, |t| {
                    for i in t {
                        let c = r.start + i;
                        let p = turn.transform_point3(mesh.positions()[mesh.corners()[c] as usize]);
                        let n = normals.get(c).copied().unwrap_or(Vec3::Y);
                        let n = if n == Vec3::ZERO { Vec3::Y } else { n };
                        let u = mesh.uvs().get(c).copied().unwrap_or_default();
                        let key = [p.x, p.y, p.z, n.x, n.y, n.z, u.x, u.y].map(f32::to_bits);
                        ids.push(*known.entry(key).or_insert_with(|| {
                            at.push(p.to_array());
                            ns.push(n.to_array());
                            uvs.push([u.x, 1.0 - u.y]);
                            (at.len() - 1) as u32
                        }));
                    }
                });
            }
            if ids.is_empty() {
                continue;
            }
            let mut attributes = json!({
                "POSITION": self.floats(&at, true), "NORMAL": self.floats(&ns, false)
            });
            if mesh.has_uvs() {
                attributes["TEXCOORD_0"] = json!(self.floats(&uvs, false));
            }
            let mut p = json!({
                "attributes": attributes, "indices": self.indices(&ids, at.len() < 65535)
            });
            // Faces past the last slot use the last one.
            let slot = (slot as usize).min(materials.len().saturating_sub(1));
            if let Some(Some(m)) = materials.get(slot) {
                p["material"] = json!(m);
            }
            out.push(p);
        }
        out
    }

    fn texture(&mut self, t: &Texture, images: &HashMap<u32, usize>) -> Option<Value> {
        let source = images.get(&t.image)?;
        let wrap = |w: Wrap| match w {
            Wrap::Repeat => 10497,
            Wrap::Mirror => 33648,
            Wrap::Clamp => 33071,
        };
        let (mag, min) = if t.nearest {
            (9728, 9984)
        } else {
            (9729, 9987)
        };
        let sampler = json!({
            "wrapS": wrap(t.wrap[0]), "wrapT": wrap(t.wrap[1]),
            "magFilter": mag, "minFilter": min
        });
        let sampler = place(&mut self.samplers, sampler);
        let i = place(
            &mut self.textures,
            json!({ "source": source, "sampler": sampler }),
        );
        let mut out = json!({ "index": i });
        if t.offset != Vec2::ZERO || t.scale != Vec2::ONE || t.rotation != 0.0 {
            // The other way round from reading it.
            let turn = -t.rotation;
            let (sin, cos) = turn.sin_cos();
            let o = [
                t.offset.x + sin * t.scale.y,
                1.0 - cos * t.scale.y - t.offset.y,
            ];
            self.used.insert("KHR_texture_transform");
            out["extensions"] = json!({ "KHR_texture_transform": {
                "offset": o, "scale": t.scale.to_array(), "rotation": turn
            }});
        }
        Some(out)
    }

    fn material(&mut self, m: &Material, images: &HashMap<u32, usize>) -> Value {
        let c = m.base_color;
        let mut pbr = json!({
            "baseColorFactor": [c.x, c.y, c.z, m.alpha],
            "metallicFactor": m.metallic, "roughnessFactor": m.roughness
        });
        let mut out = json!({ "name": m.name, "doubleSided": m.double_sided });
        if let Some(t) = m.base_texture.and_then(|t| self.texture(&t, images)) {
            pbr["baseColorTexture"] = t;
        }
        if let Some(t) = m.rough_metal_texture.and_then(|t| self.texture(&t, images)) {
            pbr["metallicRoughnessTexture"] = t;
        }
        out["pbrMetallicRoughness"] = pbr;
        if let Some(mut t) = m.normal_texture.and_then(|t| self.texture(&t, images)) {
            t["scale"] = json!(m.normal_strength);
            out["normalTexture"] = t;
        }
        if let Some(t) = m.occlusion_texture.and_then(|t| self.texture(&t, images)) {
            out["occlusionTexture"] = t;
        }
        if let Some(t) = m.emission_texture.and_then(|t| self.texture(&t, images)) {
            out["emissiveTexture"] = t;
        }
        // The colour of emission may not pass 1; the rest goes into its strength.
        let over = m.emission.max_element().max(1.0);
        let e = m.emission / over;
        if e != Vec3::ZERO {
            out["emissiveFactor"] = json!(e.to_array());
        }
        match m.alpha_mode {
            AlphaMode::Opaque => {}
            AlphaMode::Mask(c) => {
                out["alphaMode"] = json!("MASK");
                out["alphaCutoff"] = json!(c);
            }
            AlphaMode::Blend => out["alphaMode"] = json!("BLEND"),
        }
        let mut ext = Map::new();
        let mut add = |name: &'static str, v: Value| {
            self.used.insert(name);
            ext.insert(name.into(), v);
        };
        let strength = m.emission_strength * over;
        if e != Vec3::ZERO && strength != 1.0 {
            add(
                "KHR_materials_emissive_strength",
                json!({ "emissiveStrength": strength }),
            );
        }
        if m.ior != 1.5 {
            add("KHR_materials_ior", json!({ "ior": m.ior }));
        }
        if m.transmission > 0.0 {
            add(
                "KHR_materials_transmission",
                json!({ "transmissionFactor": m.transmission }),
            );
            // Without this it would be a pane. How thick it is only helps programs that do not
            // follow light through it, and is not known here.
            if !m.thin {
                let mut v = json!({ "thicknessFactor": if m.depth > 0.0 { m.depth } else { 0.1 } });
                if m.depth > 0.0 {
                    v["attenuationDistance"] = json!(m.depth);
                    v["attenuationColor"] = json!(m.depth_color.to_array());
                }
                add("KHR_materials_volume", v);
                // An inside needs a closed surface, which is seen from both sides anyway.
                out["doubleSided"] = json!(false);
            }
        }
        if m.coat > 0.0 {
            add(
                "KHR_materials_clearcoat",
                json!({
                    "clearcoatFactor": m.coat, "clearcoatRoughnessFactor": m.coat_roughness
                }),
            );
        }
        if m.sheen != Vec3::ZERO {
            add(
                "KHR_materials_sheen",
                json!({
                    "sheenColorFactor": m.sheen.to_array(),
                    "sheenRoughnessFactor": m.sheen_roughness
                }),
            );
        }
        if !ext.is_empty() {
            out["extensions"] = Value::Object(ext);
        }
        out
    }
}

/// Where `v` is in `list`, adding it if it is not there.
fn place(list: &mut Vec<Value>, v: Value) -> usize {
    list.iter().position(|w| *w == v).unwrap_or_else(|| {
        list.push(v);
        list.len() - 1
    })
}

fn camera(c: &Camera, scene: &Scene) -> Value {
    let (w, h) = (scene.render.width as f32, scene.render.height as f32);
    let half = c.half_extent(w, h);
    match c.kind {
        CameraKind::Perspective { .. } => json!({ "type": "perspective", "perspective": {
            "yfov": half.y.atan() * 2.0, "aspectRatio": w / h.max(1.0),
            "znear": c.near.max(1e-4), "zfar": c.far
        }}),
        CameraKind::Orthographic { .. } => json!({ "type": "orthographic", "orthographic": {
            "xmag": half.x, "ymag": half.y, "znear": c.near, "zfar": c.far
        }}),
    }
}

fn light(name: &str, l: &Light) -> Value {
    let c = l.color.clamp(Vec3::ZERO, Vec3::ONE).to_array();
    let mut v = json!({ "name": name, "color": c });
    v["intensity"] = json!(match l.kind {
        LightKind::Sun { .. } => l.power * LUMENS,
        // Seen from in front, a flat light is as bright as a ball with four times its power.
        LightKind::Area { .. } => l.power * LUMENS / (TAU * 0.5),
        _ => l.power * LUMENS / (2.0 * TAU),
    });
    v["type"] = json!(match l.kind {
        LightKind::Sun { .. } => "directional",
        LightKind::Spot { .. } => "spot",
        _ => "point",
    });
    if let LightKind::Spot { angle, blend, .. } = l.kind {
        let outer = (angle.to_radians() * 0.5).clamp(0.01, TAU / 4.0);
        let inner = (outer * (1.0 - blend)).clamp(0.0, outer - 1e-3);
        v["spot"] = json!({ "innerConeAngle": inner, "outerConeAngle": outer });
    }
    v
}

pub(crate) fn write(
    scene: &Scene,
    name: &str,
    binary: bool,
    options: &ExportOptions,
) -> Result<Vec<Output>, IoError> {
    let mut w = Writer::default();
    let list: Vec<_> = chosen(scene, options).collect();
    if list.is_empty() {
        return bad("there is nothing to write");
    }
    let (materials, slot_of) = used_materials(scene, list.iter().copied());
    let mut pictures: Vec<u32> = Vec::new();
    for t in materials.iter().flat_map(|m| m.textures()) {
        if !pictures.contains(&t.image) {
            pictures.push(t.image);
        }
    }
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    let files = picture_files(scene, &pictures);
    let mut images = Vec::new();
    let mut image_at = HashMap::new();
    let mut beside: Vec<Output> = Vec::new();
    for (id, file) in files {
        let Some(img) = scene.image(id) else { continue };
        let Some(mime) = img.mime() else { continue };
        image_at.insert(id, images.len());
        images.push(if binary {
            json!({ "name": img.name, "mimeType": mime, "bufferView": w.view(&img.bytes, None) })
        } else {
            let file = format!("{stem}_{file}");
            beside.push((file.clone(), img.bytes.to_vec()));
            json!({ "name": img.name, "uri": encode(&file) })
        });
    }
    let materials: Vec<Value> = materials.iter().map(|m| w.material(m, &image_at)).collect();

    let at: HashMap<ObjectId, usize> = list.iter().enumerate().map(|(i, o)| (o.id, i)).collect();
    let places = scene.matrices();
    let up = y_to_z();
    let looks = |k: &ObjectKind| matches!(k, ObjectKind::Camera(_) | ObjectKind::Light(_));
    // The file's place of an object: turned to Y up, and what it holds turned with it unless it
    // is a camera or a light.
    let world = |id: ObjectId, k: &ObjectKind| {
        let m = up.inverse() * places.get(&id).copied().unwrap_or_default();
        if looks(k) {
            m
        } else {
            m * up
        }
    };
    let mut ev = Evaluator::default();
    type Key = (*const Mesh, Vec<Option<usize>>, u32);
    let mut known: HashMap<Key, Option<usize>> = HashMap::new();
    let mut held: Vec<Arc<Mesh>> = Vec::new();
    let (mut meshes, mut cameras, mut lights) = (Vec::new(), Vec::new(), Vec::new());
    let mut nodes: Vec<Value> = Vec::new();
    let mut roots = Vec::new();
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); list.len()];
    for (i, o) in list.iter().enumerate() {
        let mut n = json!({ "name": o.name });
        let parent = o.parent.and_then(|p| at.get(&p).copied());
        let own = world(o.id, &o.kind);
        let base = parent.map_or(Mat4::IDENTITY, |p| world(list[p].id, &list[p].kind));
        let local = base.inverse() * own;
        if !local.is_finite() {
            return bad(format!(
                "“{}” or what it hangs from has no size, so its place cannot be written",
                o.name
            ));
        }
        let (s, r, t) = local.to_scale_rotation_translation();
        let whole = Mat4::from_scale_rotation_translation(s, r, t);
        if !r.is_finite() || !whole.abs_diff_eq(local, 1e-4 * (1.0 + t.abs().max_element())) {
            n["matrix"] = json!(local.to_cols_array());
        } else {
            if t != Vec3::ZERO {
                n["translation"] = json!(t.to_array());
            }
            if !r.is_near_identity() {
                n["rotation"] = json!(r.normalize().to_array());
            }
            if !s.abs_diff_eq(Vec3::ONE, 1e-6) {
                n["scale"] = json!(s.to_array());
            }
        }
        match &o.kind {
            ObjectKind::Mesh(d) => {
                let mesh = ev.get(scene, o.id, d).mesh.clone();
                let slots: Vec<Option<usize>> = d
                    .slots
                    .iter()
                    .map(|s| s.and_then(|s| slot_of.get(&s).copied()))
                    .collect();
                let key = (Arc::as_ptr(&mesh), slots, d.smooth_angle.to_bits());
                let m = known.entry(key).or_insert_with_key(|k| {
                    // Kept, so that no other mesh takes its address.
                    held.push(mesh.clone());
                    let p = w.mesh(&mesh, d.smooth_angle.to_radians(), &k.1);
                    (!p.is_empty()).then(|| {
                        meshes.push(json!({ "name": o.name, "primitives": p }));
                        meshes.len() - 1
                    })
                });
                if let Some(m) = m {
                    n["mesh"] = json!(m);
                }
            }
            ObjectKind::Camera(c) => {
                n["camera"] = json!(cameras.len());
                cameras.push(camera(c, scene));
            }
            ObjectKind::Light(l) => {
                w.used.insert("KHR_lights_punctual");
                n["extensions"] = json!({ "KHR_lights_punctual": { "light": lights.len() } });
                lights.push(light(&o.name, l));
            }
            ObjectKind::Empty => {}
        }
        nodes.push(n);
        match parent {
            Some(p) => children[p].push(i),
            None => roots.push(i),
        }
    }
    for (n, c) in nodes.iter_mut().zip(children) {
        if !c.is_empty() {
            n["children"] = json!(c);
        }
    }
    // Says where it came from, for the apps of Nodalia; others pass it by.
    for i in &roots {
        if let Some(n) = nodes.get_mut(*i) {
            n["extras"] = json!({ "nodalia": {
                "source_app": "relieve", "source_version": env!("CARGO_PKG_VERSION")
            } });
        }
    }
    let mut root = json!({
        "asset": { "version": "2.0", "generator": concat!("Relieve ", env!("CARGO_PKG_VERSION")) },
        "scene": 0, "scenes": [{ "nodes": roots }], "nodes": nodes
    });
    if !lights.is_empty() {
        root["extensions"] = json!({ "KHR_lights_punctual": { "lights": lights } });
    }
    let used: Vec<Value> = w.used.iter().map(|u| json!(u)).collect();
    // The format does not allow empty lists.
    for (name, v) in [
        ("meshes", meshes),
        ("cameras", cameras),
        ("materials", materials),
        ("textures", w.textures),
        ("samplers", w.samplers),
        ("images", images),
        ("bufferViews", w.views),
        ("accessors", w.accessors),
        ("extensionsUsed", used),
    ] {
        if !v.is_empty() {
            root[name] = Value::Array(v);
        }
    }
    while !w.blob.len().is_multiple_of(4) {
        w.blob.push(0);
    }
    let mut out = Vec::new();
    if !w.blob.is_empty() {
        let mut b = json!({ "byteLength": w.blob.len() });
        if !binary {
            b["uri"] = json!(encode(&format!("{stem}.bin")));
        }
        root["buffers"] = json!([b]);
    }
    if !binary {
        let text = serde_json::to_vec_pretty(&root).map_err(|e| IoError::Bad(e.to_string()))?;
        out.push((name.to_owned(), text));
        if !w.blob.is_empty() {
            out.push((format!("{stem}.bin"), w.blob));
        }
        out.extend(beside);
        return Ok(out);
    }
    let mut text = serde_json::to_vec(&root).map_err(|e| IoError::Bad(e.to_string()))?;
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    let blob = (!w.blob.is_empty()).then_some(w.blob);
    let total = 12 + 8 + text.len() + blob.as_ref().map_or(0, |b| 8 + b.len());
    let Ok(total) = u32::try_from(total) else {
        return bad("the scene is too big for a GLB file (4 GB); write a .gltf");
    };
    let mut file = Vec::with_capacity(total as usize);
    file.extend(b"glTF");
    file.extend(2u32.to_le_bytes());
    file.extend(total.to_le_bytes());
    file.extend((text.len() as u32).to_le_bytes());
    file.extend(b"JSON");
    file.extend(text);
    if let Some(b) = blob {
        file.extend((b.len() as u32).to_le_bytes());
        file.extend(b"BIN\0");
        file.extend(b);
    }
    out.push((name.to_owned(), file));
    Ok(out)
}

/// A file name as part of a URI.
fn encode(name: &str) -> String {
    let mut out = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
