// SPDX-License-Identifier: MIT OR Apache-2.0
//! What the person prefers, kept in a small file. A missing or odd file means the defaults.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The most of a settings file that is read.
const MOST: u64 = 1 << 20;
/// How many files are remembered.
const RECENT: usize = 24;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    pub fn egui(self) -> egui::ThemePreference {
        match self {
            Theme::System => egui::ThemePreference::System,
            Theme::Light => egui::ThemePreference::Light,
            Theme::Dark => egui::ThemePreference::Dark,
        }
    }
}

/// What the middle button, and a drag with Alt, does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Drag {
    #[default]
    Orbit,
    Pan,
}

/// What is behind the scene in the view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Backdrop {
    #[default]
    Theme,
    Light,
    Dark,
}

impl Backdrop {
    /// Whether it is dark, in a window that is or is not.
    pub fn dark(self, window: bool) -> bool {
        match self {
            Backdrop::Theme => window,
            Backdrop::Light => false,
            Backdrop::Dark => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub theme: Theme,
    /// "es", "en", or empty for the system's.
    pub language: String,
    /// Whether the window is drawn with Nodalia's controls, on Linux.
    pub own_controls: bool,
    pub banner: bool,
    pub home: bool,
    /// Looks for a new version at the start.
    pub updates: bool,
    /// How large everything is.
    pub zoom: f32,
    pub still: bool,
    pub drag: Drag,
    pub invert_zoom: bool,
    /// How fast a drag turns the view.
    pub orbit_speed: f32,
    pub zoom_speed: f32,
    /// Turns the view around what is selected.
    pub around_selection: bool,
    pub flat_views: bool,
    pub focal: f32,
    pub backdrop: Backdrop,
    pub grid: bool,
    pub gizmo: bool,
    pub stats: bool,
    /// New scenes have nothing in them, instead of a cube.
    pub start_empty: bool,
    /// What lengths are shown in, in new scenes.
    pub units: relieve_scene::Unit,
    /// Metres and degrees that a drag goes at a time with Ctrl.
    pub move_step: f32,
    pub turn_step: f32,
    /// Paths per pixel of the rendered view.
    pub live_samples: u32,
    /// Minutes between safety copies; none with 0.
    pub autosave: u32,
    pub recent: Vec<PathBuf>,
    /// The Orbe project that models were last sent to.
    pub orbe: Option<PathBuf>,
    pub recent_grid: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: Theme::System,
            language: String::new(),
            own_controls: true,
            banner: true,
            home: true,
            updates: true,
            zoom: 1.0,
            still: false,
            drag: Drag::Orbit,
            invert_zoom: false,
            orbit_speed: 1.0,
            zoom_speed: 1.0,
            around_selection: false,
            flat_views: true,
            focal: 50.0,
            backdrop: Backdrop::Theme,
            grid: true,
            gizmo: true,
            stats: true,
            start_empty: false,
            units: relieve_scene::Unit::Metres,
            move_step: 0.1,
            turn_step: 15.0,
            live_samples: 256,
            autosave: 5,
            recent: Vec::new(),
            orbe: None,
            recent_grid: true,
        }
    }
}

fn within(v: f32, lo: f32, hi: f32, or: f32) -> f32 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        or
    }
}

/// The folder for settings: `RELIEVE_CONFIG_DIR`, or the platform's.
pub fn folder() -> Option<PathBuf> {
    let env = |n: &str| std::env::var_os(n).filter(|v| !v.is_empty());
    if let Some(d) = env("RELIEVE_CONFIG_DIR") {
        return Some(PathBuf::from(d));
    }
    let base = if cfg!(windows) {
        env("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    } else {
        env("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| env("HOME").map(|h| PathBuf::from(h).join(".config")))
    };
    base.filter(|b| b.is_absolute()).map(|b| b.join("relieve"))
}

impl Settings {
    pub fn parse(text: &str) -> Settings {
        let mut s: Settings = serde_json::from_str(text).unwrap_or_default();
        s.zoom = within(s.zoom, 0.7, 2.0, 1.0);
        s.orbit_speed = within(s.orbit_speed, 0.2, 3.0, 1.0);
        s.zoom_speed = within(s.zoom_speed, 0.2, 3.0, 1.0);
        s.focal = within(s.focal, 10.0, 300.0, 50.0);
        s.move_step = within(s.move_step, 1e-4, 100.0, 0.1);
        s.turn_step = within(s.turn_step, 0.1, 90.0, 15.0);
        s.live_samples = s.live_samples.clamp(8, 4096);
        s.autosave = s.autosave.min(60);
        s.recent.truncate(RECENT);
        s
    }

    pub fn load(folder: Option<&Path>) -> Settings {
        let read = || {
            let p = folder?.join("settings.json");
            let small = std::fs::metadata(&p).ok()?.len() <= MOST;
            small.then(|| std::fs::read_to_string(p).ok()).flatten()
        };
        read().map_or_else(Settings::default, |t| Settings::parse(&t))
    }

    pub fn save(&self, folder: Option<&Path>) -> Result<(), String> {
        let Some(folder) = folder else { return Ok(()) };
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        relieve_scene::write_atomic(&folder.join("settings.json"), &text).map_err(|e| e.to_string())
    }

    /// Puts a file first among the recent ones.
    pub fn remember(&mut self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        self.recent.retain(|p| *p != path);
        self.recent.insert(0, path);
        self.recent.truncate(RECENT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_files_mean_the_defaults() {
        for t in ["", "[]", "{\"theme\":7}", "\u{0}"] {
            assert_eq!(Settings::parse(t), Settings::default());
        }
        let compact = Settings::parse(r#"{"zoom":0.75,"autosave":15}"#);
        assert_eq!((compact.zoom, compact.autosave), (0.75, 15));
        let large = Settings::parse(r#"{"zoom":1.75,"autosave":60}"#);
        assert_eq!((large.zoom, large.autosave), (1.75, 60));
        let s = Settings::parse("{\"zoom\":1e30,\"focal\":-4,\"theme\":\"dark\",\"more\":1}");
        assert_eq!((s.zoom, s.focal, s.theme), (2.0, 10.0, Theme::Dark));
    }

    #[test]
    fn settings_come_back() {
        let dir = std::env::temp_dir().join(format!("relieve-settings-{}", std::process::id()));
        let mut s = Settings {
            theme: Theme::Light,
            grid: false,
            ..Settings::default()
        };
        for i in 0..40 {
            s.remember(Path::new(&format!("/a/{}.rel", i % 30)));
        }
        assert_eq!(s.recent.len(), RECENT);
        assert_eq!(s.recent[0], Path::new("/a/9.rel"));
        s.save(Some(&dir)).unwrap();
        assert_eq!(Settings::load(Some(&dir)), s);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(Settings::load(Some(&dir)), Settings::default());
    }
}
