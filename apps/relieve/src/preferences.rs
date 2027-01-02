// SPDX-License-Identifier: MIT OR Apache-2.0
//! The pages of Preferences.

use crate::app::App;
use crate::chrome;
use crate::i18n::{is_spanish, tr, trf};
use crate::pictures as pic;
use crate::settings::{Backdrop, Drag, Settings, Theme};
use crate::theme;
use crate::widgets as w;
use egui::{vec2, Ui};
use nodalia_theme::creator::{self as cr, Look};
use nodalia_theme::engineering::preferences::{self, pictures as shared, Card, Cx, Labels, Page};
use nodalia_theme::{engineering, Mode};
use relieve_scene::Unit;

/// A number at the right of its row.
fn number(ui: &mut Ui, look: &Look, v: &mut f32, how: &w::Number) {
    let mut f = (f64::from(*v) * 1e4).round() / 1e4;
    ui.allocate_ui(vec2(110.0, w::TALL), |ui| {
        if w::number(ui, look, &mut f, how) {
            *v = f as f32;
        }
    });
}

/// Which of some values is the one nearest to it.
fn nearest(all: &[f32], v: f32) -> usize {
    let far = |i: &usize| all.get(*i).map_or(f32::MAX, |a| (a - v).abs());
    (0..all.len())
        .min_by(|a, b| far(a).total_cmp(&far(b)))
        .unwrap_or(0)
}

impl App {
    pub fn preferences(&mut self, ui: &mut Ui, look: &Look) {
        let words = [
            "Appearance",
            "Start and files",
            "Navigation",
            "The view",
            "Precision",
            "Rendered view",
        ]
        .map(tr);
        let about = [
            "Colours, language and size of the window.",
            "How Relieve begins, and how it looks after your work.",
            "How the mouse moves you around the scene.",
            "What the view shows besides the scene.",
            "How far things go in steps.",
            "How clean the picture gets while you work.",
        ]
        .map(tr);
        let groups = [tr("Relieve"), tr("Work")];
        let of = [
            ("look", "palette", 0),
            ("files", "home", 0),
            ("around", "orbit", 1),
            ("view", "view", 1),
            ("steps", "ruler", 1),
            ("render", "image", 1),
        ];
        let pages: Vec<Page> = of
            .iter()
            .zip(words.iter().zip(&about))
            .map(|((id, icon, g), (name, about))| {
                Page::new(id, name, &groups[*g]).icon(icon).about(about)
            })
            .collect();
        let (search, none) = (tr("Search"), tr("No setting has those words."));
        let labels = Labels {
            search: &search,
            no_match: &none,
        };
        let eng = engineering::Look::new(look.palette);
        let mut s = self.settings.clone();
        let mut state = std::mem::take(&mut self.pages);
        // Room for the scroll bar beside the settings and not over them.
        ui.spacing_mut().scroll.floating_allocated_width = 12.0;
        preferences::show(
            ui,
            &eng,
            &pages,
            &mut state,
            &labels,
            |ui, cx, page| match page {
                "look" => looks(ui, cx, &mut s),
                "files" => files(ui, cx, look, &mut s),
                "around" => around(ui, cx, look, &mut s),
                "view" => view(ui, cx, look, &mut s),
                "steps" => steps(ui, cx, &mut s),
                _ => {
                    let all = [32, 64, 256, 1024];
                    let names = ["Fast", "Even", "Clean", "Final"].map(tr);
                    let notes = all.map(|n: u32| trf("{} samples", &[&n.to_string()]));
                    let drawn = all.map(pic::grain);
                    let cards: Vec<Card> = (0..all.len())
                        .map(|i| Card::new(&names[i], &drawn[i]).note(&notes[i]))
                        .collect();
                    let now = nearest(&all.map(|n| n as f32), s.live_samples as f32);
                    let hint = tr("How often each point is looked at before the rendered view rests. More is cleaner and takes longer.");
                    cx.section(ui, &tr("Quality"), |ui| {
                        if let Some(i) = cx.cards(ui, &tr("Samples"), &hint, &cards, now) {
                            s.live_samples = all[i];
                        }
                    });
                }
            },
        );
        self.pages = state;
        if s != self.settings {
            self.adopt(ui.ctx(), s);
        }
    }
}

fn looks(ui: &mut Ui, cx: &Cx, s: &mut Settings) {
    cx.section(ui, &tr("Colors"), |ui| {
        let all = [Theme::System, Theme::Light, Theme::Dark];
        let names = ["As the system", "Light theme", "Dark theme"].map(tr);
        let (light, dark) = (pic::look(Mode::Light), pic::look(Mode::Dark));
        let cards = [
            Card::new(&names[0], &pic::system),
            Card::new(&names[1], &light),
            Card::new(&names[2], &dark),
        ];
        let now = all.iter().position(|t| *t == s.theme).unwrap_or(0);
        if let Some(i) = cx.cards(ui, &tr("Theme"), "", &cards, now) {
            s.theme = all[i];
        }
    });
    cx.section(ui, &tr("Text"), |ui| {
        let codes = ["", "es", "en"];
        let system = tr("As the system");
        let now = codes.iter().position(|c| *c == s.language).unwrap_or(0);
        let names = [system.as_str(), "Español", "English"];
        if let Some(i) = cx.choice(ui, &tr("Language"), "", &names, now) {
            codes[i].clone_into(&mut s.language);
        }
        let sizes = [0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75];
        let names = sizes.map(|z| format!("{:.0} %", z * 100.0));
        let drawn = sizes.map(shared::interface_size);
        let cards: Vec<Card> = names
            .iter()
            .zip(&drawn)
            .map(|(n, d)| Card::new(n, d))
            .collect();
        let hint = tr("How large text and controls are.");
        if let Some(i) = cx.cards(ui, &tr("Size"), &hint, &cards, nearest(&sizes, s.zoom)) {
            s.zoom = sizes[i];
        }
    });
    cx.section(ui, &tr("Window"), |ui| {
        if chrome::NDL_CONTROLS_POSSIBLE {
            let names = [tr("Nodalia's"), tr("The desktop's")];
            let (own, plain) = (shared::window_buttons(true), shared::window_buttons(false));
            let cards = [Card::new(&names[0], &own), Card::new(&names[1], &plain)];
            let hint = tr("They change the next time Relieve starts.");
            let now = usize::from(!s.own_controls);
            if let Some(i) = cx.cards(ui, &tr("Window controls"), &hint, &cards, now) {
                s.own_controls = i == 0;
            }
        }
        let names = [tr("Moves"), tr("At once")];
        let (moves, still) = (shared::motion(true), shared::motion(false));
        let cards = [Card::new(&names[0], &moves), Card::new(&names[1], &still)];
        let hint = tr("Whether things move from one state to another or change at once.");
        if let Some(i) = cx.cards(ui, &tr("Movement"), &hint, &cards, usize::from(s.still)) {
            s.still = i == 1;
        }
    });
    let language = if is_spanish() { "es" } else { "en" };
    let title = nodalia_app_icon::texts(language).title;
    cx.block(ui, title, |ui| {
        let ink = nodalia_theme::for_egui::color(cx.look().palette.text_primary);
        let font = nodalia_theme::engineering::panel_title();
        ui.add_space(18.0);
        ui.label(egui::RichText::new(title).font(font).color(ink));
        ui.add_space(6.0);
        nodalia_app_icon::preferences(ui, language);
    });
}

fn files(ui: &mut Ui, cx: &Cx, look: &Look, s: &mut Settings) {
    cx.section(ui, &tr("When Relieve starts"), |ui| {
        let names = [tr("Home"), tr("A new scene")];
        let (home, scene) = (pic::opening(true), pic::opening(false));
        let cards = [Card::new(&names[0], &home), Card::new(&names[1], &scene)];
        if let Some(i) = cx.cards(ui, &tr("It shows"), "", &cards, usize::from(!s.home)) {
            s.home = i == 0;
        }
        let hint = tr("A picture while Relieve gets ready.");
        cx.switch(ui, &tr("Show the loading banner"), &hint, &mut s.banner);
        let hint = tr("It says something only when there is a new version.");
        cx.switch(ui, &tr("Look for updates"), &hint, &mut s.updates);
    });
    cx.section(ui, &tr("New scenes"), |ui| {
        let names = [tr("With a cube"), tr("Empty scene")];
        let (cube, none) = (pic::start(true), pic::start(false));
        let cards = [Card::new(&names[0], &cube), Card::new(&names[1], &none)];
        let hint =
            tr("What the New command starts with. The cube comes with a light and a camera.");
        if let Some(i) = cx.cards(
            ui,
            &tr("They start"),
            &hint,
            &cards,
            usize::from(s.start_empty),
        ) {
            s.start_empty = i == 1;
        }
        let names = Unit::ALL.map(Unit::sign);
        let hint = tr("How lengths are shown and typed. Each scene can change its own.");
        let now = Unit::ALL.iter().position(|u| *u == s.units).unwrap_or(2);
        if let Some(i) = cx.choice(ui, &tr("Units"), &hint, &names, now) {
            s.units = Unit::ALL[i];
        }
    });
    cx.section(ui, &tr("Safety"), |ui| {
        let all = [0, 1, 5, 10, 15, 30, 60];
        let names = all.map(|m| match m {
            0 => tr("Never"),
            m => format!("{m} min"),
        });
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let now = all.iter().position(|m| *m == s.autosave).unwrap_or(2);
        let hint = tr("A copy apart from your file, to go on from if Relieve closes unexpectedly.");
        if let Some(i) = cx.choice(ui, &tr("Safety copies"), &hint, &names, now) {
            s.autosave = all[i];
        }
    });
    cx.section(ui, &tr("Recent files"), |ui| {
        let many = s.recent.len();
        let hint = trf("{} files are remembered.", &[&many.to_string()]);
        cx.row(ui, &tr("Forget recent files"), &hint, |ui| {
            if cr::secondary_button(ui, look, &tr("Forget"), many > 0).clicked() {
                s.recent.clear();
            }
        });
    });
}

fn around(ui: &mut Ui, cx: &Cx, look: &Look, s: &mut Settings) {
    cx.section(ui, &tr("Mouse"), |ui| {
        let names = [tr("Turns the view"), tr("Moves the view")];
        let (turns, moves) = (pic::drag(true), pic::drag(false));
        let cards = [Card::new(&names[0], &turns), Card::new(&names[1], &moves)];
        let hint = tr("The same goes for a drag with Alt. With Shift it does the other one.");
        let now = usize::from(s.drag == Drag::Pan);
        if let Some(i) = cx.cards(ui, &tr("Middle button"), &hint, &cards, now) {
            s.drag = if i == 1 { Drag::Pan } else { Drag::Orbit };
        }
        let n = w::Number::new(0.2..=3.0, 0.01, 2).unit("×");
        cx.row(ui, &tr("Turning speed"), "", |ui| {
            number(ui, look, &mut s.orbit_speed, &n)
        });
        cx.row(ui, &tr("Zoom speed"), "", |ui| {
            number(ui, look, &mut s.zoom_speed, &n)
        });
        let hint = tr("The wheel goes nearer where it went farther.");
        cx.switch(ui, &tr("Zoom the other way"), &hint, &mut s.invert_zoom);
    });
    cx.section(ui, &tr("Turning"), |ui| {
        let names = [tr("Around what is selected"), tr("Flat side views")];
        let notes = [
            tr("The view turns around the selection."),
            tr("No perspective from the front, the top and the other sides."),
        ];
        let tiles = [
            (
                Card::new(&names[0], &pic::around).note(&notes[0]),
                s.around_selection,
            ),
            (
                Card::new(&names[1], &pic::flat).note(&notes[1]),
                s.flat_views,
            ),
        ];
        match cx.tiles(ui, &tr("The view"), "", &tiles) {
            Some(0) => s.around_selection = !s.around_selection,
            Some(_) => s.flat_views = !s.flat_views,
            None => {}
        }
    });
}

fn view(ui: &mut Ui, cx: &Cx, look: &Look, s: &mut Settings) {
    cx.section(ui, &tr("Behind the scene"), |ui| {
        let all = [Backdrop::Theme, Backdrop::Light, Backdrop::Dark];
        let names = ["As the theme", "Light background", "Dark background"].map(tr);
        let dark = theme::is_dark(look.palette);
        let drawn = all.map(|b| pic::backdrop(b, dark));
        let cards: Vec<Card> = names
            .iter()
            .zip(&drawn)
            .map(|(n, d)| Card::new(n, d))
            .collect();
        let now = all.iter().position(|b| *b == s.backdrop).unwrap_or(0);
        if let Some(i) = cx.cards(ui, &tr("Background"), "", &cards, now) {
            s.backdrop = all[i];
        }
    });
    cx.section(ui, &tr("Shown"), |ui| {
        let names = [
            tr("Grid on the ground"),
            tr("Handles on the selection"),
            tr("Counts in the status bar"),
        ];
        let tiles = [
            (Card::new(&names[0], &pic::grid), s.grid),
            (Card::new(&names[1], &pic::handles), s.gizmo),
            (Card::new(&names[2], &pic::counts), s.stats),
        ];
        match cx.tiles(ui, &tr("Besides the scene"), "", &tiles) {
            Some(0) => s.grid = !s.grid,
            Some(1) => s.gizmo = !s.gizmo,
            Some(_) => s.stats = !s.stats,
            None => {}
        }
    });
    cx.section(ui, &tr("Lens"), |ui| {
        let all = [24.0, 50.0, 100.0];
        let names = ["Wide", "Normal", "Long"].map(tr);
        let notes = all.map(|m| format!("{m} mm"));
        let drawn = all.map(pic::lens);
        let cards: Vec<Card> = (0..all.len())
            .map(|i| Card::new(&names[i], &drawn[i]).note(&notes[i]))
            .collect();
        let hint = tr("Short ones see more and bend it; long ones flatten.");
        let now = all
            .iter()
            .position(|m| (m - s.focal).abs() < 0.5)
            .unwrap_or(all.len());
        if let Some(i) = cx.cards(ui, &tr("The lens of the view"), &hint, &cards, now) {
            s.focal = all[i];
        }
        let n = w::Number::new(10.0..=300.0, 0.5, 0).unit(" mm");
        cx.row(ui, &tr("Focal length"), "", |ui| {
            number(ui, look, &mut s.focal, &n)
        });
    });
}

fn steps(ui: &mut Ui, cx: &Cx, s: &mut Settings) {
    cx.section(ui, &tr("With Ctrl held"), |ui| {
        let all = [0.001, 0.01, 0.1, 0.5, 1.0];
        let names = ["1 mm", "1 cm", "10 cm", "50 cm", "1 m"];
        let hint = tr("How far a drag moves things each time.");
        let now = nearest(&all, s.move_step);
        if let Some(i) = cx.choice(ui, &tr("Step to move"), &hint, &names, now) {
            s.move_step = all[i];
        }
        let all = [1.0, 5.0, 15.0, 45.0];
        let names = ["1°", "5°", "15°", "45°"];
        let hint = tr("With Shift too, a third of it.");
        let now = nearest(&all, s.turn_step);
        let pictures = all.map(|degrees| {
            move |sheet: &shared::Sheet| {
                let theta = degrees.to_radians();
                let end = (31.0 + 56.0 * theta.cos(), 51.0 - 56.0 * theta.sin());
                sheet.line((31.0, 51.0), (89.0, 51.0), 1.5, sheet.faint());
                sheet.line((31.0, 51.0), end, 2.0, sheet.accent());
                sheet.dot(31.0, 51.0, 3.0, sheet.ink());
                sheet.dot(end.0, end.1, 3.5, sheet.accent());
            }
        });
        let cards: Vec<Card> = names
            .iter()
            .zip(&pictures)
            .map(|(name, picture)| Card::new(name, picture))
            .collect();
        if let Some(i) = cx.cards(ui, &tr("Step to turn"), &hint, &cards, now) {
            s.turn_step = all[i];
        }
    });
}
