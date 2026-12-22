// SPDX-License-Identifier: MIT OR Apache-2.0
//! The same menus in the desktop's top bar, over D-Bus. Only a desktop that pairs menus with
//! windows by process shows them; with any other nothing is registered and the window keeps its
//! own row of menus.

use crate::menu::tree;
use nodalia_global_menu::{Entry, GlobalMenu, Menu};

/// Offers the menus to the desktop.
pub fn install(ctx: &egui::Context) -> Option<GlobalMenu> {
    std::env::var_os("WAYLAND_DISPLAY").filter(|v| !v.is_empty())?;
    let ctx = ctx.clone();
    GlobalMenu::start(&menus(), move || ctx.request_repaint())
}

pub fn menus() -> Vec<Menu> {
    let entries = |items: Vec<crate::menu::Item>| {
        let mut all = Vec::new();
        for i in items {
            if i.apart {
                all.push(Entry::Separator);
            }
            all.push(Entry::action(i.id.to_owned(), i.label));
        }
        all
    };
    tree()
        .into_iter()
        .map(|(name, items)| Menu::new(name, entries(items)))
        .collect()
}
