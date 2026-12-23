// SPDX-License-Identifier: MIT OR Apache-2.0
//! A scene made ready for rendering.

use crate::bvh::{Bvh, Hit, Ray, Tri};
use crate::lights::Lights;
use crate::nodes::{Local, Nodes, Thing};
use crate::sky::Sky;
use glam::{Mat3, Vec2, Vec3};
use rayon::prelude::*;
use relieve_scene::{
    AlphaMode, Around, Evaluator, Inside, Material, ObjectId, ObjectKind, Pixels, Scene, Texture,
    World, Wrap,
};
use std::collections::HashMap;

/// Points spread over a triangle: the middles of the sixteen alike that it is made of.
const AROUND: [(f32, f32); 16] = {
    let mut out = [(0.0, 0.0); 16];
    let (mut row, mut n) = (0, 0);
    while row < 4 {
        let mut i = 0;
        while i < 4 - row {
            let (u, v) = (i as f32, row as f32);
            out[n] = ((u + 1.0 / 3.0) / 4.0, (v + 1.0 / 3.0) / 4.0);
            n += 1;
            if i + row < 3 {
                out[n] = ((u + 2.0 / 3.0) / 4.0, (v + 2.0 / 3.0) / 4.0);
                n += 1;
            }
            i += 1;
        }
        row += 1;
    }
    out
};

/// What a triangle needs once it is hit.
pub(crate) struct Face {
    pub normals: [Vec3; 3],
    pub uvs: [Vec2; 3],
    pub material: u32,
    pub smooth: bool,
    /// Where it is in its object, if its material has nodes that may ask.
    pub local: Option<u32>,
    /// Its place among the lights, if it glows.
    pub light: Option<u32>,
}

/// A scene made ready: only what pictures show, all in the world.
pub struct Stage {
    pub(crate) tris: Vec<Tri>,
    pub(crate) faces: Vec<Face>,
    pub(crate) bvh: Bvh,
    pub(crate) materials: Vec<Material>,
    /// The inside of each material that has one that matters.
    pub(crate) insides: Vec<Option<Inside>>,
    pub(crate) nodes: Vec<Option<Nodes>>,
    pub(crate) locals: Vec<Local>,
    pub(crate) things: Vec<Thing>,
    pictures: HashMap<u32, Pixels>,
    pub(crate) lights: Lights,
    pub(crate) world: World,
    /// The light from all around, if a picture gives it.
    pub(crate) sky: Option<Sky>,
    pub(crate) transparent: bool,
    /// Pictures that could not be read, and why.
    pub warnings: Vec<String>,
    linear: [f32; 256],
}

/// A surface where a ray meets it.
pub(crate) struct Surface {
    pub at: Vec3,
    /// Lifted off the flat triangle to where its smooth shape would be, for rays that leave.
    pub raised: Vec3,
    /// Of the flat triangle, towards the ray.
    pub flat: Vec3,
    /// For shading, towards the ray.
    pub normal: Vec3,
    /// Whether the ray came from the side the face looks to.
    pub front: bool,
    pub color: Vec3,
    pub metallic: f32,
    pub roughness: f32,
    pub transmission: f32,
    pub thin: bool,
    pub ior: f32,
    pub coat: f32,
    pub coat_roughness: f32,
    /// The coat lies flat over the bumps.
    pub coat_normal: Vec3,
    pub sheen: Vec3,
    pub sheen_roughness: f32,
    pub emission: Vec3,
    pub light: Option<u32>,
}

impl Surface {
    /// About how much of white light it sends back, for telling noise from detail.
    pub fn look(&self) -> Vec3 {
        let shine = 0.04 * (1.0 - self.metallic);
        (self.color + shine + self.sheen * 0.5).min(Vec3::ONE)
    }
}

impl Stage {
    /// Makes a scene ready.
    pub fn new(scene: &Scene) -> Stage {
        Stage::gathered(scene, |_, _| {})
    }

    /// The same, telling the object and the corners in its mesh of each triangle in turn.
    pub(crate) fn gathered(scene: &Scene, mut each: impl FnMut(ObjectId, [usize; 3])) -> Stage {
        let places = scene.matrices();
        let mut ev = Evaluator::default();
        let mut materials = vec![Material::default()];
        let mut slots: HashMap<u32, u32> = HashMap::new();
        for m in &scene.materials {
            slots.insert(m.id, materials.len() as u32);
            materials.push(m.clone());
        }
        let mut warnings = Vec::new();
        let nodes: Vec<_> = materials
            .iter()
            .map(|m| {
                Nodes::new(m).unwrap_or_else(|e| {
                    warnings.push(format!("the nodes of “{}” cannot be used: {e}", m.name));
                    None
                })
            })
            .collect();
        let (mut tris, mut faces) = (Vec::new(), Vec::new());
        let (mut locals, mut things) = (Vec::new(), Vec::new());
        for o in &scene.objects {
            let (Some(data), Some(at)) = (o.mesh(), places.get(&o.id)) else {
                continue;
            };
            if !o.rendered || !at.is_finite() {
                continue;
            }
            let mesh = &ev.get(scene, o.id, data).mesh;
            let corner_normals = mesh.corner_normals(data.smooth_angle.to_radians());
            let turn = Mat3::from_mat4(*at).inverse().transpose();
            let thing = things.len() as u32;
            things.push(Thing::new(*at, mesh.bounds()));
            let mirrored = at.determinant() < 0.0;
            for f in 0..mesh.face_count() {
                let r = mesh.range(f);
                let material = data
                    .slot(mesh.material(f))
                    .and_then(|m| slots.get(&m).copied())
                    .unwrap_or(0);
                mesh.triangles_of(f, |mut t| {
                    if mirrored {
                        t.swap(1, 2);
                    }
                    let c = t.map(|i| r.start + i);
                    let [a, b, d] = c
                        .map(|c| at.transform_point3(mesh.positions()[mesh.corners()[c] as usize]));
                    let tri = Tri {
                        a,
                        ab: b - a,
                        ac: d - a,
                    };
                    let n = tri.ab.cross(tri.ac);
                    if !n.is_finite() || n == Vec3::ZERO {
                        return;
                    }
                    let flat = n.normalize_or(Vec3::Z);
                    let local = nodes[material as usize].is_some().then(|| {
                        locals.push(Local {
                            corners: c.map(|c| mesh.positions()[mesh.corners()[c] as usize]),
                            thing,
                        });
                        locals.len() as u32 - 1
                    });
                    let normals = c.map(|c| {
                        let n = corner_normals.get(c).copied().unwrap_or_default();
                        let n = (turn * n).normalize_or(flat);
                        if n.is_finite() {
                            n
                        } else {
                            flat
                        }
                    });
                    each(o.id, c);
                    tris.push(tri);
                    faces.push(Face {
                        smooth: normals.iter().any(|n| n.dot(flat) < 0.99999),
                        normals,
                        uvs: c.map(|c| mesh.uvs().get(c).copied().unwrap_or_default()),
                        material,
                        local,
                        light: None,
                    });
                });
            }
        }
        let wanted: Vec<_> = scene
            .images
            .iter()
            .filter(|i| materials.iter().flat_map(|m| m.images()).any(|t| t == i.id))
            .collect();
        let read: Vec<_> = wanted.par_iter().map(|i| (i.id, i.decode())).collect();
        let mut pictures = HashMap::new();
        for (id, r) in read {
            match r {
                Ok(p) => {
                    pictures.insert(id, p);
                }
                Err(e) => warnings.push(e),
            }
        }
        let around = scene.sky_picture().and_then(|i| match Around::read(i) {
            Ok(a) => Some(a),
            Err(e) => {
                warnings.push(e);
                None
            }
        });
        let sky = around.map(|a| Sky::new(a, &scene.world));
        let mut linear = [0.0; 256];
        for (i, l) in linear.iter_mut().enumerate() {
            let v = i as f32 / 255.0;
            *l = if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            };
        }
        let bvh = Bvh::new(&tris);
        let mut stage = Stage {
            tris,
            faces,
            bvh,
            insides: materials
                .iter()
                .map(|m| Some(m.inside()).filter(|i| *i != Inside::default() || m.is_veil()))
                .collect(),
            materials,
            nodes,
            locals,
            things,
            pictures,
            lights: Lights::default(),
            world: scene.world,
            sky,
            transparent: scene.render.transparent,
            warnings,
            linear,
        };
        let mut lights = Lights::default();
        let size = scene
            .bounds()
            .map_or(1.0, |(lo, hi)| (hi - lo).length().max(1e-3) * 0.5);
        for o in &scene.objects {
            if let (ObjectKind::Light(l), Some(at), true) = (&o.kind, places.get(&o.id), o.rendered)
            {
                lights.add(l, *at, size);
            }
        }
        for i in 0..stage.faces.len() {
            let m = &stage.materials[stage.faces[i].material as usize];
            let noded = stage.nodes[stage.faces[i].material as usize]
                .as_ref()
                .is_some_and(|n| n.glow.is_some());
            let even = m.emission * m.emission_strength;
            if !noded && even == Vec3::ZERO {
                continue;
            }
            // Enough of them that what glows between two others is seldom missed, for a light that
            // is thought dimmer than it is makes specks.
            let mean = if noded || m.emission_texture.is_some() {
                let ahead = stage.tris[i].ab.cross(stage.tris[i].ac);
                let ahead = -ahead.normalize_or(Vec3::Z);
                let sum: Vec3 = AROUND
                    .iter()
                    .map(|(u, v)| stage.glow(i as u32, *u, *v, ahead))
                    .sum();
                sum / AROUND.len() as f32
            } else {
                even
            };
            if mean != Vec3::ZERO {
                let both = m.double_sided;
                stage.faces[i].light = lights.add_face(&stage.tris[i], i as u32, mean, both);
            }
        }
        if let Some(s) = &stage.sky {
            lights.add_sky(s.power(), size);
        }
        lights.finish();
        stage.lights = lights;
        stage
    }

    /// The light from all around that comes from `d`, and how likely a light sample was to look
    /// there.
    pub(crate) fn beyond(&self, d: Vec3) -> (Vec3, f32) {
        match &self.sky {
            Some(s) => (s.light(d), s.chance(d) * self.lights.share_of_sky()),
            None => (self.world.light(d), 0.0),
        }
    }

    /// How many triangles there are.
    pub fn triangle_count(&self) -> usize {
        self.tris.len()
    }

    /// The picture at a place, between pixels, with colours made linear.
    pub(crate) fn color(&self, t: &Texture, uv: Vec2) -> glam::Vec4 {
        self.pick(t, uv, |p| {
            glam::Vec4::new(
                self.linear[p[0] as usize],
                self.linear[p[1] as usize],
                self.linear[p[2] as usize],
                p[3] as f32 / 255.0,
            )
        })
    }

    /// The picture at a place as plain numbers.
    pub(crate) fn data(&self, t: &Texture, uv: Vec2) -> glam::Vec4 {
        self.pick(t, uv, |p| {
            glam::Vec4::from_array(p.map(|v| v as f32 / 255.0))
        })
    }

    fn pick(&self, t: &Texture, uv: Vec2, read: impl Fn([u8; 4]) -> glam::Vec4) -> glam::Vec4 {
        let Some(p) = self.pictures.get(&t.image) else {
            return glam::Vec4::ONE;
        };
        let q = t.place(uv);
        let (w, h) = (p.width as i64, p.height as i64);
        if !q.is_finite() || w == 0 || h == 0 {
            return glam::Vec4::ONE;
        }
        let wrap = |i: i64, n: i64, how: Wrap| match how {
            Wrap::Repeat => i.rem_euclid(n),
            Wrap::Clamp => i.clamp(0, n - 1),
            Wrap::Mirror => {
                let k = i.rem_euclid(2 * n);
                if k < n {
                    k
                } else {
                    2 * n - 1 - k
                }
            }
        };
        let at = |x: i64, y: i64| {
            let (x, y) = (wrap(x, w, t.wrap[0]), wrap(y, h, t.wrap[1]));
            // The first row of the picture is its top.
            let i = ((h - 1 - y) * w + x) as usize * 4;
            read([p.rgba[i], p.rgba[i + 1], p.rgba[i + 2], p.rgba[i + 3]])
        };
        // Far enough out to be lost in rounding, and no farther than whole numbers go.
        let q = q.clamp(Vec2::splat(-1e6), Vec2::splat(1e6));
        let (x, y) = (q.x * w as f32, q.y * h as f32);
        if t.nearest {
            return at(x.floor() as i64, y.floor() as i64);
        }
        let (x, y) = (x - 0.5, y - 0.5);
        let (i, j) = (x.floor(), y.floor());
        let (fx, fy) = (x - i, y - j);
        let (i, j) = (i as i64, j as i64);
        at(i, j)
            .lerp(at(i + 1, j), fx)
            .lerp(at(i, j + 1).lerp(at(i + 1, j + 1), fx), fy)
    }

    /// How much of the surface is there where the ray hits it.
    pub(crate) fn cover(&self, h: &Hit, dir: Vec3) -> f32 {
        let f = &self.faces[h.tri as usize];
        let m = &self.materials[f.material as usize];
        if m.alpha_mode == AlphaMode::Opaque {
            return 1.0;
        }
        let a = match self.noded(h, dir, |n| n.alpha.as_ref()) {
            Some(v) => v.x.clamp(0.0, 1.0),
            None => {
                let picture = m.base_texture.as_ref();
                m.alpha * picture.map_or(1.0, |t| self.data(t, uv_at(f, h)).w)
            }
        };
        match m.alpha_mode {
            AlphaMode::Mask(cut) => {
                if a >= cut {
                    1.0
                } else {
                    0.0
                }
            }
            _ => a,
        }
    }

    /// Whether no surface lets light through because of its alpha.
    pub(crate) fn is_opaque(&self, tri: u32) -> bool {
        let f = &self.faces[tri as usize];
        self.materials[f.material as usize].alpha_mode == AlphaMode::Opaque
    }

    /// The inside that begins or ends at a face, if light can get there.
    pub(crate) fn inside(&self, tri: u32) -> Option<u32> {
        let i = self.faces[tri as usize].material;
        self.insides[i as usize].map(|_| i)
    }

    /// Whether a ray goes in where it meets a face, rather than out.
    pub(crate) fn enters(&self, h: &Hit, dir: Vec3) -> bool {
        let t = &self.tris[h.tri as usize];
        t.ab.cross(t.ac).dot(dir) < 0.0
    }

    /// Whether a face is nothing but the edge of an inside.
    pub(crate) fn is_veil(&self, tri: u32) -> bool {
        self.materials[self.faces[tri as usize].material as usize].is_veil()
    }

    /// The light a glowing face gives off at a point of it, for a ray that goes along `dir`.
    pub(crate) fn glow(&self, tri: u32, u: f32, v: f32, dir: Vec3) -> Vec3 {
        let f = &self.faces[tri as usize];
        let m = &self.materials[f.material as usize];
        let h = Hit { t: 0.0, tri, u, v };
        if let Some(v) = self.noded(&h, dir, |n| n.glow.as_ref()) {
            return v.max(Vec3::ZERO) * m.emission_strength;
        }
        let e = m.emission * m.emission_strength;
        match &m.emission_texture {
            Some(t) if e != Vec3::ZERO => e * self.color(t, uv_at(f, &h)).truncate(),
            _ => e,
        }
    }

    /// Everything about the surface where the ray meets it.
    pub(crate) fn surface(&self, ray: &Ray, h: &Hit) -> Surface {
        let i = h.tri as usize;
        let (t, f) = (&self.tris[i], &self.faces[i]);
        let m = &self.materials[f.material as usize];
        let weights = [1.0 - h.u - h.v, h.u, h.v];
        let at = t.a + t.ab * h.u + t.ac * h.v;
        let flat = t.ab.cross(t.ac).normalize_or(Vec3::Z);
        let front = ray.dir.dot(flat) < 0.0;
        let side = if front { 1.0 } else { -1.0 };
        let flat = flat * side;
        let uv = uv_at(f, h);
        let mut normal = flat;
        let mut raised = at;
        if f.smooth {
            normal = ((f.normals[0] * weights[0]
                + f.normals[1] * weights[1]
                + f.normals[2] * weights[2])
                * side)
                .normalize_or(flat);
            // Hanika, “Hacking the Shadow Terminator”, 2021.
            let corners = [t.a, t.a + t.ab, t.a + t.ac];
            let mut up = Vec3::ZERO;
            for k in 0..3 {
                let n = f.normals[k] * side;
                up -= n * (at - corners[k]).dot(n).min(0.0) * weights[k];
            }
            raised = at + up;
        }
        let coat_normal = towards(normal, ray.dir, flat);
        if let Some(tex) = m.normal_texture.filter(|_| m.normal_strength > 0.0) {
            let (d1, d2) = (f.uvs[1] - f.uvs[0], f.uvs[2] - f.uvs[0]);
            let det = d1.perp_dot(d2);
            if det.abs() > 1e-12 {
                let right = (t.ab * d2.y - t.ac * d1.y) / det;
                let up = (t.ac * d1.x - t.ab * d2.x) / det;
                let right = (right - normal * right.dot(normal)).normalize_or_zero();
                let hand = normal.cross(right).dot(up).signum();
                let up = normal.cross(right) * hand;
                let n = self.data(&tex, uv).truncate() * 2.0 - 1.0;
                let k = m.normal_strength;
                normal = (right * n.x * k + up * n.y * k + normal * n.z.max(0.01) * side.abs())
                    .normalize_or(normal);
            }
        }
        normal = self.raised(ray, h, normal, side);
        normal = towards(normal, ray.dir, flat);
        let mut color = m.base_color;
        if let Some(t) = &m.base_texture {
            color *= self.color(t, uv).truncate();
        }
        let (mut metallic, mut roughness) = (m.metallic, m.roughness);
        if let Some(t) = &m.rough_metal_texture {
            let d = self.data(t, uv);
            roughness *= d.y;
            metallic *= d.z;
        }
        let mut surface = Surface {
            at,
            raised,
            flat,
            normal,
            front,
            color,
            metallic,
            roughness,
            transmission: m.transmission,
            thin: m.thin,
            ior: m.ior.max(1.0001),
            coat: if front || m.thin { m.coat } else { 0.0 },
            coat_roughness: m.coat_roughness,
            coat_normal,
            sheen: m.sheen,
            sheen_roughness: m.sheen_roughness,
            emission: if front || m.double_sided {
                self.glow(h.tri, h.u, h.v, ray.dir)
            } else {
                Vec3::ZERO
            },
            light: f.light,
        };
        self.nodes_on(&mut surface, ray, h);
        surface
    }
}

/// A normal that leans away from the eye would be black; this one does not.
fn towards(normal: Vec3, dir: Vec3, flat: Vec3) -> Vec3 {
    let lean = normal.dot(-dir);
    if lean < 0.01 {
        (normal - dir * (0.01 - lean)).normalize_or(flat)
    } else {
        normal
    }
}

pub(crate) fn uv_at(f: &Face, h: &Hit) -> Vec2 {
    f.uvs[0] * (1.0 - h.u - h.v) + f.uvs[1] * h.u + f.uvs[2] * h.v
}
