// SPDX-License-Identifier: MIT OR Apache-2.0
//! The first page: something to start from and what was open before.

use crate::app::{After, App};
use crate::i18n::tr;
use crate::theme;
use crate::thumbs::Of;
use crate::widgets as w;
use egui::{pos2, vec2, Align2, Color32, CornerRadius, Rect, Sense, Ui};
use nodalia_theme::creator::home::{self, Link, Pick, Rail, Recent, RecentLabels, RecentPick};
use nodalia_theme::creator::{secondary_button, Look};
use nodalia_theme::for_egui::color;

/// What one can start from: the word for the engine, its name and its icon.
const STARTS: [(&str, &str, &str); 4] = [
    ("cube", "Cube", "cube"),
    ("empty", "Empty scene", "axis"),
    ("study", "Study in stone", "sphere"),
    ("vases", "Three vases", "cylinder"),
];

impl App {
    pub fn home(&mut self, ui: &mut Ui, look: &Look, rect: Rect) {
        let (new, open, name) = (tr("New"), tr("Open…"), tr("Home"));
        let (site, code) = (tr("Website"), tr("Source code"));
        let links = [
            Link {
                icon: "globe",
                label: &site,
                url: crate::dialogs::WEBSITE,
            },
            Link {
                icon: "info",
                label: &code,
                url: crate::dialogs::SOURCE,
            },
        ];
        let rail = Rail {
            new_file: &new,
            open: &open,
            home: &name,
            learn: None,
            links: &links,
        };
        let mark = crate::app::draw_logo;
        let mut start = None;
        let mut picked = None;
        let pick = home::view(ui, look, rect, "Relieve", &mark, &rail, |ui| {
            if self.opened {
                ui.horizontal(|ui| {
                    let (icon, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    w::icon(ui, icon, "arrow-left", color(look.palette.text_secondary));
                    if secondary_button(ui, look, &tr("Back"), true).clicked() {
                        self.at_home = false;
                    }
                    ui.add(egui::Label::new(self.title()).truncate());
                });
                ui.add_space(16.0);
            }
            home::section_heading(ui, look, &tr("Start with"));
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(16.0, 16.0);
                for (id, says, icon) in STARTS {
                    if self.card(ui, look, id, &tr(says), icon) {
                        start = Some(id);
                    }
                }
            });
            ui.add_space(22.0);
            picked = self.recent_files(ui, look);
        });
        if let Some(id) = start {
            self.guard(After::New(id));
        }
        match picked {
            Some(RecentPick::Open(i)) => {
                if let Some(p) = self.settings.recent.get(i).cloned() {
                    self.guard(After::Open(p));
                }
            }
            Some(RecentPick::Remove(i)) if i < self.settings.recent.len() => {
                self.settings.recent.remove(i);
                self.save_settings();
            }
            Some(RecentPick::Clear) => {
                self.settings.recent.clear();
                self.save_settings();
            }
            Some(RecentPick::OpenDialog) => self.start("file.open"),
            _ => {}
        }
        match pick {
            Some(Pick::NewFile) => self.guard(After::New(self.fresh())),
            Some(Pick::Open) => self.start("file.open"),
            // Back to what was being done.
            Some(Pick::Home) if self.opened => self.at_home = false,
            Some(Pick::Link(i)) => {
                if let Some(l) = links.get(i) {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(l.url));
                }
            }
            _ => {}
        }
    }

    fn recent_files(&mut self, ui: &mut Ui, look: &Look) -> Option<RecentPick> {
        let words = [
            "Recent files",
            "Grid",
            "List",
            "Remove from recent files",
            "Clear recent files",
            "On this computer",
            "Drop a scene or a model anywhere to open it.",
        ]
        .map(tr);
        let labels = RecentLabels {
            heading: &words[0],
            grid: &words[1],
            list: &words[2],
            remove: &words[3],
            clear: &words[4],
            no_folder: &words[5],
            drop: &words[6],
            drop_icon: "cube",
        };
        let files = self.settings.recent.clone();
        let names: Vec<[String; 3]> = files
            .iter()
            .map(|p| {
                let part = |s: Option<&std::ffi::OsStr>| {
                    s.map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default()
                };
                let folder = part(p.parent().and_then(|d| d.file_name()));
                [part(p.file_stem()), folder, p.display().to_string()]
            })
            .collect();
        let list: Vec<Recent> = files
            .iter()
            .zip(&names)
            .map(|(p, n)| Recent {
                name: &n[0],
                folder: &n[1],
                path: &n[2],
                thumb: self
                    .thumbs
                    .get(ui.ctx(), &Of::File(p.clone()))
                    .map(|t| (t.id(), t.size_vec2())),
            })
            .collect();
        let was = self.settings.recent_grid;
        let picked = home::recents(ui, look, &labels, &list, &mut self.settings.recent_grid);
        if was != self.settings.recent_grid {
            self.save_settings();
        }
        picked
    }

    fn card(&mut self, ui: &mut Ui, look: &Look, id: &'static str, says: &str, icon: &str) -> bool {
        let p = look.palette;
        let width = card_width(ui.max_rect().width());
        let (rect, r) = ui.allocate_exact_size(vec2(width, 160.0), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, says));
        if r.hovered() || r.has_focus() {
            ui.painter().rect_filled(
                rect.expand(6.0),
                CornerRadius::same(16),
                color(p.control_bg_hover),
            );
        }
        let well = Rect::from_min_size(rect.min, vec2(width, 125.0));
        let round = CornerRadius::same(12);
        ui.painter()
            .rect_filled(well, round, color(p.surface_raised));
        let pictured = relieve_engine::SAMPLES.iter().any(|s| s.0 == id);
        let shown = pictured
            .then(|| self.thumbs.get(ui.ctx(), &Of::Sample(id)).map(|t| t.id()))
            .flatten();
        match shown {
            Some(t) => {
                let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter().add(
                    egui::epaint::RectShape::filled(well, round, Color32::WHITE)
                        .with_texture(t, full),
                );
            }
            None => {
                let at = Rect::from_center_size(well.center(), vec2(40.0, 40.0));
                w::icon(ui, at, icon, color(p.text_tertiary));
            }
        }
        ui.painter().text(
            pos2(rect.left() + 2.0, well.bottom() + 19.0),
            Align2::LEFT_CENTER,
            says,
            theme::medium(13.5),
            color(p.text_primary),
        );
        r.clicked()
    }
}

// Fit up to four starters across. Measure the page, not the space left on this row.
fn card_width(page: f32) -> f32 {
    let columns = ((page + 16.0) / 176.0).floor().clamp(1.0, 4.0);
    ((page + 16.0) / columns - 16.0).clamp(1.0, 200.0)
}

#[cfg(test)]
mod tests {
    use super::card_width;

    #[test]
    fn starters_fit_small_and_large_pages() {
        for (page, columns) in [(150.0, 1.0), (348.0, 2.0), (528.0, 3.0), (720.0, 4.0)] {
            let width = card_width(page);
            assert!(width * columns + (columns - 1.0) * 16.0 <= page);
            assert!(width <= 200.0);
        }
    }
}
