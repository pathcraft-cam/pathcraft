//! Benchmark of the 3D view (M2.4): a toolpath of N segments (default 1 000 000) through every
//! stage the app runs: the engine's preview (`preview::segments`) and its base64 encoding, the
//! UI's decoding and checks (`Scene::from_value`), the buffer build, the upload, and frames
//! rendered offscreen by the same `ViewRenderer` the paint callback uses.
//!
//! ```sh
//! cargo run --release -p pathcraft-ui-egui --features wgpu --example view3d_bench -- [segments]
//! ```
//!
//! Last, it draws the view as the app does (the `View3d` widget in an egui frame, its paint
//! callback, egui_wgpu's renderer), reads the frame back and checks that the toolpath colours
//! are on screen; a frame without them is an error.
//!
//! The frame time needs a wgpu adapter. Without a GPU, Mesa's lavapipe (Vulkan, software) or
//! llvmpipe (GL) serves; `WGPU_BACKEND=vulkan` or `gl` picks one. It prints what it used.
// Timing a benchmark is what wall-clock time is for here; nothing it measures reaches output.
#![allow(clippy::disallowed_methods)]

use egui_wgpu::wgpu;
use pathcraft_engine::base64;
use pathcraft_engine::preview;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_ir::AxisMode;
use pathcraft_ir::Block;
use pathcraft_ir::FeedClass;
use pathcraft_ir::Item;
use pathcraft_ir::Move;
use pathcraft_ir::MoveKind;
use pathcraft_ir::OpRef;
use pathcraft_ir::Program;
use pathcraft_ir::Shape;
use pathcraft_ui_egui::egui;
use pathcraft_ui_egui::view3d::View3d;
use pathcraft_ui_egui::view3d::buffers;
use pathcraft_ui_egui::view3d::camera::Camera;
use pathcraft_ui_egui::view3d::gpu;
use pathcraft_ui_egui::view3d::scene::Scene;
use std::future::Future;
use std::sync::Arc;
use std::task::Context;
use std::task::Poll;
use std::task::Wake;
use std::time::Instant;

/// A zigzag raster with plunges, retracts and links: `n` line moves in a 300 × 200 mm area.
fn program(n: usize) -> Program {
    let mut items = Vec::with_capacity(n);
    let row = 1000usize;
    for i in 0..n {
        let (r, c) = (i / row, i % row);
        let x = if r % 2 == 0 { c } else { row - c } as f64 * 0.3;
        let y = (r as f64 * 0.2) % 200.0;
        let (kind, z) = match i % 50 {
            0 => (MoveKind::Rapid, 5.0),
            1 => (feed(FeedClass::Plunge), -1.0),
            49 => (feed(FeedClass::Link), -1.0),
            _ => (feed(FeedClass::Cut), -1.0 - (i % 7) as f64 * 0.01),
        };
        items.push(Item::Move(Move {
            kind,
            shape: Shape::Line,
            to: Pose::new(Vec3::new(x, y, z), UnitVec3::Z),
            hint: vec![],
        }));
    }
    Program {
        setup: "top".into(),
        blocks: vec![Block {
            source: OpRef {
                op_id: "op-1".into(),
                region: None,
            },
            axis_mode: AxisMode::Fixed,
            items,
        }],
    }
}

fn feed(class: FeedClass) -> MoveKind {
    MoveKind::Feed { f: 1000.0, class }
}

/// The `value` of `view.scene` for this toolpath and a 300 × 200 × 10 mm stock.
fn scene_value(s: &preview::Segments) -> serde_json::Value {
    serde_json::json!({
        "setup": "top",
        "frame": "workpiece",
        "wcs_origin": [0.0, 0.0, 0.0],
        "stock": { "min": [0.0, 0.0, -10.0], "max": [300.0, 200.0, 0.0] },
        "parts": [],
        "toolpath": {
            "setup": "top",
            "segments": s.len(),
            "points_f32": base64::encode(&s.points_f32_le()),
            "classes_u8": base64::encode(&s.classes),
            "classes": [],
            "blocks": [],
            "bbox": { "min": [0.0, 0.0, 0.0], "max": [0.0, 0.0, 0.0] },
            "tolerance": 0.01
        }
    })
}

struct Unpark(std::thread::Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Runs a future to completion on this thread (wgpu's adapter and device requests).
fn block_on<F: Future>(f: F) -> F::Output {
    let waker = Arc::new(Unpark(std::thread::current())).into();
    let mut cx = Context::from_waker(&waker);
    let mut f = std::pin::pin!(f);
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::park();
    }
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn main() -> Result<(), String> {
    let n: usize = match std::env::args().nth(1) {
        Some(a) => a.parse().map_err(|e| format!("segments: {e}"))?,
        None => 1_000_000,
    };
    println!("segments: {n}");

    let t = Instant::now();
    let p = program(n);
    let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
    let segs = preview::segments(&p, start, 0.01, preview::MAX_SEGMENTS).map_err(|e| e.message)?;
    let value = scene_value(&segs);
    println!("engine: preview and base64:      {:8.1} ms", ms(t));
    let json_bytes = value["toolpath"]["points_f32"].as_str().map_or(0, str::len)
        + value["toolpath"]["classes_u8"].as_str().map_or(0, str::len);
    println!(
        "        base64 payload:          {:8.1} MB",
        json_bytes as f64 / 1e6
    );

    let t = Instant::now();
    let scene = Scene::from_value(&value)?;
    println!("ui:     decode and check:        {:8.1} ms", ms(t));
    let t = Instant::now();
    let b = buffers::build(&scene)?;
    println!(
        "ui:     buffer build:            {:8.1} ms ({:.1} MB of vertices and indices)",
        ms(t),
        (b.lines.len() + b.line_indices.len() + b.mesh.len()) as f64 / 1e6
    );

    let instance = egui_wgpu::wgpu::Instance::new(
        egui_wgpu::wgpu::InstanceDescriptor::new_without_display_handle_from_env(),
    );
    let adapter = match block_on(instance.request_adapter(
        &egui_wgpu::wgpu::RequestAdapterOptions {
            power_preference: egui_wgpu::wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            ..Default::default()
        },
    )) {
        Ok(a) => a,
        Err(e) => {
            println!("gpu:    no wgpu adapter ({e}); frame time not measured");
            return Ok(());
        }
    };
    let info = adapter.get_info();
    println!(
        "gpu:    adapter {} ({:?}, {:?}, driver {} {})",
        info.name, info.backend, info.device_type, info.driver, info.driver_info
    );
    let (device, queue) = block_on(adapter.request_device(&egui_wgpu::wgpu::DeviceDescriptor {
        label: Some("view3d bench"),
        required_limits: adapter.limits(),
        ..Default::default()
    }))
    .map_err(|e| e.to_string())?;
    let mut r = gpu::ViewRenderer::new(&device, egui_wgpu::wgpu::TextureFormat::Rgba8Unorm)?;
    let t = Instant::now();
    r.upload(&device, 1, &b)?;
    queue.submit([]);
    device
        .poll(egui_wgpu::wgpu::PollType::wait_indefinitely())
        .map_err(|e| e.to_string())?;
    println!("gpu:    upload:                  {:8.1} ms", ms(t));

    println!(
        "ui:     levels of detail:        {}",
        b.lods
            .iter()
            .map(|l| format!("{} segments within {:.3} mm", l.count / 2, l.tolerance))
            .collect::<Vec<_>>()
            .join(", ")
    );
    for (size, detail) in [
        ([1280u32, 800u32], false),
        ([1280, 800], true),
        ([1920, 1080], false),
        ([1920, 1080], true),
    ] {
        let aspect = f64::from(size[0]) / f64::from(size[1]);
        let mut camera = Camera::default();
        camera.fit(&b.bounds, aspect);
        let mut times = Vec::new();
        for frame in 0..23 {
            camera.orbit(3.0, 0.0);
            let (_, _, d) = camera.basis();
            let u = gpu::Uniforms {
                view_proj: camera.view_proj(aspect, b.origin),
                eye: d.map(|x| x as f32),
                palette: buffers::palette(),
                part_color: buffers::PART_COLOR,
                background: buffers::BACKGROUND,
                visible: buffers::visible_mask(&[], true, true),
                show_mesh: true,
                focus: buffers::OpFocus::default(),
                dashed: buffers::dashed_mask(),
                dash_px: buffers::DASH_PERIOD,
                // The first operation selected (M2g.6): its toolpath tinted, as in the app.
                highlight: gpu::Highlight {
                    accent: [0.4, 0.6, 0.9],
                    op: 1,
                    ..Default::default()
                },
                // As the view picks it at fit-to-part, or the full detail.
                lod: if detail {
                    None
                } else {
                    b.pick_lod(2.0 * camera.half_height / f64::from(size[1]))
                },
                draw: None,
            };
            let t = Instant::now();
            let mut encoder = device.create_command_encoder(&Default::default());
            r.render(&device, &queue, &mut encoder, size, &u)?;
            queue.submit([encoder.finish()]);
            device
                .poll(egui_wgpu::wgpu::PollType::wait_indefinitely())
                .map_err(|e| e.to_string())?;
            // The first frames create the target and warm the driver up.
            if frame >= 3 {
                times.push(ms(t));
            }
        }
        times.sort_by(f64::total_cmp);
        let mean = times.iter().sum::<f64>() / times.len().max(1) as f64;
        let median = times.get(times.len() / 2).copied().unwrap_or(f64::NAN);
        let level = if detail {
            "full detail".to_owned()
        } else {
            match b.pick_lod(2.0 * camera.half_height / f64::from(size[1])) {
                Some(l) => format!("level {l}"),
                None => "full detail (no level fits)".to_owned(),
            }
        };
        println!(
            "gpu:    frame {}x{} {level}: mean {:.1} ms, median {:.1} ms, worst {:.1} ms ({:.1} fps from the mean)",
            size[0],
            size[1],
            mean,
            median,
            times.last().copied().unwrap_or(f64::NAN),
            1000.0 / mean
        );
    }
    egui_frames(&device, &queue, &value)
}

/// The view as the app draws it: a `View3d` in egui, through egui_wgpu's renderer and the
/// paint callback, into a 1280 × 800 texture that is read back and checked.
fn egui_frames(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    value: &serde_json::Value,
) -> Result<(), String> {
    let (w, h) = (1280u32, 800u32);
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut view = View3d::new();
    view.set_gpu(true);
    let t = Instant::now();
    view.load(Ok(serde_json::json!({ "value": value, "diagnostics": [] })));
    println!("ui:     View3d::load:            {:8.1} ms", ms(t));
    let ctx = egui::Context::default();
    let mut renderer = egui_wgpu::Renderer::new(device, format, Default::default());
    renderer
        .callback_resources
        .insert(gpu::ViewRenderer::new(device, format)?);
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bench frame"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let target_view = target.create_view(&Default::default());
    let screen = egui_wgpu::ScreenDescriptor {
        size_in_pixels: [w, h],
        pixels_per_point: 1.0,
    };
    let mut times = Vec::new();
    for frame in 0..13 {
        let t = Instant::now();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(w as f32, h as f32),
            )),
            ..Default::default()
        };
        let out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                view.ui(ui);
            });
        });
        for (id, deltas) in &out.textures_delta.set {
            for delta in deltas {
                renderer.update_texture(device, queue, *id, delta);
            }
        }
        let jobs = ctx.tessellate(out.shapes, out.pixels_per_point);
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut buffers = renderer.update_buffers(device, queue, &mut encoder, &jobs, &screen);
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("bench egui"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            renderer.render(&mut pass, &jobs, &screen);
        }
        buffers.push(encoder.finish());
        queue.submit(buffers);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| e.to_string())?;
        if frame >= 3 {
            times.push(ms(t));
        }
    }
    let mean = times.iter().sum::<f64>() / times.len().max(1) as f64;
    println!(
        "egui:   whole frame {w}x{h} with the view: mean {mean:.1} ms ({:.1} fps)",
        1000.0 / mean
    );

    // Read the last frame back and count the pixels in each move class's colour.
    let row = (w * 4).div_ceil(256) * 256;
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("bench readback"),
        size: u64::from(row * h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    readback.map_async(wgpu::MapMode::Read, .., |_| {});
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| e.to_string())?;
    let data = readback
        .get_mapped_range(..)
        .map_err(|e| e.to_string())?
        .to_vec();
    let palette = buffers::palette();
    let mut found = Vec::new();
    for c in pathcraft_engine::preview::MoveClass::ALL {
        let want = palette[usize::from(c.id())].map(|x| (x * 255.0).round() as i32);
        let n = data
            .chunks(row as usize)
            .flat_map(|r| r.get(..(w * 4) as usize).unwrap_or(&[]).chunks(4))
            .filter(|p| (0..3).all(|k| (i32::from(p[k]) - want[k]).abs() <= 2))
            .count();
        if n > 0 {
            found.push(format!("{} {n}", c.name()));
        }
    }
    println!("egui:   pixels per class colour: {}", found.join(", "));
    if !found.iter().any(|f| f.starts_with("cut ")) {
        return Err("the frame shows no cut moves: the view did not draw".into());
    }
    Ok(())
}
