//! Renders the PathCraft shell offscreen to a PNG, without a window or a display:
//!
//! ```sh
//! cargo run -p pathcraft --example snapshot --features snapshot -- shell.png
//! ```
//!
//! The shell runs in the headless harness (`pathcraft_ui_egui::harness`) and is drawn by
//! egui's wgpu renderer into a texture. It needs a wgpu adapter: a GPU, or a software one
//! such as Mesa's lavapipe (Vulkan) or llvmpipe (OpenGL); egui_kittest prefers a CPU adapter
//! when there is one. Without an adapter the example ends with an error naming the problem.
//! The running app's own frames are captured by the control channel's `ui.screenshot`
//! (docs/control-protocol.md).
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

use eframe::egui_wgpu;
use egui_kittest::Harness;
use pathcraft_engine::commands::render::Image;
use pathcraft_engine::commands::render::encode_png;
use pathcraft_ui_egui::Shell;
use pathcraft_ui_egui::harness::SIZE;
use std::process::ExitCode;

fn render(out: &str) -> Result<(), String> {
    // The render state is built here, not by egui_kittest's default renderer, because that one
    // panics when there is no adapter.
    let setup = egui_kittest::wgpu::default_wgpu_setup();
    let instance = pollster::block_on(setup.new_instance());
    let state = pollster::block_on(egui_wgpu::RenderState::create(
        &egui_wgpu::WgpuConfiguration {
            wgpu_setup: setup,
            ..Default::default()
        },
        &instance,
        None,
        egui_wgpu::RendererOptions::PREDICTABLE,
    ))
    .map_err(|e| {
        format!(
            "no wgpu adapter to render with ({e}); a GPU driver or a software one (Mesa's \
             lavapipe or llvmpipe) is needed"
        )
    })?;
    let info = state.adapter.get_info();
    eprintln!(
        "snapshot: rendering with {} ({:?})",
        info.name, info.backend
    );
    let renderer = egui_kittest::wgpu::WgpuTestRenderer::from_render_state(state);
    let mut h = Harness::builder()
        .with_size(SIZE)
        .with_theme(eframe::egui::Theme::Dark)
        .renderer(renderer)
        .build_ui_state(
            |ui: &mut eframe::egui::Ui, shell: &mut Shell| shell.ui(ui),
            pathcraft_ui_egui::harness::shell(),
        );
    pathcraft_ui_egui::apply_style(&h.ctx);
    h.run();
    let img = h.render()?;
    let rgb: Vec<u8> = img
        .as_raw()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| p.iter().take(3).copied())
        .collect();
    let png = encode_png(&Image {
        width: img.width(),
        height: img.height(),
        rgb,
    })?;
    std::fs::write(out, png).map_err(|e| format!("{out}: {e}"))?;
    eprintln!("snapshot: wrote {out} ({} × {})", img.width(), img.height());
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out] = args.as_slice() else {
        eprintln!("usage: snapshot <out.png>");
        return ExitCode::from(2);
    };
    // wgpu and the drivers below it may panic instead of returning an error.
    match std::panic::catch_unwind(|| render(out)) {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(e)) => {
            eprintln!("snapshot: {e}");
            ExitCode::FAILURE
        }
        Err(_) => {
            eprintln!("snapshot: the renderer failed (see the panic message above)");
            ExitCode::FAILURE
        }
    }
}
