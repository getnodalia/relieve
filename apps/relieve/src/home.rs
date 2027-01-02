// SPDX-License-Identifier: MIT OR Apache-2.0
//! Scene presets and a tray of recent files and sample scenes on Creator Home.

use crate::app::{After, App};
use crate::i18n::{is_spanish, tr};
use crate::theme;
use crate::thumbs::Of;
use egui::{vec2, Rect, Ui};
use nodalia_theme::creator::Look;
use nodalia_theme::creator_start::{self as start, Pick, Sheet, Work};
use nodalia_theme::shell::{Colors, Style};
use nodalia_theme::Accent;
use relieve_engine::SAMPLES;

const RECENT: usize = 0;
const TEMPLATES: usize = 1;

impl App {
    /// Put the scene chosen in Preferences first, just like File > New.
    fn starters(&self) -> [(&'static str, String, String); 2] {
        let cube = ("cube", tr("Cube"), tr("Light and camera"));
        let empty = ("empty", tr("Empty scene"), tr("No objects"));
        if self.fresh() == "empty" {
            [empty, cube]
        } else {
            [cube, empty]
        }
    }

    pub fn home(&mut self, ui: &mut Ui, look: &Look, rect: Rect) {
        let words = start::words(if is_spanish() { "es" } else { "en" });
        let starters = self.starters();
        let sheets = starters.each_ref().map(|(_, name, detail)| Sheet {
            name,
            detail,
            size: (16, 10),
        });
        let remove = tr("Remove from recent files");
        let clear = tr("Clear recent files");
        let menu = [remove.as_str(), clear.as_str()];
        let files = &self.settings.recent;
        let recent: Vec<_> = files
            .iter()
            .map(|path| Work {
                title: path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default(),
                path: path.to_str().unwrap_or_default(),
                thumb: self
                    .thumbs
                    .get(ui.ctx(), &Of::File(path.clone()))
                    .map(|t| (t.id(), t.size_vec2())),
                size: Some(vec2(480.0, 300.0)),
                menu: &menu,
                ..Work::default()
            })
            .collect();

        let names = SAMPLES.map(|(_, name)| tr(name));
        let templates: Vec<_> = SAMPLES
            .iter()
            .zip(&names)
            .map(|(&(id, _), name)| Work {
                title: name,
                thumb: if self.home_start.shelf == TEMPLATES {
                    self.thumbs
                        .get(ui.ctx(), &Of::Sample(id))
                        .map(|t| (t.id(), t.size_vec2()))
                } else {
                    None
                },
                size: Some(vec2(480.0, 300.0)),
                ..Work::default()
            })
            .collect();
        let shelves = [
            start::Shelf {
                title: &tr("Recent files"),
                works: &recent,
                empty: &tr("Drop a scene or a model anywhere to open it."),
            },
            start::Shelf {
                title: words.templates,
                works: &templates,
                empty: "",
            },
        ];
        let page = start::Home {
            words,
            kind: start::Kind::Design,
            sheets: &sheets,
            custom: false,
            shelves: &shelves,
            extras: &[],
        };

        // Relieve supplies its own bronze palette. The shared neutral shell supplies surfaces.
        let p = look.palette;
        let accent = Accent::Nodalia;
        let mut colors = Colors::new(theme::is_dark(p), accent);
        colors.bg = p.surface_window;
        colors.accent = p.accent_default;
        colors.on_accent = p.text_on_accent;
        let style = Style::new(colors)
            .strong_family(look.strong.clone())
            .medium_family(look.medium.clone());
        if let Some(pick) = start::view(ui, &style, accent, rect, &page, &mut self.home_start) {
            self.home_pick(pick);
        }
    }

    fn home_pick(&mut self, pick: Pick) {
        match pick {
            Pick::Sheet(index) => {
                if let Some(&(id, _, _)) = self.starters().get(index) {
                    self.guard(After::New(id));
                }
            }
            Pick::Open => self.start("file.open"),
            Pick::Work {
                shelf: TEMPLATES,
                index,
            } => {
                if let Some(&(id, _)) = SAMPLES.get(index) {
                    self.guard(After::New(id));
                }
            }
            Pick::Work {
                shelf: RECENT,
                index,
            } => {
                if let Some(path) = self.settings.recent.get(index).cloned() {
                    self.guard(After::Open(path));
                }
            }
            Pick::Menu {
                shelf: RECENT,
                index,
                item: 0,
            } if index < self.settings.recent.len() => {
                self.settings.recent.remove(index);
                self.save_settings();
            }
            Pick::Menu {
                shelf: RECENT,
                item: 1,
                ..
            } => {
                self.settings.recent.clear();
                self.save_settings();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Start;
    use crate::settings::{Settings, Theme};

    #[test]
    fn creator_home_opens_the_selected_scene_and_keeps_templates_separate() {
        for theme in [Theme::Light, Theme::Dark] {
            let ctx = egui::Context::default();
            let settings = Settings {
                theme,
                updates: false,
                start_empty: true,
                ..Default::default()
            };
            let mut app = App::new(&ctx, settings, None, Start::default());
            assert_eq!(app.home_start.shelf, TEMPLATES);
            for size in [vec2(860.0, 540.0), vec2(1440.0, 900.0)] {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| app.show(ui));
                out.textures_delta.clear();
                let visible = |pick| app.home_start.spots().iter().any(|(p, _)| *p == pick);
                assert!(visible(Pick::Open));
                assert!(visible(Pick::Sheet(0)));
                assert!(visible(Pick::Sheet(1)));
                for index in 0..SAMPLES.len() {
                    assert!(visible(Pick::Work {
                        shelf: TEMPLATES,
                        index,
                    }));
                }
            }
            app.home_pick(Pick::Sheet(0));
            assert!(!app.at_home && app.opened);
            assert!(app.session.scene().objects.is_empty());
            app.at_home = true;
            app.home_pick(Pick::Sheet(1));
            assert_eq!(app.session.scene().objects.len(), 3);
            for (index, (id, _)) in SAMPLES.into_iter().enumerate() {
                app.start("ui.home");
                assert!(app.at_home);
                app.home_pick(Pick::Work {
                    shelf: TEMPLATES,
                    index,
                });
                assert!(!app.at_home);
                let expected = relieve_engine::sample(id).map(|s| s.objects.len());
                assert_eq!(Some(app.session.scene().objects.len()), expected);
            }
            app.settings.recent.push("sculpture.rel".into());
            app.home_pick(Pick::Menu {
                shelf: TEMPLATES,
                index: 0,
                item: 1,
            });
            assert_eq!(app.settings.recent.len(), 1);
            app.home_pick(Pick::Menu {
                shelf: RECENT,
                index: 0,
                item: 0,
            });
            assert!(app.settings.recent.is_empty());
        }
    }
}
