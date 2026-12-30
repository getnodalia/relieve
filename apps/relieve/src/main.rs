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
    let icon = nodalia_app_icon::Chooser::load(&nodalia_app_icon::apps::RELIEVE, folder.clone());
    let window = egui::ViewportBuilder::default()
        .with_title("Relieve")
        .with_app_id(APP_ID)
        .with_inner_size([1360.0, 860.0])
        .with_min_inner_size([860.0, 540.0])
        .with_icon(icon.window_icon());
    let options = eframe::NativeOptions {
        viewport: chrome::frame(
            window,
            chrome::NDL_CONTROLS_POSSIBLE && settings.own_controls,
        ),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: gpu(),
        ..Default::default()
    };
    let start = move |cc: &eframe::CreationContext<'_>| {
        let ctx = &cc.egui_ctx;
        app::dress(ctx, &settings);
        let control = control.map(|f| control::listen(ctx, &f)).transpose()?;
        // A program that drives the window has nothing to wait for.
        let banner = (settings.banner && control.is_none()).then(|| banner(ctx, &icon));
        if let Err(e) = icon.install(ctx) {
            eprintln!("relieve: the app icon was not shown in the system: {e}");
        }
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

/// How the GPU is opened. eframe asks OpenGL for no storage buffers at all, although most such
/// GPUs have them, and the view needs one for materials made with nodes.
fn gpu() -> eframe::egui_wgpu::WgpuConfiguration {
    use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup};
    let mut config = WgpuConfiguration::default();
    if let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup {
        let usual = setup.device_descriptor.clone();
        setup.device_descriptor = std::sync::Arc::new(move |adapter| {
            let mut d = usual(adapter);
            let (has, l) = (adapter.limits(), &mut d.required_limits);
            l.max_storage_buffers_per_shader_stage = l
                .max_storage_buffers_per_shader_stage
                .max(has.max_storage_buffers_per_shader_stage.min(4));
            l.max_storage_buffer_binding_size = l
                .max_storage_buffer_binding_size
                .max(has.max_storage_buffer_binding_size.min(128 << 20));
            d
        });
    }
    config
}

fn banner(ctx: &egui::Context, icon: &nodalia_app_icon::Chooser) -> Splash {
    let p = theme::palette(theme::mode(ctx));
    let colors = Colors::new(
        color(p.surface_window),
        color(p.surface_panel),
        color(p.text_primary),
        color(p.text_secondary),
        color(p.accent_default),
        color(p.control_track),
    );
    let icon = icon.picture(256);
    Splash::new("Relieve", env!("CARGO_PKG_VERSION"), colors)
        .with_status(&i18n::tr("Getting things ready…"))
        .with_backdrop_jpeg(assets::BANNER)
        .with_credit(&i18n::tr("Albrecht Dürer, Melencolia I, 1514"))
        .with_icon_rgba(icon.rgba, icon.width, icon.height)
}
