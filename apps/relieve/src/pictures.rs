// SPDX-License-Identifier: MIT OR Apache-2.0
//! The small drawings of Preferences: what each choice does to the window or the view.

use crate::settings::Backdrop;
use crate::theme;
use egui::{pos2, Color32, Pos2};
use nodalia_theme::engineering::preferences::pictures::Sheet;
use nodalia_theme::for_egui::color;
use nodalia_theme::Mode;

/// A small window between two abscissas.
fn window(s: &Sheet, mode: Mode, from: f32, to: f32) {
    let p = theme::palette(mode);
    let part = |x: f32, y: f32, w: f32, h: f32, r: f32, c: Color32| {
        let (a, b) = (x.max(from), (x + w).min(to));
        if b > a {
            s.rect(a, y, b - a, h, r, c);
        }
    };
    part(14.0, 7.0, 92.0, 50.0, 4.0, color(p.surface_window));
    part(17.0, 14.0, 6.0, 40.0, 2.0, color(p.surface_panel));
    part(26.0, 14.0, 52.0, 40.0, 2.5, color(p.surface_sunken));
    part(81.0, 14.0, 22.0, 17.0, 2.5, color(p.surface_panel));
    part(81.0, 34.0, 22.0, 20.0, 2.5, color(p.surface_panel));
    part(84.0, 18.0, 14.0, 2.2, 1.0, color(p.text_tertiary));
    part(84.0, 23.0, 10.0, 2.2, 1.0, color(p.accent_default));
    part(84.0, 38.0, 16.0, 2.2, 1.0, color(p.text_tertiary));
    part(84.0, 43.0, 12.0, 2.2, 1.0, color(p.text_tertiary));
    part(18.5, 17.0, 3.0, 3.0, 1.0, color(p.accent_default));
    part(18.5, 23.0, 3.0, 3.0, 1.0, color(p.text_tertiary));
}

/// The window in a theme.
pub fn look(mode: Mode) -> impl Fn(&Sheet) {
    move |s| {
        window(s, mode, 0.0, 120.0);
        cube(s, 52.0, 35.0, 11.0, theme::shades(mode.is_dark()));
    }
}

/// Half of each, as the system goes.
pub fn system(s: &Sheet) {
    window(s, Mode::Light, 0.0, 60.0);
    window(s, Mode::Dark, 60.0, 120.0);
}

/// A cube seen from a corner, with its three shades: top, left and right.
fn cube(s: &Sheet, x: f32, y: f32, r: f32, [top, left, right]: [Color32; 3]) {
    let (w, h) = (r * 0.87, r * 0.5);
    s.shape(&[(x, y - r), (x + w, y - h), (x, y), (x - w, y - h)], top);
    s.shape(&[(x - w, y - h), (x, y), (x, y + r), (x - w, y + h)], left);
    s.shape(&[(x + w, y - h), (x + w, y + h), (x, y + r), (x, y)], right);
}

fn block(s: &Sheet, x: f32, y: f32, r: f32) {
    cube(
        s,
        x,
        y,
        r,
        [s.soft(), s.faint(), s.ink().gamma_multiply(0.55)],
    );
}

/// The ground, as a net that goes away.
fn ground(s: &Sheet, ink: Color32) {
    for i in 0..=8 {
        let x = i as f32 * 15.0;
        s.line((x, 58.0), (60.0 + (x - 60.0) * 0.45, 30.0), 0.8, ink);
    }
    for y in [30.0, 34.0, 40.0, 48.0, 58.0] {
        let half = 60.0 * (0.45 + 0.55 * (y - 30.0) / 28.0);
        s.line((60.0 - half, y), (60.0 + half, y), 0.8, ink);
    }
}

/// What is behind the scene.
pub fn backdrop(b: Backdrop, dark: bool) -> impl Fn(&Sheet) {
    move |s| {
        let dark = b.dark(dark);
        let c = theme::viewport(if dark { Mode::Dark } else { Mode::Light });
        let [r, g, b] = c.back.map(|v| (v * 255.0).round() as u8);
        s.rect(16.0, 5.0, 88.0, 54.0, 4.0, Color32::from_rgb(r, g, b));
        cube(s, 60.0, 32.0, 17.0, theme::shades(dark));
    }
}

/// A new scene: a cube to begin with, or nothing.
pub fn start(with_cube: bool) -> impl Fn(&Sheet) {
    move |s| {
        ground(s, s.faint());
        if with_cube {
            cube(
                s,
                60.0,
                32.0,
                14.0,
                [s.soft(), s.accent(), s.accent().gamma_multiply(0.7)],
            );
        }
    }
}

/// Home, or a scene at once.
pub fn opening(home: bool) -> impl Fn(&Sheet) {
    move |s| {
        if home {
            s.rect(14.0, 8.0, 22.0, 48.0, 3.0, s.soft());
            s.rect(18.0, 13.0, 14.0, 5.0, 2.0, s.accent());
            for i in 0..3 {
                let x = 42.0 + 22.0 * i as f32;
                s.rect(x, 8.0, 19.0, 22.0, 3.0, s.soft());
                s.rect(x, 34.0, 19.0, 22.0, 3.0, s.soft());
            }
        } else {
            s.rect(14.0, 8.0, 92.0, 48.0, 3.0, s.soft());
            cube(
                s,
                60.0,
                32.0,
                14.0,
                [s.faint(), s.accent(), s.accent().gamma_multiply(0.7)],
            );
        }
    }
}

/// The hand on the middle button: it turns the view or moves it.
pub fn drag(turns: bool) -> impl Fn(&Sheet) {
    move |s| {
        s.frame(17.0, 14.0, 24.0, 36.0, 11.0, 1.6, s.ink());
        s.rect(26.5, 19.0, 5.0, 11.0, 2.5, s.accent());
        block(s, 82.0, 32.0, 12.0);
        if turns {
            let around = |a: f32| {
                let (sin, cos) = a.to_radians().sin_cos();
                (82.0 + 22.0 * cos, 34.0 + 8.0 * sin)
            };
            let arc: Vec<_> = (-20..=200).step_by(10).map(|a| around(a as f32)).collect();
            s.path(&arc, 1.8, s.accent());
            tip(s, around(200.0), (-0.3, -1.0));
        } else {
            for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                let (a, b) = (15.0, 21.0);
                let to = (82.0 + dx * b, 32.0 + dy * b);
                s.line((82.0 + dx * a, 32.0 + dy * a), to, 1.8, s.accent());
                tip(s, to, (dx, dy));
            }
        }
    }
}

/// The point of an arrow that goes that way.
fn tip(s: &Sheet, (x, y): (f32, f32), (dx, dy): (f32, f32)) {
    let d = egui::vec2(dx, dy).normalized();
    let n = d.rot90();
    let at = |p: Pos2| (p.x, p.y);
    let p = pos2(x, y);
    s.shape(
        &[at(p + d * 4.0), at(p + n * 3.0), at(p - n * 3.0)],
        s.accent(),
    );
}

/// How far a lens opens: three focal lengths and the angle each sees.
pub fn lens(mm: f32) -> impl Fn(&Sheet) {
    move |s| {
        let half = (18.0 / mm.max(1.0)).atan();
        let reach = 78.0;
        let dy = (reach * half.tan()).min(29.0);
        let dx = dy / half.tan();
        s.shape(
            &[(26.0, 32.0), (26.0 + dx, 32.0 - dy), (26.0 + dx, 32.0 + dy)],
            s.accent().gamma_multiply(0.22),
        );
        s.line((26.0, 32.0), (26.0 + dx, 32.0 - dy), 1.4, s.accent());
        s.line((26.0, 32.0), (26.0 + dx, 32.0 + dy), 1.4, s.accent());
        s.rect(9.0, 25.0, 14.0, 14.0, 3.0, s.ink());
        s.rect(21.0, 28.0, 6.0, 8.0, 1.0, s.ink());
        block(s, 78.0, 32.0, 9.0);
    }
}

/// Side views with perspective, or flat as in drawings.
pub fn flat(s: &Sheet) {
    s.frame(38.0, 10.0, 44.0, 44.0, 0.5, 1.6, s.accent());
    s.line((60.0, 5.0), (60.0, 59.0), 0.8, s.faint());
    s.line((33.0, 32.0), (87.0, 32.0), 0.8, s.faint());
}

pub fn grid(s: &Sheet) {
    ground(s, s.accent());
    block(s, 60.0, 27.0, 11.0);
}

pub fn handles(s: &Sheet) {
    block(s, 60.0, 38.0, 13.0);
    let axes = theme::axes(theme::is_dark(s.look().palette));
    for (c, to) in axes
        .into_iter()
        .zip([(88.0, 48.0), (84.0, 24.0), (60.0, 10.0)])
    {
        s.line((60.0, 38.0), to, 2.0, c);
        s.dot(to.0, to.1, 3.2, c);
    }
}

pub fn counts(s: &Sheet) {
    s.rect(14.0, 8.0, 92.0, 38.0, 3.0, s.soft());
    block(s, 60.0, 27.0, 11.0);
    s.rect(14.0, 51.0, 30.0, 3.0, 1.5, s.faint());
    s.rect(76.0, 51.0, 30.0, 3.0, 1.5, s.accent());
}

pub fn around(s: &Sheet) {
    block(s, 34.0, 38.0, 9.0);
    cube(
        s,
        80.0,
        28.0,
        10.0,
        [s.soft(), s.accent(), s.accent().gamma_multiply(0.7)],
    );
    let ring: Vec<_> = (0..=36)
        .map(|i| {
            let (sin, cos) = (i as f32 * 10.0).to_radians().sin_cos();
            (80.0 + 24.0 * cos, 30.0 + 9.0 * sin)
        })
        .collect();
    s.path(&ring, 1.4, s.accent());
}

/// A ball lit by a lamp, with the grain that so many paths leave.
pub fn grain(paths: u32) -> impl Fn(&Sheet) {
    move |s| {
        let (x, y, r) = (60.0, 32.0, 22.0);
        s.dot(x, y, r, s.accent());
        s.dot(x - 7.0, y - 7.0, 8.0, Color32::WHITE.gamma_multiply(0.25));
        let many = (1800.0 / (paths.max(8) as f32).sqrt()) as u32;
        let mut n = 7u32;
        let mut next = || {
            n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (n >> 16) as f32 / 65_536.0
        };
        for i in 0..many.min(400) {
            let (a, d) = (next() * std::f32::consts::TAU, next().sqrt() * (r - 1.0));
            let c = if i % 2 == 0 {
                Color32::WHITE
            } else {
                Color32::BLACK
            };
            s.dot(
                x + d * a.cos(),
                y + d * a.sin(),
                0.55,
                c.gamma_multiply(0.4),
            );
        }
    }
}
