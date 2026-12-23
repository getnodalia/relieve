// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reading glTF 2.0, as JSON or in its binary container.

use crate::util::{base64, turn_normals, y_to_z, Builder, Corner};
use crate::{bad, Beside, Import, IoError};
use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use relieve_mesh::Mesh;
use relieve_scene::{
    AlphaMode, Camera, CameraKind, ImageId, Light, LightKind, Material, MaterialId, MeshData,
    ObjectId, ObjectKind, Scene, Texture, Transform, Wrap,
};
use serde_json::Value;
use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};
use std::f32::consts::TAU;
use std::sync::Arc;

/// Lumens per watt, as glTF's lights are converted by common agreement.
pub(crate) const LUMENS: f32 = 683.0;
/// Most vertices all the primitives of a file may name.
const MAX_ELEMENTS: usize = 48_000_000;

const READS: [&str; 11] = [
    "KHR_lights_punctual",
    "KHR_materials_clearcoat",
    "KHR_materials_sheen",
    "KHR_materials_volume",
    "KHR_materials_emissive_strength",
    "KHR_materials_ior",
    "KHR_materials_transmission",
    "KHR_materials_unlit",
    "KHR_texture_transform",
    "KHR_mesh_quantization",
    "KHR_materials_pbrSpecularGlossiness",
];

/// A mesh and the material of the file in each of its slots.
type Slotted = (Mesh, Vec<Option<usize>>);

struct File<'a> {
    json: Value,
    buffers: Vec<Vec<u8>>,
    beside: &'a Beside<'a>,
    warnings: BTreeSet<String>,
}

/// `null` for what is not there, so that a chain of names needs no checks.
fn list<'v>(v: &'v Value, name: &str) -> &'v [Value] {
    v[name].as_array().map_or(&[], |a| a)
}

fn index(v: &Value) -> Option<usize> {
    v.as_u64().and_then(|n| usize::try_from(n).ok())
}

fn float(v: &Value) -> Option<f32> {
    v.as_f64().map(|n| n as f32).filter(|n| n.is_finite())
}

fn floats<const N: usize>(v: &Value) -> Option<[f32; N]> {
    let a = v.as_array().filter(|a| a.len() == N)?;
    let mut out = [0.0; N];
    for (o, v) in out.iter_mut().zip(a) {
        *o = float(v)?;
    }
    Some(out)
}

pub(crate) fn read(b: &[u8], scale: f32, beside: &Beside<'_>) -> Result<Import, IoError> {
    let (json, own) = split(b)?;
    let json: Value = serde_json::from_slice(json)
        .map_err(|e| IoError::Bad(format!("the glTF is not sound JSON: {e}")))?;
    let version = json["asset"]["version"].as_str().unwrap_or("");
    if !version.starts_with("2.") {
        return bad(format!("glTF {version} is not supported; version 2.0 is"));
    }
    for e in list(&json, "extensionsRequired") {
        let e = e.as_str().unwrap_or("");
        if !READS.contains(&e) {
            return bad(format!(
                "the file needs {e}, which Relieve does not read yet"
            ));
        }
    }
    let mut f = File {
        json,
        buffers: Vec::new(),
        beside,
        warnings: BTreeSet::new(),
    };
    for (i, b) in list(&f.json, "buffers").iter().enumerate() {
        let data = match b["uri"].as_str() {
            Some(uri) => fetch(uri, beside).map_err(IoError::Bad)?,
            None if i == 0 => own.unwrap_or_default().to_vec(),
            None => return bad(format!("buffer {i} has no data")),
        };
        if index(&b["byteLength"]).is_some_and(|n| data.len() < n) {
            return bad(format!("buffer {i} is cut short"));
        }
        f.buffers.push(data);
    }
    for e in list(&f.json, "extensionsUsed") {
        let e = e.as_str().unwrap_or("");
        if !READS.contains(&e) {
            f.warnings.insert(format!("{e} was left out"));
        }
    }
    for (what, name) in [("animations", "animations"), ("skins", "skeletons")] {
        if !list(&f.json, what).is_empty() {
            f.warnings
                .insert(format!("{name} are not supported yet and were left out"));
        }
    }
    let mut scene = Scene::new();
    let materials = f.materials(&mut scene);
    f.nodes(&mut scene, &materials, scale)?;
    if scene.objects.is_empty() {
        return bad("the glTF scene is empty");
    }
    Ok(Import {
        scene,
        warnings: f.warnings.into_iter().collect(),
    })
}

/// The JSON and the binary part of a file in either form.
fn split(b: &[u8]) -> Result<(&[u8], Option<&[u8]>), IoError> {
    if !b.starts_with(b"glTF") {
        return Ok((b, None));
    }
    let word = |at: usize| -> Option<usize> {
        Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize)
    };
    if word(4) != Some(2) {
        return bad("only version 2 of the GLB container is supported");
    }
    let (mut json, mut bin) = (None, None);
    let mut at = 12;
    while let (Some(len), Some(kind)) = (word(at), word(at + 4)) {
        let Some(part) = b.get(at + 8..(at + 8).saturating_add(len)) else {
            return bad("the GLB file is cut short");
        };
        match kind {
            0x4e4f_534a if json.is_none() => json = Some(part),
            0x004e_4942 if bin.is_none() => bin = Some(part),
            _ => {}
        }
        at += 8 + len.next_multiple_of(4);
    }
    match json {
        Some(j) => Ok((j, bin)),
        None => bad("the GLB file has no scene"),
    }
}

/// The data of a URI: in it, or in a file beside this one.
fn fetch(uri: &str, beside: &Beside<'_>) -> Result<Vec<u8>, String> {
    if let Some(data) = uri.strip_prefix("data:") {
        let (_, text) = data
            .split_once(";base64,")
            .ok_or("only base64 data URIs are supported")?;
        return base64(text).ok_or_else(|| "a data URI is broken".into());
    }
    // Names are percent-encoded.
    let b = uri.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%')
            .then(|| b.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    beside(&String::from_utf8_lossy(&out))
}

fn size_of(component: u64) -> Option<usize> {
    Some(match component {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        _ => return None,
    })
}

impl File<'_> {
    fn view(&self, i: usize) -> Option<(&[u8], usize)> {
        let v = &list(&self.json, "bufferViews").get(i)?;
        let b = self.buffers.get(index(&v["buffer"])?)?;
        let from = index(&v["byteOffset"]).unwrap_or(0);
        let part = b.get(from..from.checked_add(index(&v["byteLength"])?)?)?;
        Some((part, index(&v["byteStride"]).unwrap_or(0)))
    }

    /// The numbers of an accessor, `width` per item.
    fn accessor(&self, i: usize, width: usize) -> Result<Vec<f32>, IoError> {
        self.numbers(i, width, false)
            .map(|v| v.into_iter().map(|n| n as f32).collect())
    }

    fn numbers(&self, i: usize, width: usize, whole: bool) -> Result<Vec<f64>, IoError> {
        let broken = || IoError::Bad(format!("accessor {i} is broken"));
        let a = list(&self.json, "accessors").get(i).ok_or_else(broken)?;
        let count = index(&a["count"]).ok_or_else(broken)?;
        let have = match a["type"].as_str() {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") => 4,
            _ => return Err(broken()),
        };
        if have != width || count > MAX_ELEMENTS {
            return Err(broken());
        }
        let kind = a["componentType"].as_u64().ok_or_else(broken)?;
        let size = size_of(kind).ok_or_else(broken)?;
        let normalized = a["normalized"].as_bool().unwrap_or(false) && !whole;
        let item = size * width;
        let mut out = match index(&a["bufferView"]) {
            Some(v) => {
                let (data, stride) = self.view(v).ok_or_else(broken)?;
                let from = index(&a["byteOffset"]).unwrap_or(0);
                let data = data.get(from..).ok_or_else(broken)?;
                unpack(data, count, width, kind, normalized, stride.max(item)).ok_or_else(broken)?
            }
            // Nothing given means zeros, which must not cost more than the file.
            None if a["sparse"].is_object() || count < 1 << 20 => vec![0.0; count * width],
            None => return Err(broken()),
        };
        let s = &a["sparse"];
        if s.is_object() {
            let n = index(&s["count"]).ok_or_else(broken)?;
            let part = |p: &Value| -> Option<&[u8]> {
                let (d, _) = self.view(index(&p["bufferView"])?)?;
                d.get(index(&p["byteOffset"]).unwrap_or(0)..)
            };
            let ik = s["indices"]["componentType"].as_u64().ok_or_else(broken)?;
            let is = size_of(ik).ok_or_else(broken)?;
            let places = part(&s["indices"])
                .and_then(|d| unpack(d, n, 1, ik, false, is))
                .ok_or_else(broken)?;
            let values = part(&s["values"])
                .and_then(|d| unpack(d, n, width, kind, normalized, item))
                .ok_or_else(broken)?;
            for (p, v) in places.iter().zip(values.chunks(width)) {
                let at = *p as usize * width;
                out.get_mut(at..at + width)
                    .ok_or_else(broken)?
                    .copy_from_slice(v);
            }
        }
        Ok(out)
    }

    fn texture(&mut self, t: &Value, images: &[Option<ImageId>]) -> Option<Texture> {
        let tex = list(&self.json, "textures").get(index(&t["index"])?)?;
        let sampler = index(&tex["sampler"]).and_then(|s| list(&self.json, "samplers").get(s));
        let wrap = |name: &str| match sampler.and_then(|s| s[name].as_u64()) {
            Some(33071) => Wrap::Clamp,
            Some(33648) => Wrap::Mirror,
            _ => Wrap::Repeat,
        };
        let mut out = Texture {
            wrap: [wrap("wrapS"), wrap("wrapT")],
            nearest: sampler.and_then(|s| s["magFilter"].as_u64()) == Some(9728),
            ..Texture::default()
        };
        let image = images.get(index(&tex["source"])?).copied().flatten()?;
        out.image = image;
        let x = &t["extensions"]["KHR_texture_transform"];
        let set = index(&x["texCoord"]).or(index(&t["texCoord"])).unwrap_or(0);
        if x.is_object() {
            // The file measures down from the top of the picture, and Relieve up from its foot.
            let o = floats::<2>(&x["offset"]).unwrap_or_default();
            let s = floats::<2>(&x["scale"]).unwrap_or([1.0; 2]);
            let turn = float(&x["rotation"]).unwrap_or(0.0);
            let (sin, cos) = turn.sin_cos();
            out.scale = Vec2::from(s);
            out.rotation = -turn;
            out.offset = Vec2::new(o[0] - sin * s[1], 1.0 - cos * s[1] - o[1]);
        }
        if set != 0 {
            self.warnings.insert(
                "a picture uses a second set of texture coordinates; the first one is used".into(),
            );
        }
        Some(out)
    }

    fn materials(&mut self, scene: &mut Scene) -> Vec<MaterialId> {
        let mut images = Vec::new();
        for (i, img) in list(&self.json, "images").iter().enumerate() {
            let data = match (img["uri"].as_str(), index(&img["bufferView"])) {
                (Some(uri), _) => fetch(uri, self.beside),
                (_, Some(v)) => self
                    .view(v)
                    .map(|(d, _)| d.to_vec())
                    .ok_or_else(|| "its data is missing".to_owned()),
                _ => Err("it has no data".into()),
            };
            let uri = img["uri"].as_str().filter(|u| !u.starts_with("data:"));
            let name = img["name"]
                .as_str()
                .or(uri.and_then(|u| u.rsplit('/').next()))
                .filter(|n| !n.is_empty())
                .map_or_else(|| format!("Image {}", i + 1), str::to_owned);
            let data = data.and_then(|bytes| {
                let test = relieve_scene::Image {
                    id: 0,
                    name: name.clone(),
                    bytes: Arc::new(bytes),
                };
                if test.mime().is_some() {
                    Ok(Arc::unwrap_or_clone(test.bytes))
                } else {
                    Err("it is neither PNG nor JPEG".into())
                }
            });
            images.push(match data {
                Ok(b) => Some(scene.add_image(&name, b)),
                Err(e) => {
                    self.warnings
                        .insert(format!("the picture “{name}” was left out: {e}"));
                    None
                }
            });
        }
        let mut out = Vec::new();
        for m in list(&self.json, "materials").to_vec() {
            let pbr = &m["pbrMetallicRoughness"];
            let ext = &m["extensions"];
            let mut c = floats::<4>(&pbr["baseColorFactor"]).unwrap_or([1.0; 4]);
            let coat = &ext["KHR_materials_clearcoat"];
            let sheen = &ext["KHR_materials_sheen"];
            let volume = &ext["KHR_materials_volume"];
            let transmission =
                float(&ext["KHR_materials_transmission"]["transmissionFactor"]).unwrap_or(0.0);
            for (of, what) in [
                (&coat["clearcoatTexture"], "varnish"),
                (&coat["clearcoatRoughnessTexture"], "varnish"),
                (&coat["clearcoatNormalTexture"], "varnish"),
                (&sheen["sheenColorTexture"], "sheen"),
                (&sheen["sheenRoughnessTexture"], "sheen"),
                (&volume["thicknessTexture"], "thickness"),
            ] {
                if of.is_object() {
                    self.warnings.insert(format!(
                        "pictures of the {what} of a material are not supported and were left out"
                    ));
                }
            }
            let mut n = Material {
                name: m["name"].as_str().unwrap_or("").to_owned(),
                metallic: float(&pbr["metallicFactor"]).unwrap_or(1.0),
                roughness: float(&pbr["roughnessFactor"]).unwrap_or(1.0),
                ior: float(&ext["KHR_materials_ior"]["ior"]).unwrap_or(1.5),
                transmission,
                // glTF takes glass for a pane unless it says that it has an inside.
                thin: transmission > 0.0 && float(&volume["thicknessFactor"]).unwrap_or(0.0) <= 0.0,
                depth: float(&volume["attenuationDistance"]).unwrap_or(0.0),
                depth_color: Vec3::from(
                    floats::<3>(&volume["attenuationColor"]).unwrap_or([1.0; 3]),
                ),
                coat: float(&coat["clearcoatFactor"]).unwrap_or(0.0),
                coat_roughness: float(&coat["clearcoatRoughnessFactor"]).unwrap_or(0.0),
                sheen: Vec3::from(floats::<3>(&sheen["sheenColorFactor"]).unwrap_or_default()),
                sheen_roughness: float(&sheen["sheenRoughnessFactor"]).unwrap_or(0.0),
                emission: Vec3::from(floats::<3>(&m["emissiveFactor"]).unwrap_or_default()),
                emission_strength: float(
                    &ext["KHR_materials_emissive_strength"]["emissiveStrength"],
                )
                .unwrap_or(1.0),
                double_sided: m["doubleSided"].as_bool().unwrap_or(false),
                base_texture: self.texture(&pbr["baseColorTexture"], &images),
                rough_metal_texture: self.texture(&pbr["metallicRoughnessTexture"], &images),
                normal_texture: self.texture(&m["normalTexture"], &images),
                normal_strength: float(&m["normalTexture"]["scale"]).unwrap_or(1.0),
                emission_texture: self.texture(&m["emissiveTexture"], &images),
                occlusion_texture: self.texture(&m["occlusionTexture"], &images),
                ..Material::default()
            };
            let old = &ext["KHR_materials_pbrSpecularGlossiness"];
            if old.is_object() && !pbr.is_object() {
                c = floats::<4>(&old["diffuseFactor"]).unwrap_or([1.0; 4]);
                n.metallic = 0.0;
                n.roughness = 1.0 - float(&old["glossinessFactor"]).unwrap_or(1.0);
                n.base_texture = self.texture(&old["diffuseTexture"], &images);
                self.warnings
                    .insert("an old specular material was turned into its nearest".into());
            }
            n.base_color = Vec3::new(c[0], c[1], c[2]);
            n.alpha = c[3];
            n.alpha_mode = match m["alphaMode"].as_str() {
                Some("MASK") => AlphaMode::Mask(float(&m["alphaCutoff"]).unwrap_or(0.5)),
                Some("BLEND") => AlphaMode::Blend,
                _ => AlphaMode::Opaque,
            };
            if ext["KHR_materials_unlit"].is_object() {
                // Shines with its own colour and takes no light.
                n.emission = n.base_color;
                n.emission_texture = n.base_texture;
                n.emission_strength = 1.0;
                n.metallic = 0.0;
                n.roughness = 1.0;
                if n.alpha_mode == AlphaMode::Opaque {
                    n.base_color = Vec3::ZERO;
                    n.base_texture = None;
                }
            }
            out.push(scene.add_material(n));
        }
        out
    }

    /// Mesh `i` as one mesh with a slot per primitive's material.
    fn mesh(&mut self, i: usize) -> Result<Option<Slotted>, IoError> {
        let Some(m) = list(&self.json, "meshes").get(i).cloned() else {
            return bad(format!("mesh {i} is not there"));
        };
        let mut out = Builder::default();
        let mut slots: Vec<Option<usize>> = Vec::new();
        for p in list(&m, "primitives") {
            let mode = p["mode"].as_u64().unwrap_or(4);
            if !(4..=6).contains(&mode) {
                self.warnings
                    .insert("loose lines and points were left out".into());
                continue;
            }
            if !list(p, "targets").is_empty() {
                self.warnings
                    .insert("shape keys are not supported yet and were left out".into());
            }
            let a = &p["attributes"];
            if a["COLOR_0"].is_number() {
                self.warnings
                    .insert("vertex colours are not supported and were left out".into());
            }
            let Some(at) = index(&a["POSITION"]) else {
                self.warnings
                    .insert("a mesh without positions was left out".into());
                continue;
            };
            let at = self.accessor(at, 3)?;
            let at = at.as_chunks::<3>().0;
            let normals = match index(&a["NORMAL"]) {
                Some(n) => self.accessor(n, 3)?,
                None => Vec::new(),
            };
            let uvs = match index(&a["TEXCOORD_0"]) {
                Some(n) => self.accessor(n, 2)?,
                None => Vec::new(),
            };
            let ids: Vec<usize> = match index(&p["indices"]) {
                Some(n) => self
                    .numbers(n, 1, true)?
                    .into_iter()
                    .map(|v| v as usize)
                    .collect(),
                None => (0..at.len()).collect(),
            };
            if ids.iter().any(|v| *v >= at.len()) {
                return bad(format!("mesh {i} names a vertex that is not there"));
            }
            let material = index(&p["material"]);
            let slot = slots.iter().position(|s| *s == material);
            let slot = slot.unwrap_or_else(|| {
                slots.push(material);
                slots.len() - 1
            });
            let corner = |v: usize| Corner {
                at: Vec3::from(at[v]),
                uv: uvs
                    .get(v * 2..v * 2 + 2)
                    .map(|u| Vec2::new(u[0], 1.0 - u[1])),
                normal: normals
                    .get(v * 3..v * 3 + 3)
                    .map(|n| Vec3::new(n[0], n[1], n[2])),
            };
            let mut add = |t: [usize; 3]| {
                out.face(
                    &t.map(corner),
                    slot.min(u16::MAX as usize) as u16,
                    normals.is_empty().then_some(false),
                );
            };
            match mode {
                4 => ids.as_chunks::<3>().0.iter().for_each(|t| add(*t)),
                5 => {
                    for (k, t) in ids.windows(3).enumerate() {
                        add(if k % 2 == 0 {
                            [t[0], t[1], t[2]]
                        } else {
                            [t[1], t[0], t[2]]
                        });
                    }
                }
                _ => {
                    for t in ids.get(1..).unwrap_or(&[]).windows(2) {
                        add([ids[0], t[0], t[1]]);
                    }
                }
            }
        }
        if out.is_empty() {
            return Ok(None);
        }
        if out.dropped > 0 {
            self.warnings.insert(format!(
                "{} triangles without area were left out",
                out.dropped
            ));
        }
        let mesh = out.finish().map_err(|e| IoError::Bad(e.to_string()))?;
        Ok(Some((mesh, slots)))
    }

    fn nodes(
        &mut self,
        scene: &mut Scene,
        materials: &[MaterialId],
        scale: f32,
    ) -> Result<(), IoError> {
        let up = y_to_z();
        let nodes = list(&self.json, "nodes").to_vec();
        let scenes = list(&self.json, "scenes");
        if scenes.len() > 1 {
            self.warnings
                .insert("only the main scene of the file was read".into());
        }
        let root = scenes.get(index(&self.json["scene"]).unwrap_or(0));
        let roots: Vec<usize> = match root {
            Some(s) => list(s, "nodes").iter().filter_map(index).collect(),
            None => {
                let kids: BTreeSet<usize> = nodes
                    .iter()
                    .flat_map(|n| list(n, "children"))
                    .filter_map(index)
                    .collect();
                (0..nodes.len()).filter(|n| !kids.contains(n)).collect()
            }
        };
        let lights = list(&self.json["extensions"]["KHR_lights_punctual"], "lights").to_vec();
        let cameras = list(&self.json, "cameras").to_vec();
        // The frame of what a node holds: Relieve's meshes are turned to Z up, but cameras and
        // lights look along -Z in both.
        let frame = |n: &Value| {
            let looks = n["camera"].is_number() || light_of(n).is_some();
            if looks && !n["mesh"].is_number() {
                Mat4::IDENTITY
            } else {
                up
            }
        };
        let mut meshes: HashMap<usize, Option<MeshData>> = HashMap::new();
        let mut seen = vec![false; nodes.len()];
        let mut stack: Vec<(usize, Option<ObjectId>, Mat4)> = roots
            .iter()
            .rev()
            .map(|r| (*r, None, up * Mat4::from_scale(Vec3::splat(scale))))
            .collect();
        while let Some((i, parent, above)) = stack.pop() {
            let Some(n) = nodes.get(i).filter(|_| !seen[i]) else {
                return bad(format!("node {i} is not there or hangs from two others"));
            };
            seen[i] = true;
            let own = frame(n);
            let (t, exact) = Transform::from_matrix(above * local(n) * own.inverse());
            if !exact {
                self.warnings
                    .insert("a skewed object was straightened".into());
            }
            let name = n["name"].as_str().filter(|n| !n.is_empty());
            let mut kinds: Vec<(ObjectKind, Option<String>)> = Vec::new();
            if let Some(k) = index(&n["mesh"]) {
                if let Entry::Vacant(empty) = meshes.entry(k) {
                    let data = self.mesh(k)?.map(|(m, slots)| {
                        let mut normals = m.custom_normals().to_vec();
                        turn_normals(&mut normals, up);
                        let mut d = MeshData::new(turned(m, up, normals));
                        d.slots = slots
                            .iter()
                            .map(|s| s.and_then(|s| materials.get(s).copied()))
                            .collect();
                        d
                    });
                    empty.insert(data);
                }
                if let Some(Some(d)) = meshes.get(&k) {
                    let title = list(&self.json, "meshes")
                        .get(k)
                        .and_then(|m| m["name"].as_str());
                    kinds.push((ObjectKind::Mesh(d.clone()), title.map(str::to_owned)));
                }
                if n["skin"].is_number() {
                    self.warnings
                        .insert("skeletons are not supported yet and were left out".into());
                }
            }
            if let Some(c) = index(&n["camera"]).and_then(|c| cameras.get(c)) {
                kinds.push((
                    ObjectKind::Camera(camera(c, scale)),
                    c["name"].as_str().map(str::to_owned),
                ));
            }
            if let Some(l) = light_of(n).and_then(|l| lights.get(l)) {
                kinds.push((
                    ObjectKind::Light(light(l, scale)),
                    l["name"].as_str().map(str::to_owned),
                ));
            }
            let mut kinds = kinds.into_iter();
            let (kind, title) = kinds.next().unwrap_or((ObjectKind::Empty, None));
            let shown = name.or(title.as_deref()).map(str::to_owned);
            let shown = shown.unwrap_or_else(|| {
                match kind {
                    ObjectKind::Mesh(_) => "Mesh",
                    ObjectKind::Light(_) => "Light",
                    ObjectKind::Camera(_) => "Camera",
                    ObjectKind::Empty => "Group",
                }
                .to_owned()
            });
            let id = scene.add(&shown, kind, t, parent);
            for (kind, title) in kinds {
                let (t, _) = Transform::from_matrix(own);
                scene.add(title.as_deref().unwrap_or(&shown), kind, t, Some(id));
            }
            for c in list(n, "children").iter().rev().filter_map(index) {
                stack.push((c, Some(id), own));
            }
        }
        Ok(())
    }
}

/// The mesh turned by `m`, with the normals already turned.
fn turned(mut mesh: Mesh, m: Mat4, normals: Vec<Vec3>) -> Mesh {
    mesh.transform(m);
    if normals.is_empty() {
        return mesh;
    }
    let faces = 0..mesh.face_count();
    Mesh::from_parts(
        mesh.positions().to_vec(),
        mesh.starts().to_vec(),
        mesh.corners().to_vec(),
        mesh.uvs().to_vec(),
        normals,
        faces.clone().map(|f| mesh.material(f)).collect(),
        faces.map(|f| mesh.is_smooth(f)).collect(),
    )
    .unwrap_or(mesh)
}

fn light_of(n: &Value) -> Option<usize> {
    index(&n["extensions"]["KHR_lights_punctual"]["light"])
}

fn local(n: &Value) -> Mat4 {
    if let Some(m) = floats::<16>(&n["matrix"]) {
        return Mat4::from_cols_array(&m);
    }
    let t = Vec3::from(floats::<3>(&n["translation"]).unwrap_or_default());
    let r = floats::<4>(&n["rotation"])
        .map(Vec4::from)
        .filter(|q| q.length_squared() > 1e-6)
        .map_or(Quat::IDENTITY, |q| Quat::from_vec4(q.normalize()));
    let s = Vec3::from(floats::<3>(&n["scale"]).unwrap_or([1.0; 3]));
    Mat4::from_scale_rotation_translation(s, r, t)
}

fn camera(c: &Value, scale: f32) -> Camera {
    let mut out = Camera::default();
    let frame = 36.0;
    if let Some(p) = c.get("perspective") {
        let tall = (float(&p["yfov"]).unwrap_or(0.8).clamp(0.01, 3.1) * 0.5).tan();
        let aspect = float(&p["aspectRatio"]).unwrap_or(16.0 / 9.0).max(0.01);
        out.kind = CameraKind::Perspective {
            focal: frame * 0.5 / (tall * aspect.max(1.0)),
        };
        out.near = float(&p["znear"]).unwrap_or(out.near);
        out.far = float(&p["zfar"]).unwrap_or(out.far);
    } else {
        let o = &c["orthographic"];
        let (x, y) = (
            float(&o["xmag"]).unwrap_or(1.0),
            float(&o["ymag"]).unwrap_or(1.0),
        );
        out.kind = CameraKind::Orthographic {
            size: x.abs().max(y.abs()) * 2.0 * scale,
        };
        out.near = float(&o["znear"]).unwrap_or(0.0);
        out.far = float(&o["zfar"]).unwrap_or(out.far);
    }
    out.near = (out.near * scale).max(0.0);
    out.far = (out.far * scale).max(out.near + 0.01);
    out
}

fn light(l: &Value, scale: f32) -> Light {
    let strength = float(&l["intensity"]).unwrap_or(1.0).max(0.0);
    let kind = match l["type"].as_str() {
        Some("directional") => LightKind::Sun { angle: 0.53 },
        Some("spot") => {
            let outer = float(&l["spot"]["outerConeAngle"]).unwrap_or(TAU / 8.0);
            let inner = float(&l["spot"]["innerConeAngle"]).unwrap_or(0.0);
            LightKind::Spot {
                radius: 0.02,
                angle: (outer * 2.0).to_degrees(),
                blend: (1.0 - inner / outer.max(1e-3)).clamp(0.0, 1.0),
            }
        }
        _ => LightKind::Point { radius: 0.02 },
    };
    Light {
        kind,
        color: Vec3::from(floats::<3>(&l["color"]).unwrap_or([1.0; 3])),
        power: match kind {
            LightKind::Sun { .. } => strength / LUMENS,
            _ => strength * 2.0 * TAU / LUMENS * scale * scale,
        },
    }
}

fn unpack(
    data: &[u8],
    count: usize,
    width: usize,
    kind: u64,
    normalized: bool,
    stride: usize,
) -> Option<Vec<f64>> {
    let size = size_of(kind)?;
    let need = match count {
        0 => 0,
        n => stride.checked_mul(n - 1)?.checked_add(size * width)?,
    };
    if data.len() < need {
        return None;
    }
    let mut out = Vec::with_capacity(count * width);
    for i in 0..count {
        for k in 0..width {
            let b = &data[i * stride + k * size..];
            out.push(match kind {
                5120 => {
                    let v = f64::from(b[0] as i8);
                    if normalized {
                        (v / 127.0).max(-1.0)
                    } else {
                        v
                    }
                }
                5121 => f64::from(b[0]) / if normalized { 255.0 } else { 1.0 },
                5122 => {
                    let v = f64::from(i16::from_le_bytes([b[0], b[1]]));
                    if normalized {
                        (v / 32767.0).max(-1.0)
                    } else {
                        v
                    }
                }
                5123 => {
                    f64::from(u16::from_le_bytes([b[0], b[1]]))
                        / if normalized { 65535.0 } else { 1.0 }
                }
                5125 => f64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
                _ => f64::from(f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            });
        }
    }
    Some(out)
}
