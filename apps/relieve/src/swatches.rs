// SPDX-License-Identifier: MIT OR Apache-2.0
//! Small pictures of what each node of a material gives, worked out aside.

use crate::graph::SHOWN;
use egui::{Color32, ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use glam::{Vec2, Vec3, Vec4};
use relieve_scene::nodes::{Graph, Link, NodeId, Shown, SocketKind, Spot};
use relieve_scene::{Image, Material, Wrap};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, PoisonError};

/// How many points across and down.
const SIZE: [usize; 2] = [160, SHOWN as usize];

type Bounds = Option<(Vec3, Vec3)>;
type Made = Vec<(NodeId, ColorImage)>;
/// Pictures read before, by where their files are in memory. The file is kept with them, so that
/// its place is not given to another.
type Known = Arc<Mutex<HashMap<usize, (Image, Option<Arc<ColorImage>>)>>>;

/// The pictures of the nodes of one material.
#[derive(Default)]
pub struct Swatches {
    /// What they were made from.
    of: Option<(u32, Graph, Bounds)>,
    shown: HashMap<NodeId, TextureHandle>,
    making: Option<Receiver<Made>>,
    known: Known,
}

/// The graph without where its nodes are, which does not change what they give.
fn bare(g: &Graph) -> Graph {
    let mut g = g.clone();
    g.at = Vec2::ZERO;
    for n in &mut g.nodes {
        n.at = Vec2::ZERO;
    }
    g
}

impl Swatches {
    pub fn get(&self, id: NodeId) -> Option<TextureId> {
        self.shown.get(&id).map(TextureHandle::id)
    }

    /// Asks for the pictures of a material on something with that size, and takes those ready.
    pub fn want(&mut self, ctx: &Context, m: &Material, size: Bounds, images: &[Image]) {
        if let Some(made) = self.making.as_ref().and_then(|r| r.try_recv().ok()) {
            self.making = None;
            self.shown.retain(|id, _| made.iter().any(|n| n.0 == *id));
            for (id, img) in made {
                match self.shown.get_mut(&id) {
                    Some(t) => t.set(img, TextureOptions::LINEAR),
                    None => {
                        let t = ctx.load_texture("node", img, TextureOptions::LINEAR);
                        self.shown.insert(id, t);
                    }
                }
            }
        }
        if self.making.is_some() {
            return;
        }
        let now = (m.id, bare(&m.nodes), size);
        if self.of.as_ref() == Some(&now) {
            return;
        }
        if self.of.as_ref().is_none_or(|o| o.0 != m.id) {
            self.shown.clear();
        }
        let g = now.1.clone();
        self.of = Some(now);
        let used: Vec<Image> = g
            .pictures()
            .filter_map(|i| images.iter().find(|x| x.id == i).cloned())
            .collect();
        let (send, get) = channel();
        let (ctx, known) = (ctx.clone(), self.known.clone());
        let work = move || {
            let _ = send.send(make(&g, size, &read(&known, used)));
            ctx.request_repaint();
        };
        if std::thread::Builder::new().spawn(work).is_ok() {
            self.making = Some(get);
        }
    }
}

fn read(known: &Known, used: Vec<Image>) -> HashMap<u32, Arc<ColorImage>> {
    let mut known = known.lock().unwrap_or_else(PoisonError::into_inner);
    let key = |i: &Image| Arc::as_ptr(&i.bytes) as usize;
    let keys: Vec<usize> = used.iter().map(key).collect();
    known.retain(|k, _| keys.contains(k));
    let mut out = HashMap::new();
    for i in used {
        let id = i.id;
        let entry = known.entry(key(&i)).or_insert_with(|| {
            let small = crate::map::small_picture(&i, 512).map(Arc::new);
            (i, small)
        });
        if let Some(p) = &entry.1 {
            out.insert(id, p.clone());
        }
    }
    out
}

fn wrapped(at: f32, how: Wrap, size: usize) -> usize {
    let t = match how {
        Wrap::Repeat => at - at.floor(),
        Wrap::Mirror => {
            let t = at - 2.0 * (at * 0.5).floor();
            if t > 1.0 {
                2.0 - t
            } else {
                t
            }
        }
        Wrap::Clamp => at.clamp(0.0, 1.0),
    };
    ((t * size as f32) as usize).min(size.saturating_sub(1))
}

fn sample(shown: &Shown, uv: Vec2, of: &HashMap<u32, Arc<ColorImage>>) -> Vec4 {
    let Some(p) = of.get(&shown.image) else {
        return Vec4::ONE;
    };
    let x = wrapped(uv.x, shown.wrap[0], p.size[0]);
    let y = wrapped(1.0 - uv.y, shown.wrap[1], p.size[1]);
    let c = p.pixels.get(y * p.size[0] + x).copied();
    let c = c.unwrap_or(Color32::WHITE);
    if shown.data {
        Vec4::from(c.to_srgba_unmultiplied().map(|v| f32::from(v) / 255.0))
    } else {
        Vec4::from(egui::Rgba::from(c).to_array())
    }
}

fn make(g: &Graph, size: Bounds, images: &HashMap<u32, Arc<ColorImage>>) -> Made {
    let of = |id: NodeId, link: &Link, kind| Some((id, one(g, link, kind, size, images)?));
    g.nodes
        .iter()
        .filter_map(|n| {
            let out = n.kind.info().outputs.first()?;
            let link = Link {
                node: n.id,
                out: out.id.to_owned(),
            };
            of(n.id, &link, out.kind)
        })
        .collect()
}

/// What an output gives across the middle of the object, seen from above, as if it were a ball
/// where it matters how the surface leans.
fn one(
    g: &Graph,
    link: &Link,
    kind: SocketKind,
    size: Bounds,
    images: &HashMap<u32, Arc<ColorImage>>,
) -> Option<ColorImage> {
    let program = g.compile_one(link).ok()?;
    let out = program.outs.first()?.0;
    let (low, high) = size.unwrap_or((Vec3::splat(-0.5), Vec3::splat(0.5)));
    // As wide as it is deep, so that nothing is stretched.
    let most = (high - low).max_element().max(1e-6);
    let [w, h] = SIZE;
    let tall = h as f32 / w as f32;
    let mut values = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let v = 0.5 + (0.5 - (y as f32 + 0.5) / h as f32) * tall;
            let whole = Vec3::new(u, v, 0.5);
            // A ball half as high as the picture.
            let on = Vec2::new((u - 0.5) * 2.0, (v - 0.5) * 2.0) / tall;
            let z = (1.0 - on.length_squared()).max(0.0).sqrt();
            let spot = Spot {
                uv: Vec2::new(u, v),
                object: (low + high) * 0.5 + (whole - 0.5) * most,
                whole,
                normal: on.extend(z).normalize_or(Vec3::Z),
                facing: z,
            };
            let got = program.run(&spot, |s, uv| sample(s, uv, images));
            values.push(got.get(out)?);
        }
    }
    if kind == SocketKind::Vector {
        // A place can be anywhere; what shows is how it goes from one side to the other.
        let lo = values.iter().fold(Vec3::MAX, |a, b| a.min(*b));
        let hi = values.iter().fold(Vec3::MIN, |a, b| a.max(*b));
        let span = (hi - lo).max(Vec3::splat(1e-6));
        for v in &mut values {
            *v = (*v - lo) / span;
        }
    }
    let ink = |v: Vec3| {
        let v = v.clamp(Vec3::ZERO, Vec3::ONE);
        Color32::from(egui::Rgba::from_rgb(v.x, v.y, v.z))
    };
    Some(ColorImage::new(SIZE, values.into_iter().map(ink).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use relieve_scene::nodes::{kinds, Kind};

    #[test]
    fn every_kind_has_a_picture() {
        let mut g = Graph::default();
        for k in kinds() {
            g.add(Kind::named(k.id).unwrap(), Vec2::ZERO).unwrap();
        }
        let made = make(&g, None, &HashMap::new());
        assert_eq!(made.len(), kinds().len());
        let (id, noise) = &made[kinds().iter().position(|k| k.id == "noise").unwrap()];
        assert_eq!(noise.size, SIZE, "{id}");
        let first = noise.pixels[0];
        assert!(noise.pixels.iter().any(|p| *p != first));
    }

    #[test]
    fn pictures_go_on_past_their_edges() {
        assert_eq!(wrapped(1.25, Wrap::Repeat, 4), 1);
        assert_eq!(wrapped(-0.25, Wrap::Repeat, 4), 3);
        assert_eq!(wrapped(1.25, Wrap::Mirror, 4), 3);
        assert_eq!(wrapped(7.0, Wrap::Clamp, 4), 3);
    }
}
