// SPDX-License-Identifier: MIT OR Apache-2.0
//! Preferences, Keyboard shortcuts, About, the question about unsaved changes and the render.

use crate::app::{draw_logo, After, App};
use crate::i18n::{said, tr, trf};
use crate::jobs::{self, Tracing};
use crate::menu;
use crate::picker::Ask;
use crate::theme;
use crate::widgets as w;
use egui::{vec2, Color32, CornerRadius, Margin, Rect, RichText, Sense, Ui};
use nodalia_theme::about::{self, Info, Link};
use nodalia_theme::creator::{self as cr, Look};
use nodalia_theme::for_egui::color;
use std::path::{Path, PathBuf};

pub const WEBSITE: &str = "https://getnodalia.com";
pub const SOURCE: &str = "https://github.com/getnodalia/relieve";

#[derive(Clone, Debug, PartialEq)]
pub enum Dialog {
    Preferences,
    Shortcuts,
    About,
    /// Changes would be lost.
    Unsaved(After),
    /// There is a safety copy from a time that did not end well.
    Recover(PathBuf),
    Render,
    /// Shade, light and detail into pictures.
    Bake,
}

/// The final picture.
pub struct Render {
    pub job: Tracing,
    pub size: [u32; 2],
    settings: relieve_scene::RenderSettings,
    picture: Option<egui::TextureHandle>,
}

/// The size of the big windows: they keep it whatever they show.
const LARGE: egui::Vec2 = vec2(860.0, 600.0);

impl App {
    pub fn dialogs(&mut self, ctx: &egui::Context, look: &Look) {
        let Some(dialog) = self.dialog.clone() else {
            return;
        };
        let id = egui::Id::unique(("relieve dialog", std::mem::discriminant(&dialog)));
        let frame = cr::island(look)
            .inner_margin(Margin::same(18))
            .outer_margin(Margin::ZERO);
        let room = (ctx.content_rect().size() - vec2(60.0, 60.0)).max(vec2(1.0, 1.0));
        let large = LARGE.min(room);
        let r = egui::Modal::new(id).frame(frame).show(ctx, |ui| {
            let title = match &dialog {
                Dialog::Preferences => tr("Preferences"),
                Dialog::Shortcuts => tr("Keyboard shortcuts"),
                Dialog::About => tr("About Relieve"),
                Dialog::Unsaved(_) => tr("Save the changes?"),
                Dialog::Recover(_) => tr("Go on where you were?"),
                Dialog::Render => tr("Render"),
                Dialog::Bake => tr("Make pictures"),
            };
            let size = match &dialog {
                Dialog::Preferences | Dialog::Shortcuts => large,
                Dialog::Render => vec2(980.0, 680.0).min(room),
                Dialog::Bake => crate::baking::SIZE.min(room),
                _ => vec2(about::measures::WIDTH.min(room.x), 0.0),
            };
            ui.set_width(size.x);
            let top = ui.cursor().top();
            let shut = about::heading(ui, look, &title, id.with("close")).closed;
            ui.add_space(8.0);
            let mut show = |ui: &mut Ui| match &dialog {
                Dialog::Preferences => self.preferences(ui, look),
                Dialog::Shortcuts => shortcuts(ui, look),
                Dialog::About => self.about(ui, look),
                Dialog::Unsaved(then) => self.unsaved(ui, look, then),
                Dialog::Recover(path) => self.recover_page(ui, look, path),
                Dialog::Render => self.render_window(ui, look),
                Dialog::Bake => self.baking_page(ui, look),
            };
            let header = ui.cursor().top() - top;
            if size.y > 0.0 {
                let left = vec2(size.x, (size.y - header).max(1.0));
                let (rect, _) = ui.allocate_exact_size(left, Sense::hover());
                let how = egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(egui::Layout::top_down(egui::Align::Min));
                let mut body = ui.new_child(how);
                body.shrink_clip_rect(rect);
                if matches!(dialog, Dialog::Preferences) && (left.y < 240.0 || left.x < 560.0) {
                    egui::ScrollArea::both()
                        .id_salt("short-preferences")
                        .auto_shrink([false, false])
                        .show(&mut body, |ui| {
                            ui.set_width(left.x.max(560.0));
                            ui.set_height(left.y.max(240.0));
                            show(ui);
                        });
                } else {
                    show(&mut body);
                }
            } else {
                egui::ScrollArea::vertical()
                    .max_height((room.y - header).max(1.0))
                    .show(ui, show);
            }
            shut
        });
        // Asked first, for asking whether to close takes the key away.
        let escape =
            ctx.input(|i| i.key_pressed(egui::Key::Escape)) && r.is_top_modal && !r.any_popup_open;
        // A click outside does not throw a render away.
        let out = r.should_close()
            && matches!(
                dialog,
                Dialog::Preferences | Dialog::Shortcuts | Dialog::About
            );
        if (r.inner || out || escape) && self.dialog.as_ref() == Some(&dialog) {
            self.dialog = None;
            match dialog {
                Dialog::Render => self.render = None,
                Dialog::Bake => self.baking.stop(),
                _ => {}
            }
        }
    }

    fn about(&mut self, ui: &mut Ui, look: &Look) {
        let version = trf("Version {}", &[env!("CARGO_PKG_VERSION")]);
        let tagline = tr("3D modelling, materials and rendering.");
        let suite = tr("Part of Nodalia · Creator");
        let (site, code) = (tr("Website"), tr("Source code"));
        let links = [
            Link {
                label: &site,
                url: WEBSITE,
            },
            Link {
                label: &code,
                url: SOURCE,
            },
        ];
        let info = Info {
            name: "Relieve",
            version: &version,
            tagline: &tagline,
            suite: &suite,
            links: &links,
            footer: "MIT OR Apache-2.0",
        };
        let page = about::page(ui, look, &info, |ui, r| draw_logo(ui.painter(), r));
        if let Some(l) = page.picked.and_then(|i| links.get(i)) {
            ui.ctx().open_url(egui::OpenUrl::new_tab(l.url));
        }
    }

    fn unsaved(&mut self, ui: &mut Ui, look: &Look, then: &After) {
        ui.label(
            RichText::new(trf(
                "“{}” has changes that are not saved. They will be lost if you go on.",
                &[&self.title()],
            ))
            .color(color(look.palette.text_secondary)),
        );
        ui.add_space(16.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if cr::primary_button(ui, look, &tr("Save"), true).clicked() {
                self.dialog = None;
                self.after = Some(then.clone());
                self.start("file.save");
            }
            if cr::secondary_button(ui, look, &tr("Do not save"), true).clicked() {
                self.dialog = None;
                self.go(ui.ctx(), then.clone());
            }
            if cr::secondary_button(ui, look, &tr("Cancel"), true).clicked() {
                self.dialog = None;
            }
        });
    }

    fn recover_page(&mut self, ui: &mut Ui, look: &Look, path: &Path) {
        let text = tr("Relieve closed without saving a scene. There is a safety copy of it.");
        ui.label(RichText::new(text).color(color(look.palette.text_secondary)));
        ui.add_space(16.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if cr::primary_button(ui, look, &tr("Open the copy"), true).clicked() {
                self.dialog = None;
                self.recover(path);
            }
            if cr::secondary_button(ui, look, &tr("Delete it"), true).clicked() {
                self.dialog = None;
                self.forget_copy(path);
            }
        });
    }

    /// Renders what the camera sees, in a window that shows it as it gets better.
    pub fn render_picture(&mut self, ctx: &egui::Context) {
        let scene = self.session.scene().clone();
        let view = match relieve_render::View::of_camera(&scene) {
            Ok(v) => v,
            Err(e) => return self.fail(&e),
        };
        let mut settings = scene.render;
        settings.tidy();
        let size = [view.width, view.height];
        let order = jobs::Order {
            samples: settings.samples,
            scene,
            view,
            keep: true,
        };
        self.render = Some(Render {
            job: Tracing::start(ctx, order),
            size,
            settings,
            picture: None,
        });
        self.dialog = Some(Dialog::Render);
    }

    fn render_window(&mut self, ui: &mut Ui, look: &Look) {
        let p = look.palette;
        let Some(r) = &mut self.render else { return };
        if let Some(img) = r.job.take() {
            let most = ui.ctx().input(|i| i.max_texture_side);
            let img = shrink(img, most.max(64));
            let how = egui::TextureOptions::LINEAR;
            match &mut r.picture {
                Some(t) => t.set(img, how),
                None => r.picture = Some(ui.ctx().load_texture("render", img, how)),
            }
        }
        let foot = 44.0;
        let room = vec2(ui.available_width(), ui.available_height() - foot);
        let (rect, _) = ui.allocate_exact_size(room, Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(12), color(p.surface_sunken));
        let [a, b] = r.size.map(|v| v.max(1) as f32);
        let k = (rect.width() / a).min(rect.height() / b);
        let inner = Rect::from_center_size(rect.center(), vec2(a, b) * k);
        if r.settings.transparent {
            checks(ui, inner, look);
        }
        if let Some(t) = &r.picture {
            let full = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            ui.painter().image(t.id(), inner, full, Color32::WHITE);
        }
        let (n, all, done) = (r.job.passes(), r.job.samples, r.job.is_done());
        let says = if done {
            trf("Ready: {} samples", &[&n.to_string()])
        } else {
            let left = r.job.left().map_or(String::new(), |d| {
                let s = d.as_secs();
                format!(
                    " · {}",
                    trf("{} left", &[&format!("{}:{:02}", s / 60, s % 60)])
                )
            });
            trf("{} of {} samples", &[&n.to_string(), &all.to_string()]) + &left
        };
        let warned = r.job.warnings().first().map(|w| said(w));
        let ready = done && r.job.film().is_some();
        ui.add_space(8.0);
        let (mut keep, mut again, mut stop) = (false, false, false);
        ui.horizontal(|ui| {
            ui.label(RichText::new(says).font(theme::medium(13.0)));
            if let Some(t) = warned {
                ui.label(
                    RichText::new(t)
                        .color(color(p.status_warning_fg))
                        .size(12.0),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if done {
                    keep = cr::primary_button(ui, look, &tr("Save picture…"), ready).clicked();
                    again = cr::secondary_button(ui, look, &tr("Again"), true).clicked();
                } else {
                    stop = cr::secondary_button(ui, look, &tr("Stop here"), true).clicked();
                }
            });
        });
        if stop {
            r.job.stop();
        }
        if keep {
            self.ask(ui.ctx(), Ask::Render);
        }
        if again {
            self.render_picture(ui.ctx());
        }
        if !done {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    /// Writes the picture that is ready.
    pub fn save_picture(&mut self, path: &Path) -> Result<(), String> {
        let r = self.render.as_ref().ok_or("there is no picture")?;
        let film = r.job.film().ok_or("the picture is not ready")?;
        let exr = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exr"));
        let bytes = if exr {
            relieve_render::encode_exr(&film, &r.settings)?
        } else {
            relieve_render::encode_png(&film, &r.settings)?
        };
        relieve_scene::write_atomic(path, &bytes).map_err(|e| e.to_string())
    }
}

/// A picture no larger than the graphics card takes.
fn shrink(img: egui::ColorImage, most: usize) -> egui::ColorImage {
    let [a, b] = img.size;
    let k = a.max(b).div_ceil(most);
    if k <= 1 {
        return img;
    }
    let size = [a / k, b / k];
    let pixels = (0..size[1])
        .flat_map(|y| (0..size[0]).map(move |x| (x * k, y * k)))
        .filter_map(|(x, y)| img.pixels.get(y * a + x).copied())
        .collect();
    egui::ColorImage::new(size, pixels)
}

/// What shows through where there is nothing.
fn checks(ui: &Ui, rect: Rect, look: &Look) {
    let (a, b) = w::fills(look);
    let paint = ui.painter().with_clip_rect(rect);
    paint.rect_filled(rect, CornerRadius::ZERO, a);
    let s = 12.0;
    for y in 0..(rect.height() / s).ceil() as i32 {
        for x in 0..(rect.width() / s).ceil() as i32 {
            if (x + y) % 2 == 0 {
                let at = rect.min + vec2(x as f32, y as f32) * s;
                paint.rect_filled(Rect::from_min_size(at, vec2(s, s)), CornerRadius::ZERO, b);
            }
        }
    }
}

/// `keys` as small caps, from the right.
fn keycaps(ui: &mut Ui, look: &Look, keys: &str) {
    ui.spacing_mut().item_spacing.x = 4.0;
    for k in keys.split('+').rev() {
        let g = ui.painter().layout_no_wrap(
            menu::written(k),
            theme::medium(12.0),
            color(look.palette.text_primary),
        );
        let (r, _) =
            ui.allocate_exact_size(vec2((g.size().x + 14.0).max(24.0), 22.0), Sense::hover());
        ui.painter()
            .rect_filled(r, CornerRadius::same(6), w::fills(look).0);
        ui.painter()
            .galley(r.center() - g.size() / 2.0, g, Color32::PLACEHOLDER);
    }
}

fn shortcuts(ui: &mut Ui, look: &Look) {
    let with = [
        ("Middle button", "Turn the view"),
        ("Shift + middle button", "Move the view"),
        ("Wheel", "Nearer or farther"),
        ("Alt + click", "Select an edge loop"),
        ("X, Y, Z", "Along an axis; twice, along its own"),
        ("Shift + X, Y, Z", "Without that axis"),
        ("0 – 9", "An exact amount"),
        ("Ctrl", "In steps"),
        ("Shift", "Slowly"),
        ("Enter", "Done"),
        ("Esc", "Leave it as it was"),
    ];
    let row = |ui: &mut Ui, says: &str, keys: &mut dyn FnMut(&mut Ui)| {
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            ui.label(says);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                keys(ui);
            });
        });
    };
    let title = |ui: &mut Ui, text: &str| {
        ui.add_space(12.0);
        ui.label(RichText::new(text).font(theme::strong(14.0)));
        ui.add_space(4.0);
    };
    w::scroll(ui, "shortcuts", |ui| {
        title(ui, &tr("With the pointer"));
        for (keys, says) in with {
            let ink = color(look.palette.text_secondary);
            row(ui, &tr(says), &mut |ui| {
                ui.label(RichText::new(tr(keys)).color(ink));
            });
        }
        for m in menu::MENUS.into_iter().chain([""]) {
            let all: Vec<_> = if m.is_empty() {
                menu::OWN
                    .iter()
                    .filter(|o| o.2.is_empty())
                    .map(|o| (tr(o.1), o.3))
                    .collect()
            } else {
                menu::items(m)
                    .into_iter()
                    .map(|i| (i.label, i.keys))
                    .collect()
            };
            let all: Vec<_> = all.into_iter().filter(|i| !i.1.is_empty()).collect();
            if all.is_empty() {
                continue;
            }
            title(
                ui,
                &if m.is_empty() {
                    "Relieve".into()
                } else {
                    tr(m)
                },
            );
            for (says, keys) in all {
                row(ui, &says, &mut |ui| keycaps(ui, look, keys));
            }
        }
    });
}

#[test]
fn preference_pages_keep_the_same_frame() {
    let ctx = egui::Context::default();
    let settings = crate::settings::Settings {
        updates: false,
        ..Default::default()
    };
    let mut app = App::new(&ctx, settings, None, crate::app::Start::default());
    app.dialog = Some(Dialog::Preferences);
    let kind = std::mem::discriminant(&Dialog::Preferences);
    let id = egui::Id::unique(("relieve dialog", kind));
    let small = egui::vec2(860.0, 540.0);
    for size in [egui::vec2(520.0, 320.0), small, egui::vec2(1440.0, 900.0)] {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
        let mut initial = None;
        for page in ["look", "files", "around", "view", "steps", "render", "look"] {
            app.pages.page = page.to_owned();
            for tick in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| app.show(ui));
                out.textures_delta.clear();
                // Allow sizing only on opening, never on a page change.
                if initial.is_none() && tick < 2 {
                    continue;
                }
                assert!(matches!(app.dialog, Some(Dialog::Preferences)));
                let rect = ctx.memory(|m| m.area_rect(id)).expect("Preferences");
                assert!(screen.contains_rect(rect), "{page} at {size:?}: {rect:?}");
                assert_eq!(rect, *initial.get_or_insert(rect), "page {page}");
            }
        }
    }
}
