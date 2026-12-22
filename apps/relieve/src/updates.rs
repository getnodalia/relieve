// SPDX-License-Identifier: MIT OR Apache-2.0
//! New versions: a quiet look when Relieve starts, and "Check for updates…" in the menu. The steps
//! and their windows are `nodalia-update`'s, as in the other Nodalia applications.

use crate::i18n;
use crate::theme;
use egui::{vec2, CornerRadius, Margin};
use nodalia_update::egui::{Action, Updater};
use nodalia_update::Language;
use std::time::Duration;

/// Where the releases are, and which one this is.
const THIS: nodalia_update::App = nodalia_update::App {
    name: "Relieve",
    repo: "getnodalia/relieve",
    bundle: "Relieve.app",
    version: env!("CARGO_PKG_VERSION"),
    edition: None,
};

/// The bronze of the main button, in a light window and in a dark one: its text has the colour of
/// all text.
const BRONZE: [[u8; 3]; 2] = [[0xE3, 0xB7, 0x86], [0x96, 0x61, 0x2F]];

/// How long the window gets to close by itself before the new version takes over.
const PATIENCE: Duration = Duration::from_secs(5);

pub struct Updates(Option<Updater>);

impl Updates {
    /// `look`: whether to look for a new version now, saying something only if there is one.
    pub fn new(ctx: &egui::Context, look: bool) -> Updates {
        let mut u = Updater::new(THIS);
        if look {
            u.check_at_start(ctx);
        }
        Updates(Some(u))
    }

    /// Looks for a new version, and says what came of it.
    pub fn check(&mut self, ctx: &egui::Context) {
        if let Some(u) = &mut self.0 {
            u.check_now(ctx);
        }
    }

    /// Draws the window, if there is one. `safe`: nothing would be lost by closing now.
    pub fn show(&mut self, ctx: &egui::Context, safe: bool) {
        let language = if i18n::is_spanish() {
            Language::Spanish
        } else {
            Language::English
        };
        let Some(u) = self.0.take() else { return };
        let dark = theme::mode(ctx) == nodalia_theme::Mode::Dark;
        let mut u = u.with_accent(BRONZE[usize::from(dark)]);
        // The window takes its room and its corners from the menus: for this one, a dialog's.
        let usual = ctx.global_style();
        let mut style = (*usual).clone();
        style.spacing.menu_margin = Margin::same(20);
        style.spacing.button_padding = vec2(14.0, 6.0);
        style.visuals.menu_corner_radius = CornerRadius::same(14);
        style
            .text_styles
            .insert(egui::TextStyle::Heading, theme::strong(18.0));
        ctx.set_global_style(style);
        let done = [u.poll(), u.show(ctx, language, safe)];
        ctx.set_global_style(usual);
        self.0 = Some(u);
        for a in done {
            match a {
                Action::OpenUrl(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
                Action::Exit => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    std::thread::spawn(|| {
                        std::thread::sleep(PATIENCE);
                        std::process::exit(0);
                    });
                }
                Action::None => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodalia_update::egui::Status;

    #[test]
    fn a_look_at_the_start_says_nothing_until_it_finds_something() {
        let mut u = Updates::new(&egui::Context::default(), false);
        let u = u.0.as_mut().unwrap();
        u.set_status(Status::Checking { user: false });
        assert!(!u.is_open());
        u.set_status(Status::Checking { user: true });
        assert!(u.is_open());
    }
}
