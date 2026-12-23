// SPDX-License-Identifier: MIT OR Apache-2.0
//! Turning what the nodes of materials make into pictures.
//!
//! Each pixel of a picture is a spot on the surface, found through the texture map, and is worked
//! out there by the same code that renders. A map that shows two places in the same pixels cannot
//! hold them apart, so an object with such a map, or without one, gets a map of its own, and then
//! the pictures its materials had already are laid out anew too.

use crate::bvh::{Hit, Ray};
use crate::film::encode_rgba;
use crate::stage::Stage;
use glam::{Mat3, Vec2, Vec3};
use rayon::prelude::*;
use relieve_mesh::{unwrap_charts, Mesh};
use relieve_scene::nodes::{op, Out};
use relieve_scene::{
    Evaluator, Material, MaterialId, ObjectId, Scene, Texture, World, Wrap, MAX_OBJECTS,
};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// The smallest picture [`bake`] makes, in pixels each way.
pub const MIN_BAKED: u32 = 16;
/// The largest one.
pub const MAX_BAKED: u32 = 4096;

/// Where in a pixel the surface is looked at: four places that share no row or column.
pub(crate) const SPOTS: [Vec2; 4] = [
    Vec2::new(0.375, 0.125),
    Vec2::new(0.875, 0.375),
    Vec2::new(0.125, 0.625),
    Vec2::new(0.625, 0.875),
];
/// What to say when it ends early.
pub(crate) const STOPPED: &str = "stopped before the pictures were done";
/// Rows that are worked out together.
pub(crate) const BAND: usize = 16;
/// The farthest from the origin a map may go, in pictures, and still be used.
const FAR: f32 = 1000.0;

/// One mesh with its materials, on however many objects.
struct Piece {
    objects: Vec<ObjectId>,
    mesh: Arc<Mesh>,
    /// How large the objects show it, for relief is measured in the world.
    measure: Mat3,
    /// Which materials get pictures.
    materials: Vec<MaterialId>,
    /// The new map, if it needs one.
    laid: Option<Mesh>,
}

/// What of a material goes into pictures.
#[derive(Clone, Copy, Default)]
pub(crate) struct Want {
    pub color: bool,
    pub metal: bool,
    pub normal: bool,
    pub glow: bool,
    pub shade: bool,
}

/// Which objects and materials get something from [`bake_in`].
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Way {
    /// Those with nodes.
    Nodes,
    /// Every one, so that each place on each object has pixels of its own; those with nodes keep
    /// them if their map can stay, unless `plain`.
    Map { plain: bool },
}

impl Want {
    /// `anew`: the pictures it has cannot stay as they are.
    fn of(m: &Material, anew: bool) -> Want {
        let g = &m.nodes;
        let old = |t: &Option<Texture>| anew && t.is_some();
        Want {
            color: g.gives(Out::Color) || g.gives(Out::Alpha) || old(&m.base_texture),
            metal: g.gives(Out::Metallic) || g.gives(Out::Roughness) || old(&m.rough_metal_texture),
            normal: (g.gives(Out::Height) && g.depth != 0.0) || old(&m.normal_texture),
            glow: g.gives(Out::Emission) || old(&m.emission_texture),
            shade: old(&m.occlusion_texture),
        }
    }
}

/// What the surface is like at a pixel, or a sum of that.
#[derive(Clone, Copy, Default)]
pub(crate) struct Look {
    pub color: Vec3,
    pub alpha: f32,
    pub metal: [f32; 3],
    pub normal: Vec3,
    pub glow: Vec3,
    pub coat: Vec2,
    pub sheen: Vec3,
    pub count: f32,
}

impl Look {
    pub fn add(&mut self, o: &Look) {
        self.color += o.color;
        self.alpha += o.alpha;
        for (a, b) in self.metal.iter_mut().zip(o.metal) {
            *a += b;
        }
        self.normal += o.normal;
        self.glow += o.glow;
        self.coat += o.coat;
        self.sheen += o.sheen;
        self.count += o.count;
    }

    pub fn mean(&self) -> Look {
        let k = 1.0 / self.count.max(1.0);
        Look {
            color: self.color * k,
            alpha: self.alpha * k,
            metal: self.metal.map(|v| v * k),
            normal: self.normal.normalize_or(Vec3::Z),
            glow: self.glow * k,
            coat: self.coat * k,
            sheen: self.sheen * k,
            count: 1.0,
        }
    }
}

/// A pixel ready to be written.
#[derive(Clone, Copy, Default)]
pub(crate) struct Pixel {
    pub there: bool,
    pub color: [u8; 4],
    pub metal: [u8; 3],
    pub normal: [u8; 3],
    pub glow: Vec3,
}

/// Bakes the nodes of the materials on `objects` into pictures of `size` pixels each way, and
/// gives back the scene with ordinary materials in their place, and what could not be kept.
///
/// Objects that need a new texture map get one, and lose their modifiers to it: their mesh is then
/// the one that came out of them. `report` hears how many of the materials are done after each.
pub fn bake(
    scene: &Scene,
    objects: &[ObjectId],
    size: u32,
    stop: &AtomicBool,
    report: impl FnMut(usize, usize),
) -> Result<(Scene, Vec<String>), String> {
    bake_in(scene, objects, size, Way::Nodes, stop, report)
}

/// [`bake`] for the objects and materials that `way` tells.
pub(crate) fn bake_in(
    scene: &Scene,
    objects: &[ObjectId],
    size: u32,
    way: Way,
    stop: &AtomicBool,
    mut report: impl FnMut(usize, usize),
) -> Result<(Scene, Vec<String>), String> {
    let size = size.clamp(MIN_BAKED, MAX_BAKED);
    let mut out = scene.clone();
    let mut warnings = Vec::new();
    let pieces = pieces(scene, objects, size, way);
    if pieces.is_empty() {
        return Ok((out, warnings));
    }
    let mut bare = scene.clone();
    bare.world = World::default();
    let first: HashMap<ObjectId, usize> = (pieces.iter().enumerate())
        .filter_map(|(i, p)| Some((*p.objects.first()?, i)))
        .collect();
    for o in &mut bare.objects {
        let piece = first.get(&o.id).and_then(|i| pieces.get(*i));
        o.rendered = piece.is_some();
        if let (Some(p), Some(d)) = (piece, o.mesh_mut()) {
            d.mesh = p.mesh.clone();
            d.modifiers.clear();
        }
    }
    // By piece and material, the triangles and their corners.
    let mut corners = Vec::new();
    let stage = Stage::gathered(&bare, |id, c| corners.push((id, c)));
    warnings.extend(stage.warnings.iter().cloned());
    let mut sheets: HashMap<(usize, MaterialId), Vec<Flat>> = HashMap::new();
    for (i, (id, c)) in corners.iter().enumerate() {
        let Some(at) = first.get(id) else { continue };
        let Some(m) = stage.materials.get(stage.faces[i].material as usize) else {
            continue;
        };
        let mesh = pieces[*at].laid.as_ref().unwrap_or(&pieces[*at].mesh);
        let uv = c.map(|c| mesh.uvs().get(c).copied().unwrap_or_default());
        let flat = Flat { tri: i as u32, uv };
        sheets.entry((*at, m.id)).or_default().push(flat);
    }

    let total = pieces.iter().map(|p| p.materials.len()).sum();
    let mut done = 0;
    let mut told: HashSet<(MaterialId, &str)> = HashSet::new();
    for (i, p) in pieces.iter().enumerate() {
        let mut new: HashMap<MaterialId, MaterialId> = HashMap::new();
        for id in &p.materials {
            let (Some(m), Some(flats)) = (scene.material(*id), sheets.get(&(i, *id))) else {
                done += 1;
                continue;
            };
            let want = Want::of(m, p.laid.is_some());
            let sheet = Sheet::new(&stage, flats, size, stop, |frame, u, v| {
                Some(frame.look(&stage, m, want, u, v, size))
            })
            .ok_or(STOPPED)?;
            let mut tell = |what: &'static str, text: String| {
                if told.insert((*id, what)) {
                    warnings.push(text);
                }
            };
            let around = m.nodes.compile(&Out::ALL);
            if around.is_ok_and(|p| p.steps.iter().any(|s| s.op == op::FACING)) {
                tell(
                    "facing",
                    format!(
                        "“{}” changes with where it is seen from; its pictures show it from in front",
                        m.name
                    ),
                );
            }
            if sheet.uneven {
                tell(
                    "uneven",
                    format!(
                        "the varnish or fuzz of “{}” is the same all over in its pictures",
                        m.name
                    ),
                );
            }
            let baked = sheet.material(m, want, &mut out)?;
            new.insert(*id, out.add_material(baked));
            done += 1;
            report(done, total);
        }
        let laid = p.laid.as_ref().map(|m| Arc::new(m.clone()));
        for o in &p.objects {
            let Some(d) = out.object_mut(*o).and_then(|o| o.mesh_mut()) else {
                continue;
            };
            for s in d.slots.iter_mut().flatten() {
                *s = new.get(s).copied().unwrap_or(*s);
            }
            if let Some(mesh) = &laid {
                d.mesh = mesh.clone();
                d.modifiers.clear();
            }
        }
        settle_names(&mut out, scene, &new);
    }
    Ok((out, warnings))
}

/// Drops the materials that `new` took the place of everywhere, and gives their names on.
fn settle_names(out: &mut Scene, before: &Scene, new: &HashMap<MaterialId, MaterialId>) {
    let used: HashSet<MaterialId> = (out.objects.iter().filter_map(|o| o.mesh()))
        .flat_map(|d| d.slots.iter().flatten().copied())
        .collect();
    for (old, baked) in new {
        if used.contains(old) {
            continue;
        }
        out.materials.retain(|m| m.id != *old);
        let Some(name) = before.material(*old).map(|m| &m.name) else {
            continue;
        };
        if let Some(m) = out.materials.iter_mut().find(|m| m.id == *baked) {
            m.name.clone_from(name);
        }
    }
}

/// The meshes to bake, each once.
fn pieces(scene: &Scene, objects: &[ObjectId], size: u32, way: Way) -> Vec<Piece> {
    let places = scene.matrices();
    let mut ev = Evaluator::default();
    let mut out: Vec<Piece> = Vec::new();
    for id in objects.iter().take(MAX_OBJECTS) {
        let Some(data) = scene.object(*id).and_then(|o| o.mesh()) else {
            continue;
        };
        let noded = |m: &MaterialId| {
            scene
                .material(*m)
                .is_some_and(|m| !m.nodes.surface.is_empty())
        };
        if way == Way::Nodes && !data.slots.iter().flatten().any(noded) {
            continue;
        }
        let mesh = ev.get(scene, *id, data).mesh.clone();
        let at = Mat3::from_mat4(places.get(id).copied().unwrap_or_default());
        let measure = at.transpose() * at;
        let same = out.iter_mut().find(|p| {
            let first = p.objects.first().and_then(|o| scene.object(*o)?.mesh());
            Arc::ptr_eq(&p.mesh, &mesh)
                && first.is_some_and(|d| d.smooth_angle == data.smooth_angle)
                && first.is_some_and(|d| d.slots == data.slots)
                && (p.measure).abs_diff_eq(measure, 1e-4 * measure.x_axis.length())
        });
        if let Some(p) = same {
            p.objects.push(*id);
            continue;
        }
        let mut by: HashMap<MaterialId, Vec<usize>> = HashMap::new();
        for f in 0..mesh.face_count() {
            if let Some(m) = data.slot(mesh.material(f)) {
                by.entry(m).or_default().push(f);
            }
        }
        let mut materials: BTreeSet<MaterialId> = by.keys().copied().filter(noded).collect();
        let fits = |m: &MaterialId| by.get(m).is_some_and(|f| holds_apart(&mesh, f));
        let cramped = match way {
            Way::Nodes => !materials.is_empty() && !materials.iter().all(fits),
            Way::Map { .. } => {
                let all: Vec<usize> = (0..mesh.face_count()).collect();
                !all.is_empty() && !holds_apart(&mesh, &all)
            }
        };
        if way == (Way::Map { plain: false }) && !cramped {
            materials.clear();
        }
        let laid = cramped.then(|| {
            let shown = |m: &MaterialId| {
                let m = scene.material(*m);
                m.is_some_and(|m| m.textures().next().is_some())
            };
            materials.extend(by.keys().copied().filter(shown));
            let mut m = (*mesh).clone();
            // Room for the pixels around each chart, so that none sees its neighbour.
            unwrap_charts(&mut m, 66f32.to_radians(), 4.0 / size as f32);
            m
        });
        out.push(Piece {
            objects: vec![*id],
            mesh,
            measure,
            materials: materials.into_iter().collect(),
            laid,
        });
    }
    // Without a face there is nothing to look at.
    out.retain(|p| !p.materials.is_empty() || p.laid.is_some());
    out
}

/// Whether a map gives each place of those faces pixels of its own.
fn holds_apart(mesh: &Mesh, faces: &[usize]) -> bool {
    const GRID: usize = 512;
    if !mesh.has_uvs() {
        return false;
    }
    let mut hits = vec![false; GRID * GRID];
    let (mut all, mut twice) = (0usize, 0usize);
    let (mut area, mut lost) = (0.0f64, 0.0f64);
    let mut wide = false;
    for f in faces {
        let from = mesh.range(*f).start;
        mesh.triangles_of(*f, |t| {
            if wide {
                return;
            }
            let at = t.map(|i| mesh.positions()[mesh.corners()[from + i] as usize]);
            let uv = t.map(|i| mesh.uvs()[from + i]);
            let size = f64::from((at[1] - at[0]).cross(at[2] - at[0]).length());
            area += size;
            let flat = (uv[1] - uv[0]).perp_dot(uv[2] - uv[0]);
            let low = uv[0].min(uv[1]).min(uv[2]);
            let high = uv[0].max(uv[1]).max(uv[2]);
            let near = low.min_element() > -FAR && high.max_element() < FAR;
            if !near || (high - low).max_element() > 4.0 {
                wide = true;
                return;
            }
            if flat.abs() < 1e-10 {
                lost += size;
                return;
            }
            // Off the middle, where the edges of tidy maps seldom are.
            Flat { tri: 0, uv }.pixels(GRID, 0..GRID, &[Vec2::new(0.5137, 0.4909)], |i, _, _| {
                all += 1;
                twice += usize::from(std::mem::replace(&mut hits[i], true));
            });
        });
    }
    !wide && lost <= area * 1e-3 && twice * 200 <= all
}

/// A triangle on the map.
pub(crate) struct Flat {
    pub tri: u32,
    pub uv: [Vec2; 3],
}

impl Flat {
    /// Tells every pixel whose `spots` are in the triangle: its place in a picture `n` wide, top
    /// row first, and the weights of the second and third corners. Only `rows` are looked at.
    pub fn pixels(
        &self,
        n: usize,
        rows: std::ops::Range<usize>,
        spots: &[Vec2],
        mut tell: impl FnMut(usize, f32, f32),
    ) {
        let k = n as f32;
        // Down the picture, as its rows go.
        let p = self.uv.map(|u| Vec2::new(u.x * k, (1.0 - u.y) * k));
        let (d1, d2) = (p[1] - p[0], p[2] - p[0]);
        let det = d1.perp_dot(d2);
        let low = p[0].min(p[1]).min(p[2]);
        let high = p[0].max(p[1]).max(p[2]);
        if det == 0.0 || !det.is_finite() || !low.is_finite() || !high.is_finite() {
            return;
        }
        let one = 1.0 / det;
        for y in low.y.floor() as i64..=high.y.floor() as i64 {
            let row = y.rem_euclid(n as i64) as usize;
            if !rows.contains(&row) {
                continue;
            }
            for x in low.x.floor() as i64..=high.x.floor() as i64 {
                let i = row * n + x.rem_euclid(n as i64) as usize;
                for s in spots {
                    let q = Vec2::new(x as f32, y as f32) + *s - p[0];
                    let (u, v) = (q.perp_dot(d2) * one, d1.perp_dot(q) * one);
                    if u >= 0.0 && v >= 0.0 && u + v <= 1.0 {
                        tell(i, u, v);
                    }
                }
            }
        }
    }

    /// The bands of rows it touches in a picture `n` high.
    fn bands(&self, n: usize) -> BTreeSet<usize> {
        let k = n as f32;
        let y = self.uv.map(|u| (1.0 - u.y) * k);
        let low = y[0].min(y[1]).min(y[2]).floor();
        let high = y[0].max(y[1]).max(y[2]).floor();
        if !low.is_finite() || !high.is_finite() {
            return BTreeSet::new();
        }
        let (low, high) = (low as i64, high as i64);
        let last = high.min(low.saturating_add(n as i64 - 1));
        (low..=last)
            .map(|y| y.rem_euclid(n as i64) as usize / BAND)
            .collect()
    }
}

/// Which triangles touch each band of rows.
pub(crate) fn bins(flats: &[Flat], n: usize) -> Vec<Vec<u32>> {
    let mut bins: Vec<Vec<u32>> = vec![Vec::new(); n.div_ceil(BAND)];
    for (i, f) in flats.iter().enumerate() {
        for b in f.bands(n) {
            if let Some(b) = bins.get_mut(b) {
                b.push(i as u32);
            }
        }
    }
    bins
}

/// Whether a map goes past the edges of its picture.
pub(crate) fn past(flats: &[Flat]) -> bool {
    (flats.iter().flat_map(|f| f.uv))
        .any(|u| u.min_element() < -1e-4 || u.max_element() > 1.0 + 1e-4)
}

/// The pictures of a material on one piece.
pub(crate) struct Sheet {
    pub size: u32,
    pub pixels: Vec<Pixel>,
    /// Over the whole surface.
    pub mean: Look,
    /// Whether the varnish or the fuzz differ from place to place.
    pub uneven: bool,
    /// Whether the map goes past the edges of the picture.
    pub past: bool,
}

impl Sheet {
    /// Looks at every spot with `look`; where it finds nothing, the pixel stays empty. `None` if
    /// it was stopped.
    pub fn new(
        stage: &Stage,
        flats: &[Flat],
        size: u32,
        stop: &AtomicBool,
        look: impl Fn(&Frame, f32, f32) -> Option<Look> + Sync,
    ) -> Option<Sheet> {
        let n = size as usize;
        let bins = bins(flats, n);
        let mut pixels = vec![Pixel::default(); n * n];
        let bands: Vec<(Look, Vec2, Vec2)> = pixels
            .par_chunks_mut(n * BAND)
            .zip(&bins)
            .enumerate()
            .map(|(b, (rows, bin))| {
                let from = b * BAND;
                let mut sums = vec![Look::default(); rows.len()];
                for f in bin.iter().filter_map(|i| flats.get(*i as usize)) {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let frame = Frame::new(stage, f);
                    f.pixels(n, from..from + rows.len() / n, &SPOTS, |i, u, v| {
                        if let (Some(s), Some(l)) = (sums.get_mut(i - from * n), look(&frame, u, v))
                        {
                            s.add(&l);
                        }
                    });
                }
                let mut whole = Look::default();
                let (mut low, mut high) = (Vec2::MAX, Vec2::MIN);
                for (p, s) in rows.iter_mut().zip(&sums) {
                    if s.count == 0.0 {
                        continue;
                    }
                    let l = s.mean();
                    whole.add(&l);
                    let fuzz = Vec2::new(l.coat.x, l.sheen.max_element());
                    (low, high) = (low.min(fuzz), high.max(fuzz));
                    *p = l.pixel();
                }
                (whole, low, high)
            })
            .collect();
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let mut mean = Look::default();
        let (mut low, mut high) = (Vec2::MAX, Vec2::MIN);
        for (w, l, h) in &bands {
            mean.add(w);
            (low, high) = (low.min(*l), high.max(*h));
        }
        if mean.count == 0.0 {
            // Too small on the map for any spot: the middles of its triangles will do.
            for f in flats.iter().take(1000) {
                if let Some(l) = look(&Frame::new(stage, f), 1.0 / 3.0, 1.0 / 3.0) {
                    mean.add(&l);
                }
            }
        }
        spread(&mut pixels, n);
        Some(Sheet {
            size,
            pixels,
            mean: mean.mean(),
            uneven: (high - low).max_element() > 0.02,
            past: past(flats),
        })
    }

    /// Writes one of the pictures, unless every pixel of it is the same.
    pub fn picture<const N: usize>(
        &self,
        out: &mut Scene,
        name: &str,
        read: impl Fn(&Pixel) -> [u8; N],
    ) -> Result<Option<Texture>, String> {
        let mut there = self.pixels.iter().filter(|p| p.there).map(&read);
        let first = there.next();
        if first.is_none_or(|f| there.all(|p| p == f)) {
            return Ok(None);
        }
        let mut rgba = Vec::with_capacity(self.pixels.len() * 4);
        for p in &self.pixels {
            let c = read(p);
            rgba.extend((0..4).map(|i| c.get(i).copied().unwrap_or(255)));
        }
        let bytes = encode_rgba(self.size, self.size, rgba)?;
        let wrap = if self.past { Wrap::Repeat } else { Wrap::Clamp };
        Ok(Some(Texture {
            image: out.add_image(&format!("{name}.png"), bytes),
            wrap: [wrap; 2],
            ..Texture::default()
        }))
    }

    /// The material with pictures in the place of nodes.
    fn material(&self, m: &Material, want: Want, out: &mut Scene) -> Result<Material, String> {
        let mut b = m.clone();
        let mean = &self.mean;
        let called = |what: &str| format!("{} {what}", m.name);
        if want.color {
            b.base_texture = self.picture(out, &called("color"), |p| p.color)?;
            let one = b.base_texture.is_some();
            b.base_color = if one { Vec3::ONE } else { mean.color };
            b.alpha = if one { 1.0 } else { mean.alpha };
        }
        if want.metal || want.shade {
            let t = self.picture(out, &called("surface"), |p| p.metal)?;
            if want.metal {
                b.rough_metal_texture = t;
                let one = t.is_some();
                b.roughness = if one { 1.0 } else { mean.metal[1] };
                b.metallic = if one { 1.0 } else { mean.metal[2] };
            }
            if want.shade {
                b.occlusion_texture = t;
            }
        }
        if want.normal {
            b.normal_texture = self.picture(out, &called("relief"), |p| p.normal)?;
            b.normal_strength = 1.0;
        }
        if want.glow {
            let most = (self.pixels.iter())
                .map(|p| p.glow.max_element())
                .fold(0.0, f32::max);
            let share = |p: &Pixel| srgb(p.glow / most.max(1e-9));
            b.emission_texture = self.picture(out, &called("light"), share)?;
            b.emission = if b.emission_texture.is_some() {
                Vec3::splat(most)
            } else {
                mean.glow
            };
        }
        if m.nodes.gives(Out::Coat) {
            b.coat = mean.coat.x;
        }
        if m.nodes.gives(Out::CoatRoughness) {
            b.coat_roughness = mean.coat.y;
        }
        if m.nodes.gives(Out::Sheen) {
            b.sheen = mean.sheen;
        }
        b.nodes = Default::default();
        Ok(b)
    }
}

impl Look {
    fn pixel(&self) -> Pixel {
        let c = srgb(self.color);
        Pixel {
            there: true,
            color: [c[0], c[1], c[2], byte(self.alpha)],
            metal: self.metal.map(byte),
            normal: (self.normal * 0.5 + 0.5).to_array().map(byte),
            glow: self.glow,
        }
    }
}

pub(crate) fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

pub(crate) fn srgb(c: Vec3) -> [u8; 3] {
    c.to_array().map(|v| {
        byte(if v <= 0.003_130_8 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        })
    })
}

/// Gives every pixel that is not on the surface the look of the nearest one that is, so that what
/// is around a chart never shows at its edges, however small the picture is seen.
pub(crate) fn spread(pixels: &mut [Pixel], n: usize) {
    let mut edge: Vec<usize> = (0..pixels.len()).filter(|i| pixels[*i].there).collect();
    let mut known: Vec<bool> = pixels.iter().map(|p| p.there).collect();
    while !edge.is_empty() {
        let mut next = Vec::new();
        for i in edge {
            let (x, y) = (i % n, i / n);
            let sides = [
                (x > 0).then(|| i - 1),
                (x + 1 < n).then(|| i + 1),
                (y > 0).then(|| i - n),
                (y + 1 < n).then(|| i + n),
            ];
            for j in sides.into_iter().flatten() {
                if j < known.len() && !known[j] {
                    known[j] = true;
                    pixels[j] = Pixel {
                        there: false,
                        ..pixels[i]
                    };
                    next.push(j);
                }
            }
        }
        edge = next;
    }
}

/// A triangle in the world with the directions of its map.
pub(crate) struct Frame {
    pub tri: u32,
    /// Where the map goes right and up, unless it is a line.
    ways: Option<(Vec3, Vec3)>,
    flat: Vec3,
    /// Metres that the picture is wide here.
    pub wide: f32,
}

impl Frame {
    pub fn new(stage: &Stage, f: &Flat) -> Frame {
        let t = &stage.tris[f.tri as usize];
        let (d1, d2) = (f.uv[1] - f.uv[0], f.uv[2] - f.uv[0]);
        let det = d1.perp_dot(d2);
        let cross = t.ab.cross(t.ac);
        Frame {
            tri: f.tri,
            ways: (det.abs() > 1e-12).then(|| {
                (
                    (t.ab * d2.y - t.ac * d1.y) / det,
                    (t.ac * d1.x - t.ab * d2.x) / det,
                )
            }),
            flat: cross.normalize_or(Vec3::Z),
            wide: (cross.length() / det.abs().max(1e-12)).sqrt(),
        }
    }

    /// A ray that meets the surface there from straight in front, as the renderer has it.
    pub fn meet(&self, stage: &Stage, u: f32, v: f32, size: u32) -> (Ray, Hit) {
        let f = &stage.faces[self.tri as usize];
        let mut dir = -self.flat;
        if f.smooth {
            let n = f.normals[0] * (1.0 - u - v) + f.normals[1] * u + f.normals[2] * v;
            let n = n.normalize_or(self.flat);
            if n.dot(self.flat) > 0.05 {
                dir = -n;
            }
        }
        let hit = Hit {
            // The renderer looks for relief as far around as a pixel is wide at this distance.
            t: self.wide / size as f32 / crate::nodes::NEAR,
            tri: self.tri,
            u,
            v,
        };
        let ray = Ray {
            from: Vec3::ZERO,
            dir,
        };
        (ray, hit)
    }

    /// What the renderer would find there.
    fn look(&self, stage: &Stage, m: &Material, want: Want, u: f32, v: f32, size: u32) -> Look {
        let (ray, hit) = self.meet(stage, u, v, size);
        let s = stage.surface(&ray, &hit);
        let f = &stage.faces[self.tri as usize];
        let shade = match m.occlusion_texture {
            Some(t) if want.shade => stage.data(&t, crate::stage::uv_at(f, &hit)).x,
            _ => 1.0,
        };
        let strong = m.emission_strength;
        Look {
            color: s.color,
            alpha: stage.cover(&hit, ray.dir),
            metal: [shade, s.roughness, s.metallic],
            // The varnish lies over the relief, so its normal is the one without.
            normal: self.turned(s.coat_normal, s.normal),
            glow: if strong > 0.0 {
                s.emission / strong
            } else {
                Vec3::ZERO
            },
            coat: Vec2::new(s.coat, s.coat_roughness),
            sheen: s.sheen,
            count: 1.0,
        }
    }

    /// The normal `n` as the map sees it where the surface without its relief faces `base`.
    pub fn turned(&self, base: Vec3, n: Vec3) -> Vec3 {
        let Some((right, up)) = self.ways else {
            return Vec3::Z;
        };
        let right = (right - base * right.dot(base)).normalize_or_zero();
        let hand = base.cross(right).dot(up).signum();
        let up = base.cross(right) * hand;
        Vec3::new(n.dot(right), n.dot(up), n.dot(base).max(0.01)).normalize_or(Vec3::Z)
    }
}
