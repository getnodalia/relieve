// SPDX-License-Identifier: MIT OR Apache-2.0
//! The texture map of a mesh, drawn small.

use crate::theme;
use egui::{pos2, vec2, CornerRadius, Id, Pos2, Sense, Stroke, Ui};
use nodalia_theme::creator::Look;
use nodalia_theme::for_egui::color;
use relieve_mesh::{edge_key, map_borders, Mesh};
use std::collections::BTreeSet;
use std::sync::Arc;

/// With more edges than this only the outlines are drawn.
const MOST: usize = 12_000;

/// Lines of the map, from (0, 0) at the top left to (1, 1).
#[derive(Clone)]
struct Lines {
    of: Arc<Mesh>,
    inner: Vec<[Pos2; 2]>,
    outer: Vec<[Pos2; 2]>,
}

fn lines(mesh: &Arc<Mesh>) -> Lines {
    let apart = map_borders(mesh);
    let mut once = BTreeSet::new();
    let mut twice = BTreeSet::new();
    let sides = |f: usize| {
        let (ring, uv) = (mesh.face(f), mesh.face_uvs(f));
        (0..ring.len().min(uv.len())).map(move |i| {
            let j = (i + 1) % ring.len();
            let at = |i: usize| pos2(uv[i].x, 1.0 - uv[i].y);
            (edge_key(ring[i], ring[j]), [at(i), at(j)])
        })
    };
    for (key, _) in (0..mesh.face_count()).flat_map(sides) {
        if !once.insert(key) {
            twice.insert(key);
        }
    }
    let every = once.len() <= MOST;
    let (mut inner, mut outer) = (Vec::new(), Vec::new());
    for (key, line) in (0..mesh.face_count()).flat_map(sides) {
        if apart.contains(&key) || !twice.contains(&key) {
            outer.push(line);
        } else if every && once.remove(&key) {
            inner.push(line);
        }
    }
    Lines {
        of: mesh.clone(),
        inner,
        outer,
    }
}

/// The map in a square as wide as there is room for.
pub fn show(ui: &mut Ui, look: &Look, mesh: &Arc<Mesh>) {
    let side = ui.available_width().min(320.0);
    let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let id = Id::unique("relieve texture map");
    let known: Option<Arc<Lines>> = ui.data(|d| d.get_temp(id));
    let map = match known.filter(|k| Arc::ptr_eq(&k.of, mesh)) {
        Some(k) => k,
        None => {
            let fresh = Arc::new(lines(mesh));
            ui.data_mut(|d| d.insert_temp(id, fresh.clone()));
            fresh
        }
    };
    let p = &look.palette;
    let paint = ui.painter().with_clip_rect(rect);
    let [ground, ..] = nodalia_theme::for_egui::control_fills(p);
    paint.rect_filled(
        rect,
        CornerRadius::same(crate::widgets::ROUND),
        color(ground),
    );
    let room = rect.shrink(8.0);
    let at = |p: Pos2| room.min + p.to_vec2() * room.size();
    let thin = Stroke::new(1.0, color(p.text_secondary).gamma_multiply(0.45));
    let thick = Stroke::new(1.5, theme::seam(theme::mode(ui.ctx())));
    for l in &map.inner {
        paint.line_segment(l.map(at), thin);
    }
    for l in &map.outer {
        paint.line_segment(l.map(at), thick);
    }
}
