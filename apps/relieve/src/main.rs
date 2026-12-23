// SPDX-License-Identifier: MIT OR Apache-2.0
//! Relieve: 3D modelling, materials and rendering.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod adjust;
mod app;
mod assets;
mod baking;
mod brush;
mod chrome;
mod control;
mod dialogs;

mod gesture;
mod graph;
mod home;
mod i18n;
mod jobs;
#[cfg(target_os = "linux")]
mod linux_menu;
mod map;
mod menu;
mod node_page;
mod outliner;
mod picker;
mod pictures;
mod preferences;
mod properties;
mod rescue;
mod ruler;
mod settings;
mod swatches;
mod theme;
mod thumbs;
mod updates;
mod view;
mod widgets;

use nodalia_splash::{Boot, Colors, Splash};
use nodalia_theme::for_egui::color;
use std::path::PathBuf;
use std::process::ExitCode;

const APP_ID: &str = "dev.danielmiguelt.Relieve";

const HELP: &str = "Usage: relieve [--control FILE] [SCENE OR MODEL]

  --control FILE  lets programs on this computer drive the window; FILE gets
                  the port and the token they need
  --version       says which one this is
  --help          says this";

fn main() -> ExitCode {
    let mut open = None;
    let mut control = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        match a.to_str() {
            Some("--version" | "-V") => {
                println!("relieve {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            Some("--help" | "-h") => {
                println!("{HELP}");
                return ExitCode::SUCCESS;
            }
            Some("--control") => match args.next() {
                Some(f) => control = Some(PathBuf::from(f)),
                None => {
                    eprintln!("relieve: --control needs a file");
                    return ExitCode::FAILURE;
                }
            },
            Some(o) if o.starts_with("--") => {
                eprintln!("relieve: there is no option {o}\n\n{HELP}");
                return ExitCode::FAILURE;
            }
            _ => open = Some(PathBuf::from(a)),
        }
    }
    // A launch that only names a file gives it to the Relieve already open. One with its own
    // settings or driven by a program is apart.
    let apart = control.is_some() || std::env::var_os("RELIEVE_CONFIG_DIR").is_some();
    let opener = nodalia_open::Config::new(APP_ID).hand_over(!apart);
    let opener = match opener.start(open) {
        nodalia_open::Launch::Forwarded => return ExitCode::SUCCESS,
        nodalia_open::Launch::Run(o) => o,
    };
    match run(opener, control) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("relieve: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(opener: nodalia_open::Opener, control: Option<PathBuf>) -> Result<(), String> {
    let folder = settings::folder();
    let settings = settings::Settings::load(folder.as_deref());
    let mut window = egui::ViewportBuilder::default()
        .with_title("Relieve")
        .with_app_id(APP_ID)
        .with_inner_size([1360.0, 860.0])
        .with_min_inner_size([860.0, 540.0]);
    if let Some((rgba, [w, h])) = assets::icon() {
        window = window.with_icon(egui::IconData {
            rgba,
            width: w as u32,
            height: h as u32,
        });
    }
    let options = eframe::NativeOptions {
        viewport: chrome::frame(
            window,
            chrome::NDL_CONTROLS_POSSIBLE && settings.own_controls,
        ),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    let start = move |cc: &eframe::CreationContext<'_>| {
        let ctx = &cc.egui_ctx;
        app::dress(ctx, &settings);
        let control = control.map(|f| control::listen(ctx, &f)).transpose()?;
        // A program that drives the window has nothing to wait for.
        let banner = (settings.banner && control.is_none()).then(|| banner(ctx));
        let start = app::Start {
            render: cc.wgpu_render_state.clone(),
            open: opener.initial_files().first().cloned(),
            opener: Some(opener),
            control,
        };
        let build = move |ctx: &egui::Context, ()| app::App::new(ctx, settings, folder, start);
        let boot = Boot::start(ctx, banner, |_| (), build);
        Ok(Box::new(boot) as Box<dyn eframe::App>)
    };
    eframe::run_native("Relieve", options, Box::new(start)).map_err(|e| e.to_string())
}

fn banner(ctx: &egui::Context) -> Splash {
    let p = theme::palette(theme::mode(ctx));
    let colors = Colors::new(
        color(p.surface_window),
        color(p.surface_panel),
        color(p.text_primary),
        color(p.text_secondary),
        color(p.accent_default),
        color(p.control_track),
    );
    let mut s = Splash::new("Relieve", env!("CARGO_PKG_VERSION"), colors)
        .with_status(&i18n::tr("Getting things ready…"))
        .with_backdrop_jpeg(assets::BANNER)
        .with_credit(&i18n::tr("Albrecht Dürer, Melencolia I, 1514"));
    if let Some((rgba, [w, h])) = assets::icon() {
        s = s.with_icon_rgba(rgba, w as u32, h as u32);
    }
    s
}
