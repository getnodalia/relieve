// SPDX-License-Identifier: MIT OR Apache-2.0
//! Relieve's colours and faces, on top of Nodalia's.

use egui::{Color32, FontFamily, FontId, Theme, ThemePreference};
use nodalia_theme::creator::Look;
use nodalia_theme::engineering::{flat_controls, font_definitions, lifted_dark, MEDIUM, SEMIBOLD};
use nodalia_theme::for_egui::{self, color, Appearance};
use nodalia_theme::{Mode, Palette, Rgba};
use relieve_scene::nodes::SocketKind;
use relieve_viewport::Colors;

pub const fn hex(v: u32) -> Rgba {
    Rgba::new((v >> 16) as u8, (v >> 8) as u8, v as u8, 255)
}

/// The palette of a mode, with the bronze of a relief as its accent.
pub fn palette(mode: Mode) -> Palette {
    let mut p = *mode.palette();
    let [main, over, down, soft, text] = if mode.is_dark() {
        p = lifted_dark(p);
        [0xD69A5F, 0xE2B07D, 0xC08549, 0x453423, 0xE2AC76]
    } else {
        [0x96612F, 0x7F5024, 0x69411C, 0xF6EBDF, 0x7F5024]
    }
    .map(hex);
    p.accent_default = main;
    p.accent_hover = over;
    p.accent_pressed = down;
    p.accent_subtle = soft;
    p.accent_text = text;
    p.text_link = text;
    p.border_focus = main;
    p.selection_bg = soft;
    p
}

/// The mode the window is in.
pub fn mode(ctx: &egui::Context) -> Mode {
    match ctx.theme() {
        Theme::Dark => Mode::Dark,
        Theme::Light => Mode::Light,
    }
}

/// What the shared parts draw with.
pub fn look(ctx: &egui::Context) -> Look {
    Look::new(palette(mode(ctx)))
        .strong_family(FontFamily::Name(SEMIBOLD.into()))
        .medium_family(FontFamily::Name(MEDIUM.into()))
}

/// Dresses the window.
pub fn apply(ctx: &egui::Context, theme: ThemePreference, still: bool) {
    let mut fonts = font_definitions();
    nodalia_arco::install!(egui, fonts, TECHNICAL);
    ctx.set_fonts(fonts);
    for (t, mode) in [(Theme::Light, Mode::Light), (Theme::Dark, Mode::Dark)] {
        let p = palette(mode);
        let looks = Appearance {
            mode,
            reduced_motion: still,
            ..Appearance::default()
        };
        let mut style = for_egui::style_of(&looks, &p);
        flat_controls(&mut style.visuals);
        style.interaction.selectable_labels = false;
        style.visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
        ctx.set_style_of(t, style);
    }
    ctx.set_theme(theme);
}

/// Medium text.
pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(MEDIUM.into()))
}

/// Strong text.
pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

/// Whether a palette is a dark one.
pub fn is_dark(p: Palette) -> bool {
    p.surface_window.r < 128
}

/// The top and the two sides of a drawn block of clay.
pub fn shades(dark: bool) -> [Color32; 3] {
    if dark {
        [0x9A9A97, 0x7D7D7A, 0x5E5E5C]
    } else {
        [0xD6D5D2, 0xB9B8B5, 0x92918E]
    }
    .map(|v| color(hex(v)))
}

/// The colours of the X, Y and Z axes.
pub fn axes(dark: bool) -> [Color32; 3] {
    if dark {
        [0xE5727A, 0x86BF5F, 0x6BA3EA]
    } else {
        [0xC9404B, 0x4F8A2C, 0x2F6FC4]
    }
    .map(|v| color(hex(v)))
}

/// Where a texture map comes apart.
pub fn seam(mode: Mode) -> Color32 {
    color(hex(if mode.is_dark() { 0xF0679A } else { 0xC2185B }))
}

/// The colour of what is pinned in a texture map.
pub fn pin(mode: Mode) -> Color32 {
    color(hex(if mode.is_dark() { 0x7DB4FF } else { 0x1F5FC4 }))
}

/// The colour of what goes through a socket of a node.
pub fn socket(kind: SocketKind, dark: bool) -> Color32 {
    let (night, day) = match kind {
        SocketKind::Number => (0xA3A6AE, 0x74777F),
        SocketKind::Color => (0xE0B04A, 0xB98510),
        SocketKind::Vector => (0x8C9BEF, 0x5463C6),
    };
    color(hex(if dark { night } else { day }))
}

/// The colours of what the viewport adds to a scene.
pub fn viewport(mode: Mode) -> Colors {
    let f = |c: Rgba| [c.r, c.g, c.b].map(|v| f32::from(v) / 255.0);
    let e = |c: Color32| [c.r(), c.g(), c.b()].map(|v| f32::from(v) / 255.0);
    let dark = mode.is_dark();
    let [x, y, _] = axes(dark);
    let (back, line, clay) = if dark {
        (0x2B2C30, 0x6A6C74, 0.30)
    } else {
        (0xE4E5E8, 0x8C8F98, 0.52)
    };
    let [r, g, b] = f(hex(line));
    Colors {
        back: f(hex(back)),
        grid: [r, g, b, if dark { 0.42 } else { 0.5 }],
        axis_x: e(x),
        axis_y: e(y),
        accent: if dark {
            [1.0, 0.66, 0.26]
        } else {
            [0.90, 0.42, 0.05]
        },
        seam: e(seam(mode)),
        ink: if dark {
            f(hex(0xB9BBC2))
        } else {
            f(hex(0x33353B))
        },
        clay: [clay, clay * 0.985, clay * 0.965],
    }
}
