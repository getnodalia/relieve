// SPDX-License-Identifier: MIT OR Apache-2.0
//! Shade, light and the detail of finer meshes as pictures on a surface.
//!
//! The spots of each pixel are found as in [`crate::bake`]. Shade and light are gathered there
//! with paths, as the renderer does it, and cleaned the way it cleans its pictures. Detail is what
//! the nearest of the finer surfaces is like along a line through the spot.

use crate::bake::{
    bake_in, bins, byte, past, spread, srgb, Flat, Frame, Look, Pixel, Sheet, Way, BAND, SPOTS,
    STOPPED,
};
use crate::bvh::{Hit, Ray};
use crate::film::Film;
use crate::sample::Sampler;
use crate::stage::Stage;
use crate::trace::Spot;
use crate::{MAX_BAKED, MIN_BAKED};
use glam::{Mat3, Vec3};
use rayon::prelude::*;
use relieve_mesh::Mesh;
use relieve_scene::{Evaluator, Material, MaterialId, ObjectId, Scene, Texture, World};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// The fewest paths per pixel; with fewer the noise cannot be told from the rest.
pub const MIN_PATHS: u32 = 4;
/// The most.
pub const MAX_PATHS: u32 = 4096;

/// How far along a [`bake_onto`] is, and whether it is to stop, for another thread.
#[derive(Debug, Default)]
pub struct Watch {
    /// Set it to end early.
    pub stop: AtomicBool,
    done: AtomicUsize,
    total: AtomicUsize,
}

impl Watch {
    /// The share that is done, from 0 to 1.
    pub fn share(&self) -> f32 {
        let total = self.total.load(Ordering::Relaxed).max(1);
        (self.done.load(Ordering::Relaxed) as f32 / total as f32).min(1.0)
    }

    /// Says how far along it is.
    pub fn at(&self, done: usize, total: usize) {
        self.total.store(total, Ordering::Relaxed);
        self.done.store(done, Ordering::Relaxed);
    }

    fn step(&self) {
        self.done.fetch_add(1, Ordering::Relaxed);
    }
}

/// What [`bake_onto`] puts into pictures.
#[derive(Clone, Debug, PartialEq)]
pub enum Onto {
    /// How much of the sky each place sees.
    Shade,
    /// The light that falls there, in the colour of the surface.
    Light,
    /// What the surface of finer objects is like there.
    Detail {
        /// The finer ones.
        from: Vec<ObjectId>,
        /// Their materials too, not only their shape.
        color: bool,
        /// How much of the sky they see too.
        shade: bool,
    },
}

/// How [`bake_onto`] is to work.
#[derive(Clone, Debug, PartialEq)]
pub struct Bake {
    /// What to put there.
    pub what: Onto,
    /// Pixels each way.
    pub size: u32,
    /// Paths per pixel, for shade and light.
    pub paths: u32,
    /// How far, in metres, shade comes from, and finer surfaces are looked for; 0 goes by the size
    /// of each object.
    pub far: f32,
}

/// Puts shade, light or detail into pictures on `objects`, each with materials of its own, and
/// gives back the scene and what could not be kept.
///
/// Every object gets a new texture map if its own shows two places in the same pixels, and loses
/// its modifiers to it.
pub fn bake_onto(
    scene: &Scene,
    objects: &[ObjectId],
    how: &Bake,
    watch: &Watch,
) -> Result<(Scene, Vec<String>), String> {
    let mut seen = HashSet::new();
    let targets: Vec<ObjectId> = objects
        .iter()
        .copied()
        .filter(|id| scene.object(*id).is_some_and(|o| o.mesh().is_some()) && seen.insert(*id))
        .collect();
    if targets.is_empty() {
        return Err("no mesh to make pictures for".into());
    }
    let size = how.size.clamp(MIN_BAKED, MAX_BAKED);
    let far = if how.far.is_finite() {
        how.far.max(0.0)
    } else {
        0.0
    };
    let paths = how.paths.clamp(MIN_PATHS, MAX_PATHS);
    let bands = (size as usize).div_ceil(BAND);
    watch.total.store(targets.len() * bands, Ordering::Relaxed);
    // Light takes the place of the whole material, and detail that of its relief.
    let plain = how.what != Onto::Shade;
    let way = Way::Map { plain };
    let (mut out, mut warnings) = bake_in(scene, &targets, size, way, &watch.stop, |_, _| {})?;
    let ready = out.clone();
    // What the light and the shade come from.
    let mut around = ready.clone();
    around.render.transparent = false;
    let fine = match &how.what {
        Onto::Detail { from, .. } => {
            let from: HashSet<ObjectId> = from
                .iter()
                .copied()
                .filter(|id| !targets.contains(id))
                .collect();
            around.world = World::default();
            for o in &mut around.objects {
                o.rendered = from.contains(&o.id);
            }
            true
        }
        _ => {
            for o in &mut around.objects {
                o.rendered |= targets.contains(&o.id);
            }
            false
        }
    };
    let mut corners = Vec::new();
    let stage = Stage::gathered(&around, |id, c| corners.push((id, c)));
    warnings.extend(stage.warnings.iter().cloned());
    if fine && stage.tris.is_empty() {
        return Err("there is no finer mesh to take the detail from".into());
    }
    let mut ev = Evaluator::default();
    let places = ready.matrices();
    let mut own = Own::new(&ready);
    for id in &targets {
        let Some(o) = ready.object(*id) else { continue };
        let Some(data) = o.mesh() else { continue };
        let mesh = ev.get(&ready, *id, data).mesh.clone();
        let place = places.get(id).copied().unwrap_or_default();
        let wide = (mesh.bounds()).map_or(1.0, |(lo, hi)| {
            let [x, y, z] = Mat3::from_mat4(place)
                .to_cols_array_2d()
                .map(Vec3::from_array);
            let stretch = Vec3::new(x.length(), y.length(), z.length());
            ((hi - lo) * stretch).length()
        });
        let flats_of = |list: &[(ObjectId, [usize; 3])]| -> Vec<Flat> {
            (list.iter().enumerate())
                .filter(|(_, (of, _))| of == id)
                .map(|(i, (_, c))| Flat {
                    tri: i as u32,
                    uv: c.map(|c| mesh.uvs().get(c).copied().unwrap_or_default()),
                })
                .collect()
        };
        let mut set = Pictures::default();
        match &how.what {
            Onto::Shade | Onto::Light => {
                let lit = how.what == Onto::Light;
                let flats = flats_of(&corners);
                let reach = if far > 0.0 { far } else { wide * 0.5 };
                let gather = Gather {
                    size,
                    paths,
                    lit,
                    far: reach,
                    bounces: ready.render.bounces,
                };
                let sheet = gather
                    .sheet(&stage, &stage, &flats, watch, |f, u, v| {
                        Some(f.meet(&stage, u, v, size))
                    })
                    .ok_or(STOPPED)?;
                if lit {
                    set.light(&sheet, &mut out, &o.name)?;
                } else {
                    set.shade(&sheet, &mut out, &o.name)?;
                    if set.shade == Some(None) {
                        warnings.push(format!(
                            "“{}” has the same shade all over, so it needs no picture",
                            o.name
                        ));
                    }
                }
            }
            Onto::Detail { color, shade, .. } => {
                let mut alone = ready.clone();
                alone.world = World::default();
                for o in &mut alone.objects {
                    o.rendered = o.id == *id;
                }
                let mut list = Vec::new();
                let coarse = Stage::gathered(&alone, |id, c| list.push((id, c)));
                let flats = flats_of(&list);
                let turn = Mat3::from_mat4(place).inverse().transpose();
                let soft = soft_normals(&mesh);
                let ahead: Vec<[Vec3; 3]> = list
                    .iter()
                    .map(|(_, c)| {
                        c.map(|c| {
                            let v = mesh.corners().get(c).copied().unwrap_or_default();
                            let n = soft.get(v as usize).copied().unwrap_or_default();
                            (turn * n).normalize_or_zero()
                        })
                    })
                    .collect();
                let reach = if far > 0.0 { far } else { wide * 0.1 };
                let line = Line {
                    coarse: &coarse,
                    fine: &stage,
                    ahead: &ahead,
                    far: reach,
                };
                let (all, lost) = (AtomicUsize::new(0), AtomicUsize::new(0));
                let sheet = Sheet::new(&coarse, &flats, size, &watch.stop, |f, u, v| {
                    all.fetch_add(1, Ordering::Relaxed);
                    let look = line.look(f, u, v, size);
                    lost.fetch_add(usize::from(look.is_none()), Ordering::Relaxed);
                    look
                })
                .ok_or(STOPPED)?;
                let (all, lost) = (all.into_inner(), lost.into_inner());
                if lost >= all {
                    return Err(format!(
                        "nothing finer was found near “{}”; bring them together or look farther",
                        o.name
                    ));
                }
                if lost * 50 > all {
                    warnings.push(format!(
                        "{} % of “{}” has nothing finer near it, and took after what is around",
                        (lost * 100 / all).max(1),
                        o.name
                    ));
                }
                set.detail(&sheet, *color, &mut out, &o.name)?;
                if *shade {
                    let gather = Gather {
                        size,
                        paths,
                        lit: false,
                        far: wide * 0.5,
                        bounces: 0,
                    };
                    let sheet = gather
                        .sheet(&coarse, &stage, &flats, watch, |f, u, v| line.find(f, u, v))
                        .ok_or(STOPPED)?;
                    set.shade(&sheet, &mut out, &o.name)?;
                }
            }
        }
        let mirrors = data.slots.iter().flatten().any(|m| {
            (ready.material(*m)).is_some_and(|m| m.metallic > 0.5 || m.transmission > 0.0)
        });
        if how.what == Onto::Light && mirrors {
            warnings.push(format!(
                "pictures of light cannot hold what “{}” mirrors or lets through",
                o.name
            ));
        }
        own.give(&mut out, *id, |m| set.put_on(m));
    }
    Ok((out, warnings))
}

/// The mean normal of the faces around each vertex, so that lines along them leave no gaps.
fn soft_normals(mesh: &Mesh) -> Vec<Vec3> {
    let mut out = vec![Vec3::ZERO; mesh.positions().len()];
    for f in 0..mesh.face_count() {
        let from = mesh.range(f).start;
        mesh.triangles_of(f, |t| {
            let v = t.map(|i| mesh.corners()[from + i] as usize);
            let p = v.map(|v| mesh.positions()[v]);
            // By the angle at the corner, so that how a face is cut does not matter.
            let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
            for k in 0..3 {
                let (a, b) = (p[(k + 1) % 3] - p[k], p[(k + 2) % 3] - p[k]);
                let turn = a.normalize_or_zero().dot(b.normalize_or_zero());
                out[v[k]] += n * turn.clamp(-1.0, 1.0).acos();
            }
        });
    }
    out
}

/// Finds the finer surface along the lines through a coarse one.
struct Line<'a> {
    coarse: &'a Stage,
    fine: &'a Stage,
    /// Where the lines go at the corners of each coarse triangle.
    ahead: &'a [[Vec3; 3]],
    far: f32,
}

impl Line<'_> {
    /// The nearest place, on either side, that faces the same way.
    fn find(&self, f: &Frame, u: f32, v: f32) -> Option<(Ray, Hit)> {
        let t = self.coarse.tris.get(f.tri as usize)?;
        let n = self.ahead.get(f.tri as usize)?;
        let at = t.a + t.ab * u + t.ac * v;
        let flat = t.ab.cross(t.ac).normalize_or(Vec3::Z);
        let n = (n[0] * (1.0 - u - v) + n[1] * u + n[2] * v).normalize_or(flat);
        let ray = Ray {
            from: at + n * self.far,
            dir: -n,
        };
        let mut best: Option<Hit> = None;
        self.fine.bvh.every(&ray, self.far * 2.0, |h| {
            let off = (h.t - self.far).abs();
            let nearer = best.is_none_or(|b| off < (b.t - self.far).abs());
            if nearer && self.fine.enters(&h, ray.dir) && !self.fine.is_veil(h.tri) {
                best = Some(h);
            }
            true
        });
        best.map(|h| (ray, h))
    }

    fn look(&self, f: &Frame, u: f32, v: f32, size: u32) -> Option<Look> {
        let (ray, hit) = self.find(f, u, v)?;
        let near = Hit {
            // As far off as makes a pixel of the picture one of the renderer's.
            t: f.wide / size as f32 / crate::nodes::NEAR,
            ..hit
        };
        let s = self.fine.surface(&ray, &near);
        let (from, on) = f.meet(self.coarse, u, v, size);
        let base = self.coarse.surface(&from, &on).coat_normal;
        Some(Look {
            color: s.color,
            alpha: self.fine.cover(&hit, ray.dir),
            metal: [1.0, s.roughness, s.metallic],
            normal: f.turned(base, s.normal),
            glow: s.emission,
            count: 1.0,
            ..Look::default()
        })
    }
}

/// Gathers shade or light for the pixels of a picture.
struct Gather {
    size: u32,
    paths: u32,
    lit: bool,
    far: f32,
    bounces: u32,
}

impl Gather {
    /// `find` tells where on `there` a spot on `stage` is. The light is in `glow` of the pixels
    /// and the shade in the first of `metal`. `None` if it was stopped.
    fn sheet(
        &self,
        stage: &Stage,
        there: &Stage,
        flats: &[Flat],
        watch: &Watch,
        find: impl Fn(&Frame, f32, f32) -> Option<(Ray, Hit)> + Sync,
    ) -> Option<Sheet> {
        let n = self.size as usize;
        let bins = bins(flats, n);
        let mut film = Film::to_clean(self.size, self.size);
        film.sum
            .par_chunks_mut(n * BAND)
            .zip(film.guides.par_chunks_mut(n * BAND))
            .zip(&bins)
            .enumerate()
            .for_each(|(b, ((sums, guides), bin))| {
                let from = b * BAND;
                let mut spots: Vec<([Option<Lit>; SPOTS.len()], usize)> =
                    vec![([None; SPOTS.len()], 0); sums.len()];
                for f in bin.iter().filter_map(|i| flats.get(*i as usize)) {
                    let frame = Frame::new(stage, f);
                    f.pixels(n, from..from + sums.len() / n, &SPOTS, |i, u, v| {
                        let Some((list, count)) = spots.get_mut(i - from * n) else {
                            return;
                        };
                        let Some(slot) = list.get_mut(*count) else {
                            return;
                        };
                        if let Some((ray, hit)) = find(&frame, u, v) {
                            let s = there.surface(&ray, &hit);
                            *slot = Some(Lit {
                                spot: Spot::new(&s, self.lit),
                                color: s.color,
                                own: s.emission,
                            });
                            *count += 1;
                        }
                    });
                }
                for (i, (((list, count), sum), guide)) in
                    spots.iter().zip(sums).zip(guides).enumerate()
                {
                    if watch.stop.load(Ordering::Relaxed) {
                        return;
                    }
                    if *count == 0 {
                        continue;
                    }
                    for pass in 0..self.paths {
                        // In pairs, so that both halves of the film see the same spots.
                        let at = pass as usize / 2 % count;
                        let Some(l) = list.get(at).copied().flatten() else {
                            continue;
                        };
                        let mut s = Sampler::new((from * n + i) as u32, pass);
                        let (light, color) = if self.lit {
                            let l1 = l.spot.light(there, self.bounces, &mut s);
                            (l.color * l1 + l.own, l.color)
                        } else {
                            (Vec3::splat(l.spot.open(there, self.far, &mut s)), Vec3::ONE)
                        };
                        for (k, v) in sum.iter_mut().zip([light.x, light.y, light.z, 1.0]) {
                            *k += v;
                        }
                        guide.add(light, color, l.spot.normal, pass % 2 == 1);
                    }
                }
                watch.step();
            });
        if watch.stop.load(Ordering::Relaxed) {
            return None;
        }
        film.passes = self.paths;
        let film = film.clean(&watch.stop)?;
        let mut mean = Look::default();
        let mut pixels: Vec<Pixel> = film
            .light()
            .into_iter()
            .map(|[r, g, b, there]| {
                if there <= 0.0 {
                    return Pixel::default();
                }
                let light = Vec3::new(r, g, b).max(Vec3::ZERO);
                mean.add(&Look {
                    glow: light,
                    count: 1.0,
                    ..Look::default()
                });
                Pixel {
                    there: true,
                    metal: [byte(light.x); 3],
                    glow: light,
                    ..Pixel::default()
                }
            })
            .collect();
        spread(&mut pixels, n);
        Some(Sheet {
            size: self.size,
            pixels,
            mean: mean.mean(),
            uneven: false,
            past: past(flats),
        })
    }
}

/// A spot with the colour it has and the light it gives off.
#[derive(Clone, Copy)]
struct Lit {
    spot: Spot,
    color: Vec3,
    own: Vec3,
}

/// A picture, or `None` within for one that is the same all over.
type Made = Option<Option<Texture>>;

/// What an object gets.
#[derive(Default)]
struct Pictures {
    shade: Made,
    normal: Made,
    /// Colour, then roughness and metal, then light, and what they are on the whole.
    look: Option<([Option<Texture>; 3], Look, f32)>,
    /// The light on it, which is all there is to see then.
    light: Option<(Option<Texture>, Vec3)>,
}

impl Pictures {
    fn shade(&mut self, s: &Sheet, out: &mut Scene, name: &str) -> Result<(), String> {
        self.shade = Some(s.picture(out, &format!("{name} shade"), |p| p.metal)?);
        Ok(())
    }

    fn light(&mut self, s: &Sheet, out: &mut Scene, name: &str) -> Result<(), String> {
        let (t, most) = glow(s, out, &format!("{name} light"))?;
        let even = t.is_none();
        self.light = Some((t, if even { s.mean.glow } else { Vec3::splat(most) }));
        Ok(())
    }

    fn detail(
        &mut self,
        s: &Sheet,
        color: bool,
        out: &mut Scene,
        name: &str,
    ) -> Result<(), String> {
        self.normal = Some(s.picture(out, &format!("{name} relief"), |p| p.normal)?);
        if color {
            let c = s.picture(out, &format!("{name} color"), |p| p.color)?;
            let m = s.picture(out, &format!("{name} surface"), |p| p.metal)?;
            let (g, most) = glow(s, out, &format!("{name} glow"))?;
            self.look = Some(([c, m, g], s.mean, most));
        }
        Ok(())
    }

    fn put_on(&self, m: &mut Material) {
        if let Some((t, strength)) = &self.light {
            // Nothing is left for lamps to show, not even a shine.
            m.base_color = Vec3::ZERO;
            m.metallic = 0.0;
            m.roughness = 1.0;
            m.ior = 1.0;
            m.transmission = 0.0;
            m.coat = 0.0;
            m.sheen = Vec3::ZERO;
            m.rough_metal_texture = None;
            m.normal_texture = None;
            m.occlusion_texture = None;
            m.emission = *strength;
            m.emission_strength = 1.0;
            m.emission_texture = *t;
        }
        if let Some((t, mean, most)) = &self.look {
            m.base_texture = t[0];
            m.base_color = if t[0].is_some() {
                Vec3::ONE
            } else {
                mean.color
            };
            m.rough_metal_texture = t[1];
            let [_, rough, metal] = mean.metal;
            m.roughness = if t[1].is_some() { 1.0 } else { rough };
            m.metallic = if t[1].is_some() { 1.0 } else { metal };
            m.emission_texture = t[2];
            m.emission_strength = 1.0;
            m.emission = if t[2].is_some() {
                Vec3::splat(*most)
            } else {
                mean.glow
            };
        }
        if let Some(t) = &self.normal {
            m.normal_texture = *t;
            m.normal_strength = 1.0;
        }
        if let Some(t) = &self.shade {
            m.occlusion_texture = *t;
        }
    }
}

/// The light in a sheet as a picture, and what to multiply it with.
fn glow(s: &Sheet, out: &mut Scene, name: &str) -> Result<(Option<Texture>, f32), String> {
    let most = (s.pixels.iter())
        .map(|p| p.glow.max_element())
        .fold(0.0, f32::max);
    let t = s.picture(out, name, |p| srgb(p.glow / most.max(1e-9)))?;
    Ok((t, most))
}

/// Sees to it that what an object gets shows on no other.
struct Own {
    /// On how many objects each material is.
    uses: HashMap<MaterialId, usize>,
}

impl Own {
    fn new(scene: &Scene) -> Own {
        let mut uses = HashMap::new();
        for d in scene.objects.iter().filter_map(|o| o.mesh()) {
            let its: HashSet<MaterialId> = d.slots.iter().flatten().copied().collect();
            for m in its {
                *uses.entry(m).or_default() += 1;
            }
        }
        Own { uses }
    }

    fn give(&mut self, out: &mut Scene, id: ObjectId, change: impl Fn(&mut Material)) {
        let slots = match out.object(id).and_then(|o| o.mesh()) {
            Some(d) => d.slots.clone(),
            None => return,
        };
        let mut new: HashMap<MaterialId, MaterialId> = HashMap::new();
        for old in slots.iter().flatten() {
            if new.contains_key(old) {
                continue;
            }
            let Some(m) = out.material(*old).cloned() else {
                continue;
            };
            let left = self.uses.entry(*old).or_default();
            let its = if *left > 1 {
                *left -= 1;
                out.add_material(m)
            } else {
                *old
            };
            new.insert(*old, its);
            if let Some(m) = out.materials.iter_mut().find(|m| m.id == its) {
                change(m);
            }
        }
        if let Some(d) = out.object_mut(id).and_then(|o| o.mesh_mut()) {
            for s in d.slots.iter_mut().flatten() {
                *s = new.get(s).copied().unwrap_or(*s);
            }
        }
    }
}
