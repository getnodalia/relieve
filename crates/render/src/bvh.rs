// SPDX-License-Identifier: MIT OR Apache-2.0
//! A tree of boxes over triangles, to find what a ray hits.

use glam::Vec3;

/// A ray: from where, and which way.
#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub from: Vec3,
    pub dir: Vec3,
}

/// A triangle as a corner and the two sides from it.
#[derive(Clone, Copy, Debug)]
pub struct Tri {
    pub a: Vec3,
    pub ab: Vec3,
    pub ac: Vec3,
}

/// Where a ray meets a triangle: how far, which one, and the weights of its second and third
/// corners.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub t: f32,
    pub tri: u32,
    pub u: f32,
    pub v: f32,
}

#[derive(Clone, Copy, Debug)]
struct Node {
    lo: Vec3,
    /// The first triangle of a leaf, or the second child; the first child comes right after.
    next: u32,
    hi: Vec3,
    /// Triangles in a leaf; zero for a node with children.
    count: u32,
}

/// The tree.
#[derive(Debug, Default)]
pub struct Bvh {
    nodes: Vec<Node>,
    /// Triangles in the order of the leaves, with the number each had.
    tris: Vec<(Tri, u32)>,
}

const BINS: usize = 16;
const LEAF: usize = 4;
const DEEPEST: usize = 60;

struct Item {
    lo: Vec3,
    hi: Vec3,
    mid: Vec3,
    i: u32,
}

impl Bvh {
    pub fn new(tris: &[Tri]) -> Bvh {
        let mut items: Vec<Item> = tris
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let (b, c) = (t.a + t.ab, t.a + t.ac);
                let (lo, hi) = (t.a.min(b).min(c), t.a.max(b).max(c));
                Item {
                    lo,
                    hi,
                    mid: (lo + hi) * 0.5,
                    i: i as u32,
                }
            })
            .collect();
        let mut nodes = Vec::with_capacity(tris.len());
        if !items.is_empty() {
            build(&mut items, 0, &mut nodes, 0);
        }
        Bvh {
            nodes,
            tris: items.iter().map(|m| (tris[m.i as usize], m.i)).collect(),
        }
    }

    /// The nearest triangle before `far`.
    pub fn nearest(&self, ray: &Ray, far: f32) -> Option<Hit> {
        let mut best: Option<Hit> = None;
        self.walk(ray, far, |h, far| {
            *far = h.t;
            best = Some(h);
            true
        });
        best
    }

    /// Hands every triangle before `far` to `each`, in no order, until it says false.
    pub fn every(&self, ray: &Ray, far: f32, mut each: impl FnMut(Hit) -> bool) {
        self.walk(ray, far, |h, _| each(h));
    }

    fn walk(&self, ray: &Ray, mut far: f32, mut hit: impl FnMut(Hit, &mut f32) -> bool) {
        let inv = ray.dir.recip();
        let mut stack = [0u32; DEEPEST + 4];
        let mut top = 0;
        let mut at = 0usize;
        if self
            .nodes
            .first()
            .and_then(|n| enter(n, ray, inv, far))
            .is_none()
        {
            return;
        }
        loop {
            let n = &self.nodes[at];
            if n.count > 0 {
                let r = n.next as usize..(n.next + n.count) as usize;
                for (t, i) in &self.tris[r] {
                    if let Some((d, u, v)) = meet(t, ray, far) {
                        let h = Hit {
                            t: d,
                            tri: *i,
                            u,
                            v,
                        };
                        if !hit(h, &mut far) {
                            return;
                        }
                    }
                }
            } else {
                let (l, r) = (at + 1, n.next as usize);
                let (dl, dr) = (
                    enter(&self.nodes[l], ray, inv, far),
                    enter(&self.nodes[r], ray, inv, far),
                );
                match (dl, dr) {
                    (Some(a), Some(b)) => {
                        let (near, later) = if a <= b { (l, r) } else { (r, l) };
                        stack[top] = later as u32;
                        top += 1;
                        at = near;
                        continue;
                    }
                    (Some(_), None) => {
                        at = l;
                        continue;
                    }
                    (None, Some(_)) => {
                        at = r;
                        continue;
                    }
                    (None, None) => {}
                }
            }
            loop {
                if top == 0 {
                    return;
                }
                top -= 1;
                at = stack[top] as usize;
                // Something nearer may have been hit since it was put aside.
                if enter(&self.nodes[at], ray, inv, far).is_some() {
                    break;
                }
            }
        }
    }
}

#[inline]
fn enter(n: &Node, ray: &Ray, inv: Vec3, far: f32) -> Option<f32> {
    let a = (n.lo - ray.from) * inv;
    let b = (n.hi - ray.from) * inv;
    let near = a.min(b).max_element().max(0.0);
    let exit = a.max(b).min_element().min(far);
    (near <= exit * 1.000_001).then_some(near)
}

#[inline]
fn meet(t: &Tri, ray: &Ray, far: f32) -> Option<(f32, f32, f32)> {
    // Möller and Trumbore.
    let p = ray.dir.cross(t.ac);
    let det = t.ab.dot(p);
    if det == 0.0 {
        return None;
    }
    let inv = 1.0 / det;
    let s = ray.from - t.a;
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(t.ab);
    let v = ray.dir.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let d = t.ac.dot(q) * inv;
    (d > 0.0 && d < far).then_some((d, u, v))
}

fn half_area(lo: Vec3, hi: Vec3) -> f32 {
    let d = (hi - lo).max(Vec3::ZERO);
    d.x * d.y + d.y * d.z + d.z * d.x
}

fn build(items: &mut [Item], first: usize, nodes: &mut Vec<Node>, depth: usize) {
    let me = nodes.len();
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    let (mut mlo, mut mhi) = (lo, hi);
    for m in items.iter() {
        lo = lo.min(m.lo);
        hi = hi.max(m.hi);
        mlo = mlo.min(m.mid);
        mhi = mhi.max(m.mid);
    }
    nodes.push(Node {
        lo,
        hi,
        next: first as u32,
        count: items.len() as u32,
    });
    if items.len() <= LEAF {
        return;
    }
    let span = mhi - mlo;
    let mut cut: Option<(f32, usize, usize)> = None;
    if depth < DEEPEST - 24 {
        for axis in (0..3).filter(|a| span[*a] > 0.0) {
            let mut bins = [(0usize, Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)); BINS];
            for m in items.iter() {
                let b = &mut bins[bin(m.mid[axis], mlo[axis], span[axis])];
                *b = (b.0 + 1, b.1.min(m.lo), b.2.max(m.hi));
            }
            let mut right = [0.0; BINS];
            let mut acc = (0usize, Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            for i in (1..BINS).rev() {
                acc = (
                    acc.0 + bins[i].0,
                    acc.1.min(bins[i].1),
                    acc.2.max(bins[i].2),
                );
                right[i] = acc.0 as f32 * half_area(acc.1, acc.2);
            }
            acc = (0, Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            for i in 0..BINS - 1 {
                acc = (
                    acc.0 + bins[i].0,
                    acc.1.min(bins[i].1),
                    acc.2.max(bins[i].2),
                );
                if acc.0 == 0 || acc.0 == items.len() {
                    continue;
                }
                let cost = acc.0 as f32 * half_area(acc.1, acc.2) + right[i + 1];
                if cut.is_none_or(|c| cost < c.0) {
                    cut = Some((cost, axis, i));
                }
            }
        }
        if let Some((cost, ..)) = cut {
            // Not worth another level.
            if items.len() <= 16 && cost >= items.len() as f32 * half_area(lo, hi) {
                return;
            }
        }
    }
    let mid = match cut {
        Some((_, axis, i)) => {
            let mut k = 0;
            for j in 0..items.len() {
                if bin(items[j].mid[axis], mlo[axis], span[axis]) <= i {
                    items.swap(j, k);
                    k += 1;
                }
            }
            k
        }
        // All in one place, or too deep: halves by number bound the depth.
        None => {
            let axis = span.to_array();
            let axis = (0..3)
                .max_by(|a, b| axis[*a].total_cmp(&axis[*b]))
                .unwrap_or(0);
            let half = items.len() / 2;
            items.select_nth_unstable_by(half, |a, b| a.mid[axis].total_cmp(&b.mid[axis]));
            half
        }
    };
    let (l, r) = items.split_at_mut(mid);
    build(l, first, nodes, depth + 1);
    let second = nodes.len() as u32;
    build(r, first + mid, nodes, depth + 1);
    nodes[me].next = second;
    nodes[me].count = 0;
}

fn bin(v: f32, lo: f32, span: f32) -> usize {
    (((v - lo) / span * BINS as f32) as usize).min(BINS - 1)
}
