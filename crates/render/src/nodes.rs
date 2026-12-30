// SPDX-License-Identifier: MIT OR Apache-2.0
//! The nodes of materials, worked out where rays meet surfaces.

use crate::bvh::{Hit, Ray};
use crate::stage::{uv_at, Stage, Surface};
use glam::{Mat3, Mat4, Vec2, Vec3};
use relieve_scene::nodes::{Out, Program, Spot};
use relieve_scene::{Material, Texture};

/// How wide a pixel is, about, for each metre it is away.
pub(crate) const NEAR: f32 = 5e-4;

/// The nodes of a material, apart by when they are needed.
pub(crate) struct Nodes {
    pub main: Program,
    pub height: Option<Program>,
    pub alpha: Option<Program>,
    pub glow: Option<Program>,
    /// How many metres a height of 1 is.
    pub depth: f32,
}

impl Nodes {
    pub fn new(m: &Material) -> Result<Option<Nodes>, String> {
        let g = &m.nodes;
        let one = |out| g.compile(&[out]).map(|p| Some(p).filter(|p| !p.is_empty()));
        let all = Nodes {
            main: g.compile(&[
                Out::Color,
                Out::Metallic,
                Out::Roughness,
                Out::Coat,
                Out::CoatRoughness,
                Out::Sheen,
            ])?,
            height: one(Out::Height)?.filter(|_| g.depth != 0.0),
            alpha: one(Out::Alpha)?,
            glow: one(Out::Emission)?,
            depth: g.depth,
        };
        let any = !all.main.is_empty()
            || all.height.is_some()
            || all.alpha.is_some()
            || all.glow.is_some();
        Ok(any.then_some(all))
    }
}

/// A triangle in its object.
pub(crate) struct Local {
    pub corners: [Vec3; 3],
    pub thing: u32,
}

/// An object, for what its triangles share.
pub(crate) struct Thing {
    low: Vec3,
    /// One over its size, or 0 across a side without any.
    share: Vec3,
    /// From normals in the world to its own.
    turn: Mat3,
}

impl Thing {
    pub fn new(at: Mat4, bounds: Option<(Vec3, Vec3)>) -> Thing {
        let (low, high) = bounds.unwrap_or_default();
        let one = |s: f32| if s > 0.0 { 1.0 / s } else { 0.0 };
        let s = high - low;
        Thing {
            low,
            share: Vec3::new(one(s.x), one(s.y), one(s.z)),
            turn: Mat3::from_mat4(at).transpose(),
        }
    }
}

impl Stage {
    /// Where a point of a triangle is, for nodes. The point may lie outside of it.
    fn spot(&self, h: &Hit, dir: Vec3) -> Option<Spot> {
        let i = h.tri as usize;
        let (t, f) = (&self.tris[i], &self.faces[i]);
        let l = &self.locals[f.local? as usize];
        let thing = &self.things[l.thing as usize];
        let (u, v) = (h.u, h.v);
        let object = l.corners[0] * (1.0 - u - v) + l.corners[1] * u + l.corners[2] * v;
        let normal = if f.smooth {
            f.normals[0] * (1.0 - u - v) + f.normals[1] * u + f.normals[2] * v
        } else {
            t.ab.cross(t.ac)
        }
        .normalize_or(Vec3::Z);
        Some(Spot {
            uv: uv_at(f, h),
            object,
            whole: (object - thing.low) * thing.share,
            normal: (thing.turn * normal).normalize_or(Vec3::Z),
            facing: normal.dot(dir),
        })
    }

    fn work<'a>(&'a self, p: &'a Program, spot: &Spot) -> relieve_scene::nodes::Values<'a> {
        p.run(spot, |shown, uv| {
            let t = Texture {
                image: shown.image,
                wrap: shown.wrap,
                nearest: shown.nearest,
                ..Texture::default()
            };
            if shown.data {
                self.data(&t, uv)
            } else {
                self.color(&t, uv)
            }
        })
    }

    /// The one value of the program that `which` picks, if the material has it.
    pub(crate) fn noded(
        &self,
        h: &Hit,
        dir: Vec3,
        which: impl Fn(&Nodes) -> Option<&Program>,
    ) -> Option<Vec3> {
        let n = self.nodes[self.faces[h.tri as usize].material as usize].as_ref()?;
        let p = which(n)?;
        let values = self.work(p, &self.spot(h, dir)?);
        values.get(p.outs.first()?.0)
    }

    /// The normal of a surface with the relief its nodes give it.
    pub(crate) fn raised(&self, ray: &Ray, h: &Hit, normal: Vec3, side: f32) -> Vec3 {
        let i = h.tri as usize;
        let t = &self.tris[i];
        let depth = match &self.nodes[self.faces[i].material as usize] {
            Some(n) if n.height.is_some() => n.depth,
            _ => return normal,
        };
        // About as far as the next pixel is.
        let far = (h.t * NEAR).clamp(1e-6, 1e3);
        let right = normal.any_orthonormal_vector();
        let up = normal.cross(right);
        let (aa, ac, cc) = (t.ab.dot(t.ab), t.ab.dot(t.ac), t.ac.dot(t.ac));
        let det = aa * cc - ac * ac;
        if det <= 0.0 {
            return normal;
        }
        let height = |d: Vec3| {
            let (a, c) = (d.dot(t.ab), d.dot(t.ac));
            let by = Vec2::new(a * cc - c * ac, c * aa - a * ac) / det;
            let at = Hit {
                t: h.t,
                tri: h.tri,
                u: h.u + by.x,
                v: h.v + by.y,
            };
            let v = self.noded(&at, ray.dir, |n| n.height.as_ref());
            v.map_or(0.0, |v| v.x) * depth
        };
        let here = height(Vec3::ZERO);
        let slope = right * (height(right * far) - here) + up * (height(up * far) - here);
        (normal - slope * (side / far)).normalize_or(normal)
    }

    /// Puts what the nodes work out in place of the numbers of the material.
    pub(crate) fn nodes_on(&self, s: &mut Surface, ray: &Ray, h: &Hit) {
        let m = self.faces[h.tri as usize].material as usize;
        let Some(n) = self.nodes[m].as_ref().filter(|n| !n.main.is_empty()) else {
            return;
        };
        let Some(spot) = self.spot(h, ray.dir) else {
            return;
        };
        let v = self.work(&n.main, &spot);
        let color = |out| v.get(out).map(|c| c.clamp(Vec3::ZERO, Vec3::ONE));
        let number = |out| v.get(out).map(|c| c.x.clamp(0.0, 1.0));
        s.color = color(Out::Color).unwrap_or(s.color);
        s.metallic = number(Out::Metallic).unwrap_or(s.metallic);
        s.roughness = number(Out::Roughness).unwrap_or(s.roughness);
        if s.front || s.thin {
            s.coat = number(Out::Coat).unwrap_or(s.coat);
        }
        s.coat_roughness = number(Out::CoatRoughness).unwrap_or(s.coat_roughness);
        s.sheen = color(Out::Sheen).unwrap_or(s.sheen);
    }
}
