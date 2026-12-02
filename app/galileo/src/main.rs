//! Galileo — a high-performance virtual globe.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod icons;
mod nav;
mod overlays;
mod places;
mod profile;
mod resources;
mod settings;
mod tools;
mod ui;
mod walk;

use eframe::egui;

/// Procedural window icon: a small shaded globe.
fn icon() -> egui::IconData {
    let n = 64u32;
    let mut rgba = vec![0u8; (n * n * 4) as usize];
    for y in 0..n {
        for x in 0..n {
            let dx = (x as f32 + 0.5) / n as f32 * 2.0 - 1.0;
            let dy = (y as f32 + 0.5) / n as f32 * 2.0 - 1.0;
            let d = (dx * dx + dy * dy).sqrt();
            let i = ((y * n + x) * 4) as usize;
            if d <= 0.95 {
                let z = (1.0 - d * d).max(0.0).sqrt();
                let light = (0.35 + 0.65 * (z * 0.8 - dx * 0.3 - dy * 0.3)).clamp(0.2, 1.0);
                let land =
                    ((dx * 5.0).sin() * (dy * 4.0 + 1.0).cos() + (dx * 2.3 + dy * 3.1).sin()) > 0.6;
                let (r, g, b) = if land {
                    (70.0, 160.0, 80.0)
                } else {
                    (40.0, 110.0, 210.0)
                };
                rgba[i] = (r * light) as u8;
                rgba[i + 1] = (g * light) as u8;
                rgba[i + 2] = (b * light) as u8;
                rgba[i + 3] = 255;
            } else if d <= 1.0 {
                rgba[i..i + 4].copy_from_slice(&[150, 200, 255, ((1.0 - d) / 0.05 * 200.0) as u8]);
            }
        }
    }
    egui::IconData {
        rgba,
        width: n,
        height: n,
    }
}

/// eframe's default device, plus the optional features the globe renderer uses when available
/// (float depth with stencil for draped polygons, unclipped depth for their volumes).
fn wgpu_options() -> eframe::egui_wgpu::WgpuConfiguration {
    use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};
    use eframe::wgpu;
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    let base = setup.device_descriptor.clone();
    setup.device_descriptor = std::sync::Arc::new(move |adapter| {
        let mut d = base(adapter);
        d.required_features |= adapter.features()
            & (wgpu::Features::DEPTH32FLOAT_STENCIL8 | wgpu::Features::DEPTH_CLIP_CONTROL);
        d
    });
    let defaults = eframe::NativeOptions::default().wgpu_options;
    WgpuConfiguration {
        wgpu_setup: WgpuSetup::CreateNew(setup),
        ..defaults
    }
}

fn main() -> eframe::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn,galileo=info,wgpu_core=error,wgpu_hal=error".into()),
        )
        .init();
    let open: Vec<std::path::PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    let paths = settings::Paths::detect();
    tracing::info!(
        "data folder: {}",
        paths
            .config_dir
            .parent()
            .unwrap_or(&paths.config_dir)
            .display()
    );
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Galileo")
            .with_app_id("galileo")
            .with_inner_size([1400.0, 900.0])
            .with_min_inner_size([800.0, 500.0])
            .with_drag_and_drop(true)
            .with_icon(icon()),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: wgpu_options(),
        persistence_path: Some(paths.window_state_file()),
        ..Default::default()
    };
    eframe::run_native(
        "Galileo",
        options,
        Box::new(move |cc| Ok(Box::new(app::GalileoApp::new(cc, paths, open)))),
    )
}
