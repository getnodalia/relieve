// SPDX-License-Identifier: MIT OR Apache-2.0
//! Wavefront OBJ and its MTL materials.

use crate::ply::place_mesh;
use crate::stl::turn;
use crate::util::{chosen, picture_files, placed, used_materials, Builder, Corner};
use crate::{bad, Beside, ExportOptions, Import, IoError, Output};
use glam::{Mat4, Vec2, Vec3};
use relieve_scene::{
    AlphaMode, ImageId, Material, MaterialId, MeshData, ObjectKind, Scene, Texture, Transform,
};
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;

#[derive(Default)]
struct Part {
    name: String,
    mesh: Builder,
    slots: Vec<Option<String>>,
}

fn numbers<const N: usize>(words: &mut std::str::SplitAsciiWhitespace<'_>) -> Option<[f32; N]> {
    let mut out = [0.0; N];
    for v in &mut out {
        *v = words.next()?.parse().ok()?;
    }
    Some(out)
}

pub(crate) fn read(
    b: &[u8],
    name: &str,
    y_up: bool,
    scale: f32,
    beside: &Beside<'_>,
) -> Result<Import, IoError> {
    let (mut at, mut uvs, mut normals) = (Vec::new(), Vec::new(), Vec::new());
    let mut parts: Vec<Part> = vec![Part {
        name: name.to_owned(),
        ..Part::default()
    }];
    let mut libraries: Vec<String> = Vec::new();
    let mut slot = 0u16;
    let mut material: Option<String> = None;
    let mut fresh = true;
    let mut smooth: Option<bool> = None;
    let mut warnings: BTreeSet<String> = BTreeSet::new();
    let mut corners: Vec<Corner> = Vec::new();
    let text = String::from_utf8_lossy(b);
    let mut joined = String::new();
    for (i, raw) in text.lines().enumerate() {
        // A line ending in a backslash goes on in the next one.
        if let Some(head) = raw.trim_end().strip_suffix('\\') {
            joined.push_str(head);
            joined.push(' ');
            continue;
        }
        let whole;
        let line = if joined.is_empty() {
            raw
        } else {
            joined.push_str(raw);
            whole = std::mem::take(&mut joined);
            &whole
        };
        let mut w = line.split_ascii_whitespace();
        let Some(key) = w.next() else { continue };
        let rest = || line.trim_start()[key.len()..].trim().to_owned();
        let need = |n: &str| IoError::Bad(format!("line {}: “{key}” needs {n} numbers", i + 1));
        match key {
            "v" => {
                at.push(Vec3::from(
                    numbers::<3>(&mut w).ok_or_else(|| need("three"))?,
                ));
                if w.count() >= 3 {
                    warnings.insert("vertex colours are not supported and were left out".into());
                }
            }
            "vt" => {
                let u: Option<f32> = w.next().and_then(|v| v.parse().ok());
                let v = w.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
                uvs.push(Vec2::new(u.ok_or_else(|| need("two"))?, v));
            }
            "vn" => normals.push(Vec3::from(
                numbers::<3>(&mut w).ok_or_else(|| need("three"))?,
            )),
            "f" => {
                corners.clear();
                for word in w {
                    let mut ids = word.split('/').map(|n| n.parse::<i64>().unwrap_or(0));
                    let mut pick = |len: usize| -> Option<usize> {
                        // From 1 forwards, or from -1 back.
                        let k = ids.next()?;
                        let k = if k < 0 { len as i64 + k } else { k - 1 };
                        usize::try_from(k).ok().filter(|k| *k < len)
                    };
                    let Some(v) = pick(at.len()) else {
                        return bad(format!(
                            "line {}: “{word}” names a vertex that is not there",
                            i + 1
                        ));
                    };
                    corners.push(Corner {
                        at: at[v],
                        uv: pick(uvs.len()).map(|k| uvs[k]),
                        normal: pick(normals.len()).map(|k| normals[k]),
                    });
                }
                let Some(part) = parts.last_mut() else {
                    continue;
                };
                if fresh {
                    fresh = false;
                    let k = part.slots.iter().position(|s| *s == material);
                    let k = k.unwrap_or_else(|| {
                        part.slots.push(material.clone());
                        part.slots.len() - 1
                    });
                    slot = k.min(u16::MAX as usize) as u16;
                }
                part.mesh.face(&corners, slot, smooth);
            }
            "o" => {
                let part = Part {
                    name: rest(),
                    ..Part::default()
                };
                match parts.last_mut() {
                    Some(p) if p.mesh.is_empty() => *p = part,
                    _ => parts.push(part),
                }
                fresh = true;
            }
            "usemtl" => {
                material = Some(rest());
                fresh = true;
            }
            "mtllib" => libraries.push(rest()),
            "s" => smooth = Some(!matches!(w.next(), Some("off" | "0") | None)),
            "l" | "p" => {
                warnings.insert("loose lines and points were left out".into());
            }
            "curv" | "surf" | "cstype" => {
                warnings.insert("curved surfaces are not supported and were left out".into());
            }
            _ => {}
        }
    }
    let mut scene = Scene::new();
    let mut known: HashMap<String, MaterialId> = HashMap::new();
    for l in &libraries {
        match beside(l) {
            Ok(b) => read_materials(
                &String::from_utf8_lossy(&b),
                &mut scene,
                &mut known,
                beside,
                &mut warnings,
            ),
            Err(e) => {
                warnings.insert(format!("the materials could not be read: {e}"));
            }
        }
    }
    let place = turn(y_up) * Mat4::from_scale(Vec3::splat(scale));
    let mut dropped = 0;
    for p in parts.into_iter().filter(|p| !p.mesh.is_empty()) {
        dropped += p.mesh.dropped;
        let mesh = p.mesh.finish().map_err(|e| IoError::Bad(e.to_string()))?;
        let mut data = MeshData::new(place_mesh(mesh, place)?);
        data.slots = p
            .slots
            .into_iter()
            .map(|s| {
                let s = s?;
                Some(*known.entry(s.clone()).or_insert_with(|| {
                    scene.add_material(Material {
                        name: s,
                        ..Material::default()
                    })
                }))
            })
            .collect();
        if data.slots.iter().all(Option::is_none) {
            data.slots.clear();
        }
        scene.add(&p.name, ObjectKind::Mesh(data), Transform::default(), None);
    }
    if scene.objects.is_empty() {
        return bad("the OBJ file has no faces");
    }
    if dropped > 0 {
        warnings.insert(format!("{dropped} faces without area were left out"));
    }
    Ok(Import {
        scene,
        warnings: warnings.into_iter().collect(),
    })
}

/// The name of the picture in a `map_…` line and its placement.
fn picture(rest: &str) -> (String, Texture) {
    let mut t = Texture::default();
    let mut s = rest.trim();
    while let Some(o) = s.strip_prefix('-') {
        let (flag, mut tail) = o.split_once(char::is_whitespace).unwrap_or((o, ""));
        let mut take = || {
            tail = tail.trim_start();
            let end = tail.find(char::is_whitespace).unwrap_or(tail.len());
            let v: f32 = tail[..end].parse().ok()?;
            tail = &tail[end..];
            Some(v)
        };
        match flag {
            "s" | "o" => {
                let (x, y) = (take(), take());
                take();
                let v = |d: f32| Vec2::new(x.unwrap_or(d), y.unwrap_or(d));
                if flag == "s" {
                    t.scale = v(1.0);
                } else {
                    t.offset = v(0.0);
                }
            }
            "t" => {
                take();
                take();
                take();
            }
            "mm" => {
                take();
                take();
            }
            "bm" | "boost" | "texres" => {
                take();
            }
            _ => {
                tail = tail.trim_start();
                let end = tail.find(char::is_whitespace).unwrap_or(tail.len());
                tail = &tail[end..];
            }
        }
        s = tail.trim_start();
    }
    (s.replace('\\', "/"), t)
}

fn read_materials(
    text: &str,
    scene: &mut Scene,
    known: &mut HashMap<String, MaterialId>,
    beside: &Beside<'_>,
    warnings: &mut BTreeSet<String>,
) {
    let mut images: HashMap<String, Option<ImageId>> = HashMap::new();
    let mut list: Vec<Material> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let (key, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim();
        if key == "newmtl" {
            list.push(Material {
                name: rest.to_owned(),
                double_sided: false,
                ..Material::default()
            });
            continue;
        }
        let Some(m) = list.last_mut() else { continue };
        let mut w = rest.split_ascii_whitespace();
        let one = rest
            .split_ascii_whitespace()
            .next()
            .and_then(|v| v.parse::<f32>().ok());
        let mut map = |scene: &mut Scene| -> Option<Texture> {
            let (name, t) = picture(rest);
            let id = *images.entry(name.clone()).or_insert_with(|| {
                let read = beside(&name).and_then(|b| {
                    let img = relieve_scene::Image {
                        id: 0,
                        name: name.clone(),
                        bytes: std::sync::Arc::new(b),
                    };
                    img.mime()
                        .map(|_| img.bytes.to_vec())
                        .ok_or_else(|| format!("“{name}” is not a PNG or JPEG picture"))
                });
                match read {
                    Ok(b) => {
                        let short = name.rsplit('/').next().unwrap_or(&name);
                        Some(scene.add_image(short, b))
                    }
                    Err(e) => {
                        warnings.insert(format!("a picture was left out: {e}"));
                        None
                    }
                }
            });
            id.map(|image| Texture { image, ..t })
        };
        match key {
            "Kd" => m.base_color = numbers::<3>(&mut w).map_or(m.base_color, Vec3::from),
            "Ke" => m.emission = numbers::<3>(&mut w).map_or(m.emission, Vec3::from),
            // The shininess of the old model as a roughness that looks the same.
            "Ns" => {
                m.roughness = one.map_or(m.roughness, |n| (2.0 / (n.max(0.0) + 2.0)).sqrt().sqrt())
            }
            "Ni" => m.ior = one.unwrap_or(m.ior),
            "d" => m.alpha = one.unwrap_or(m.alpha),
            "Tr" => m.alpha = 1.0 - one.unwrap_or(1.0 - m.alpha),
            "Pr" => m.roughness = one.unwrap_or(m.roughness),
            "Pm" => m.metallic = one.unwrap_or(m.metallic),
            "Tf" if one.is_some_and(|v| v < 1.0) => {
                warnings.insert("light filters (Tf) were left out".into());
            }
            "map_Kd" => m.base_texture = map(scene),
            "map_Ke" => m.emission_texture = map(scene),
            "norm" => m.normal_texture = map(scene),
            "map_Bump" | "map_bump" | "bump" => {
                warnings.insert("height maps (bump) were left out; normal maps are read".into());
            }
            "map_Pr" | "map_Pm" | "map_d" | "map_Ks" | "map_Ns" | "disp" => {
                warnings.insert(format!("“{key}” pictures were left out"));
            }
            _ => {}
        }
    }
    for mut m in list {
        if m.alpha < 1.0 {
            m.alpha_mode = AlphaMode::Blend;
        }
        let name = m.name.clone();
        let id = scene.add_material(m);
        known.insert(name, id);
    }
}

/// The mean of the green and the blue of a picture.
fn mean_of(scene: &Scene, t: &Texture) -> Option<(f32, f32)> {
    let p = scene.image(t.image)?.decode().ok()?;
    let n = (p.rgba.len() / 4).max(1) as f64 * 255.0;
    let (g, b) = (p.rgba.as_chunks::<4>().0.iter()).fold((0u64, 0u64), |(g, b), c| {
        (g + u64::from(c[1]), b + u64::from(c[2]))
    });
    Some(((g as f64 / n) as f32, (b as f64 / n) as f32))
}

pub(crate) fn write(
    scene: &Scene,
    name: &str,
    y_up: bool,
    options: &ExportOptions,
) -> Result<Vec<Output>, IoError> {
    let stem = name.strip_suffix(".obj").unwrap_or(name);
    let (materials, _) = used_materials(scene, chosen(scene, options));
    let title = |m: &Material| m.name.split_whitespace().collect::<Vec<_>>().join("_");
    // Writing to a string cannot fail.
    let mut s = String::from("# Relieve\n");
    if !materials.is_empty() {
        let _ = writeln!(s, "mtllib {stem}.mtl");
    }
    let (mut v0, mut t0, mut n0) = (1usize, 1usize, 1usize);
    let mut any = false;
    for p in placed(scene, y_up, options) {
        let m = &p.mesh;
        any |= m.face_count() > 0;
        let _ = writeln!(s, "o {}", p.object.name);
        for q in m.positions() {
            let _ = writeln!(s, "v {} {} {}", q.x, q.y, q.z);
        }
        let mut uv_at: HashMap<[u32; 2], usize> = HashMap::new();
        let mut n_at: HashMap<[u32; 3], usize> = HashMap::new();
        let mut uv_ids = Vec::with_capacity(m.uvs().len());
        for u in m.uvs() {
            let next = uv_at.len() + t0;
            uv_ids.push(
                *uv_at
                    .entry(u.to_array().map(f32::to_bits))
                    .or_insert_with(|| {
                        let _ = writeln!(s, "vt {} {}", u.x, u.y);
                        next
                    }),
            );
        }
        let mut n_ids = Vec::with_capacity(p.normals.len());
        for n in &p.normals {
            let next = n_at.len() + n0;
            n_ids.push(
                *n_at
                    .entry(n.to_array().map(f32::to_bits))
                    .or_insert_with(|| {
                        let _ = writeln!(s, "vn {} {} {}", n.x, n.y, n.z);
                        next
                    }),
            );
        }
        let data = p.object.mesh();
        let (mut slot, mut smooth) = (None, None);
        for f in 0..m.face_count() {
            let id = data.and_then(|d| d.slot(m.material(f)));
            if slot != Some(id) {
                slot = Some(id);
                if let Some(mat) = id.and_then(|i| scene.material(i)) {
                    let _ = writeln!(s, "usemtl {}", title(mat));
                }
            }
            if smooth != Some(m.is_smooth(f)) {
                smooth = Some(m.is_smooth(f));
                s.push_str(if m.is_smooth(f) { "s 1\n" } else { "s off\n" });
            }
            s.push('f');
            for c in m.range(f) {
                let v = m.corners()[c] as usize + v0;
                let n = n_ids[c];
                let _ = match uv_ids.get(c) {
                    Some(t) => write!(s, " {v}/{t}/{n}"),
                    None => write!(s, " {v}//{n}"),
                };
            }
            s.push('\n');
        }
        v0 += m.vertex_count();
        t0 += uv_at.len();
        n0 += n_at.len();
    }
    if !any {
        return bad("there is no mesh to write");
    }
    let mut out = vec![(name.to_owned(), s.into_bytes())];
    if materials.is_empty() {
        return Ok(out);
    }
    let mut used: Vec<ImageId> = Vec::new();
    for t in materials
        .iter()
        .flat_map(|m| [&m.base_texture, &m.emission_texture, &m.normal_texture])
        .flatten()
    {
        if !used.contains(&t.image) {
            used.push(t.image);
        }
    }
    let files = picture_files(scene, &used);
    let mut l = String::from("# Relieve\n");
    for m in &materials {
        let (k, e) = (m.base_color, m.emission * m.emission_strength);
        let _ = writeln!(l, "newmtl {}\nKd {} {} {}", title(m), k.x, k.y, k.z);
        if e != Vec3::ZERO {
            let _ = writeln!(l, "Ke {} {} {}", e.x, e.y, e.z);
        }
        // The file has no place for a picture of these two, so they get what it is on the whole.
        let (rough, metal) = match m.rough_metal_texture.and_then(|t| mean_of(scene, &t)) {
            Some((r, b)) => (m.roughness * r, m.metallic * b),
            None => (m.roughness, m.metallic),
        };
        let shine = (2.0 / rough.max(0.05).powi(4) - 2.0).max(0.0);
        let alpha = if m.alpha_mode == AlphaMode::Opaque {
            1.0
        } else {
            m.alpha
        };
        let _ = writeln!(
            l,
            "Ns {shine}\nNi {}\nd {alpha}\nPr {}\nPm {}\nillum 2",
            m.ior, rough, metal
        );
        for (key, t) in [
            ("map_Kd", &m.base_texture),
            ("map_Ke", &m.emission_texture),
            ("norm", &m.normal_texture),
        ] {
            let Some(t) = t else { continue };
            let Some((_, file)) = files.iter().find(|(id, _)| *id == t.image) else {
                continue;
            };
            let _ = write!(l, "{key}");
            if t.scale != Vec2::ONE {
                let _ = write!(l, " -s {} {} 1", t.scale.x, t.scale.y);
            }
            if t.offset != Vec2::ZERO {
                let _ = write!(l, " -o {} {} 0", t.offset.x, t.offset.y);
            }
            let _ = writeln!(l, " {file}");
        }
    }
    out.push((format!("{stem}.mtl"), l.into_bytes()));
    for (id, file) in files {
        if let Some(i) = scene.image(id) {
            out.push((file, i.bytes.to_vec()));
        }
    }
    Ok(out)
}
