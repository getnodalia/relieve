// SPDX-License-Identifier: MIT OR Apache-2.0
//! What there is to do, as menus: for the row under the title bar, for the desktop's own menu bar
//! and for the keyboard. The engine's commands say themselves in which menu they go.

use crate::i18n::{tr, trf};
use egui::{Key, KeyboardShortcut, Modifiers};
use relieve_engine::commands;

/// What only the window can do: id, name, menu and keys.
pub const OWN: &[(&str, &str, &str, &str)] = &[
    ("ui.saveAs", "Save as…", "File", "Ctrl+Shift+S"),
    (
        "ui.sendToOrbeElsewhere",
        "Send to another Orbe project…",
        "File",
        "",
    ),
    ("ui.home", "Home", "File", ""),
    ("view.frame", "Frame selected", "View", "Period"),
    ("view.all", "Frame all", "View", "Home"),
    ("view.camera", "Camera", "View", "0"),
    ("view.top", "Top", "View", "7"),
    ("view.bottom", "Bottom", "View", "Ctrl+7"),
    ("view.front", "Front", "View", "1"),
    ("view.back", "Back", "View", "Ctrl+1"),
    ("view.right", "Right", "View", "3"),
    ("view.left", "Left", "View", "Ctrl+3"),
    ("view.flat", "Perspective or flat", "View", "5"),
    ("view.wire", "Wireframe", "View", "Shift+Z"),
    ("view.solid", "Solid", "View", ""),
    ("view.material", "Materials", "View", ""),
    ("view.rendered", "Rendered", "View", "Z"),
    ("view.through", "See through", "View", "Alt+Z"),
    ("view.grid", "Grid", "View", ""),
    ("view.toCamera", "Put the camera here", "View", "Ctrl+Alt+0"),
    ("ui.preferences", "Preferences", "", "Ctrl+Comma"),
    ("ui.shortcuts", "Keyboard shortcuts", "", "F1"),
    ("ui.updates", "Check for updates…", "", ""),
    ("ui.about", "About Relieve", "", ""),
];

/// Commands with a word said: id, the command it stands for, and label. Each comes in the menus
/// after the command that goes with it.
pub const SAID: [(&str, &str, &str); 6] = [
    ("ui.unite", "object.boolean", "Unite"),
    ("ui.subtract", "object.boolean", "Subtract"),
    ("ui.intersect", "object.boolean", "Intersect"),
    ("ui.clearSeam", "uv.markSeam", "Clear seam"),
    ("ui.clearPin", "uv.pin", "Unpin in the map"),
    ("ui.shadeFlat", "object.shade", "Shade flat"),
];

/// The menus, in order.
pub const MENUS: [&str; 9] = [
    "File",
    "Edit",
    "Select",
    "Add",
    "Transform",
    "Object",
    "Mesh",
    "Render",
    "View",
];

/// The shapes that can be added: the word for the engine, the name and the icon.
pub const SHAPES: [(&str, &str, &str); 10] = [
    ("cube", "Cube", "cube"),
    ("plane", "Plane", "plane"),
    ("grid", "Grid", "grid"),
    ("circle", "Circle", "circle"),
    ("cylinder", "Cylinder", "cylinder"),
    ("cone", "Cone", "triangle"),
    ("sphere", "Sphere", "sphere"),
    ("icosphere", "Icosphere", "polygon"),
    ("torus", "Torus", "donut"),
    ("monolith", "Monolith", "object"),
];

/// The kinds of light.
pub const LIGHTS: [(&str, &str, &str); 4] = [
    ("point", "Point light", "bulb"),
    ("sun", "Sun light", "sun"),
    ("spot", "Spotlight", "flash"),
    ("area", "Area light", "surface"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: &'static str,
    /// Already in the person's language.
    pub label: String,
    pub keys: &'static str,
    /// Whether a line goes before it.
    pub apart: bool,
    pub icon: &'static str,
}

/// Where a group begins inside its menu.
const APART: [&str; 17] = [
    "file.save",
    "file.import",
    "ui.home",
    "mode.toggle",
    "select.more",
    "select.vertexMode",
    "transform.apply",
    "object.join",
    "object.shade",
    "mesh.subdivide",
    "mesh.duplicate",
    "mesh.smooth",
    "uv.markSeam",
    "uv.relax",
    "view.camera",
    "view.wire",
    "view.through",
];

/// What is done by pointing at something, not from a menu.
const POINTED: [&str; 3] = ["select.objects", "select.parts", "select.loop"];

/// What is in a menu.
pub fn items(menu: &str) -> Vec<Item> {
    let mut list = Vec::new();
    let item = |id: &'static str, label, keys| Item {
        id,
        label,
        keys,
        apart: APART.contains(&id),
        icon: "",
    };
    if menu == "Add" {
        for (i, (kind, label, icon)) in SHAPES.iter().chain(&LIGHTS).enumerate() {
            let mut it = item(kind, tr(label), "");
            it.icon = icon;
            it.apart = i == SHAPES.len();
            list.push(it);
        }
        for (id, label, icon) in [
            ("camera.add", "Camera", "camera"),
            ("empty.add", "Empty", "axis"),
        ] {
            let mut it = item(id, tr(label), "");
            it.icon = icon;
            it.apart = id == "camera.add";
            list.push(it);
        }
        return list;
    }
    for c in commands().filter(|c| c.menu == menu && !POINTED.contains(&c.id)) {
        list.push(item(c.id, tr(c.label), c.shortcut));
        if c.id == "file.save" {
            list.extend(
                own(menu)
                    .filter(|o| o.0 == "ui.saveAs")
                    .map(|o| item(o.0, tr(o.1), o.3)),
            );
        }
        // Those that need a word said first.
        let after = match c.id {
            "object.join" => "object.boolean",
            id => id,
        };
        for s in SAID.iter().filter(|s| s.1 == after) {
            list.push(item(s.0, tr(s.2), ""));
        }
    }
    list.extend(
        own(menu)
            .filter(|o| o.0 != "ui.saveAs")
            .map(|o| item(o.0, tr(o.1), o.3)),
    );
    list
}

fn own(
    menu: &str,
) -> impl Iterator<Item = &'static (&'static str, &'static str, &'static str, &'static str)> + '_ {
    OWN.iter().filter(move |o| o.2 == menu)
}

/// The menus with their names, the app's own first, for a menu bar outside the window.
#[cfg(any(target_os = "linux", test))]
pub fn tree() -> Vec<(String, Vec<Item>)> {
    let app = own("").map(|o| Item {
        id: o.0,
        label: tr(o.1),
        keys: o.3,
        apart: o.0 == "ui.preferences",
        icon: "",
    });
    let mut app: Vec<Item> = app.collect();
    app.rotate_right(1);
    let mut all = vec![("Relieve".to_owned(), app)];
    all.extend(MENUS.iter().map(|m| (tr(m), items(m))));
    all
}

/// Every id with keys, and the keys.
pub fn keys() -> impl Iterator<Item = (&'static str, &'static str, KeyboardShortcut)> {
    let own = OWN.iter().map(|o| (o.0, o.1, o.3));
    commands()
        .map(|c| (c.id, c.label, c.shortcut))
        .chain(own)
        .filter_map(|(id, label, k)| Some((id, label, shortcut(k)?)))
}

/// Keys written as “Ctrl+B”.
pub fn shortcut(text: &str) -> Option<KeyboardShortcut> {
    let mut with = Modifiers::NONE;
    let mut key = None;
    for part in text.split('+') {
        match part {
            "Ctrl" => with |= Modifiers::COMMAND,
            "Shift" => with |= Modifiers::SHIFT,
            "Alt" => with |= Modifiers::ALT,
            k => key = Key::from_name(k),
        }
    }
    Some(KeyboardShortcut::new(with, key?))
}

/// The keys as people read them.
pub fn written(keys: &str) -> String {
    let mac = cfg!(target_os = "macos");
    let part = |k: &str| match k {
        "Ctrl" if mac => "⌘".to_owned(),
        "Alt" if mac => "⌥".to_owned(),
        "Shift" if mac => "⇧".to_owned(),
        "Ctrl" => "Ctrl".to_owned(),
        "Shift" => tr("Shift"),
        "Home" => tr("Home key"),
        "Period" => ".".to_owned(),
        "Comma" => ",".to_owned(),
        "Plus" => "+".to_owned(),
        "Minus" => "−".to_owned(),
        k => k.to_owned(),
    };
    let all: Vec<String> = keys.split('+').map(part).collect();
    all.join(if mac { "" } else { "+" })
}

/// The name of something that can be done, and its keys.
pub fn label_of(id: &str) -> (String, &'static str) {
    if let Some(s) = SAID.iter().find(|s| s.0 == id) {
        return (tr(s.2), "");
    }
    let own = OWN.iter().map(|o| (o.0, o.1, o.3));
    commands()
        .map(|c| (c.id, c.label, c.shortcut))
        .chain(own)
        .find(|c| c.0 == id)
        .map_or_else(|| (id.to_owned(), ""), |c| (tr(c.1), c.2))
}

/// The id as this program writes it, if there is such a thing to do.
pub fn known(id: &str) -> Option<&'static str> {
    let shapes = SHAPES.iter().chain(&LIGHTS).map(|s| s.0);
    commands()
        .map(|c| c.id)
        .chain(OWN.iter().map(|o| o.0))
        .chain(shapes)
        .chain(SAID.iter().map(|s| s.0))
        .find(|i| *i == id)
}

/// The same in one text.
pub fn named(id: &str) -> String {
    match label_of(id) {
        (label, "") => label,
        (label, keys) => trf("{} ({})", &[&label, &written(keys)]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_is_understood_and_every_command_with_a_menu_is_in_it() {
        for c in commands() {
            assert!(
                c.shortcut.is_empty() || shortcut(c.shortcut).is_some(),
                "{}: {}",
                c.id,
                c.shortcut
            );
            assert!(c.menu.is_empty() || MENUS.contains(&c.menu), "{}", c.id);
        }
        for o in OWN {
            assert!(
                o.3.is_empty() || shortcut(o.3).is_some(),
                "{}: {}",
                o.0,
                o.3
            );
        }
        let ids: Vec<_> = MENUS.iter().flat_map(|m| items(m)).map(|i| i.id).collect();
        for c in commands().filter(|c| !c.menu.is_empty() && c.menu != "Add") {
            let times = usize::from(!POINTED.contains(&c.id));
            assert_eq!(
                ids.iter().filter(|i| **i == c.id).count(),
                times,
                "{}",
                c.id
            );
        }
        assert_eq!(tree()[0].1[0].id, "ui.about");
    }

    #[test]
    fn icons_exist() {
        for source in [
            include_str!("app.rs"),
            include_str!("brush.rs"),
            include_str!("map.rs"),
            include_str!("node_page.rs"),
            include_str!("properties.rs"),
        ] {
            for name in source.split("w::tool(ui, look, \"").skip(1) {
                let name = name.split('"').next().unwrap_or("");
                assert!(nodalia_theme::icons::get(name).is_some(), "{name}");
            }
        }
        let brushes = crate::brush::BRUSHES.iter().map(|b| b.2);
        for icon in SHAPES.iter().chain(&LIGHTS).map(|s| s.2).chain(brushes) {
            assert!(nodalia_theme::icons::get(icon).is_some(), "{icon}");
        }
    }
}
