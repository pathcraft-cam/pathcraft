//! The 3D view on the GPU (feature `wgpu`): an egui_wgpu paint callback that renders the scene
//! into an offscreen colour and depth target of the view's size, then copies it into egui's
//! render pass. The offscreen target gives the view its own depth buffer, so the app needs none
//! from eframe. The same [`ViewRenderer`] renders without egui for the benchmark
//! (`examples/view3d_bench.rs`). Simulation playback (M2.6) adds the oracle's stock as a
//! height-field mesh, the path up to the current step and the tool, from
//! [`super::playback::PlaybackBuffers`] and [`super::playback::FieldFrame`]; a change of the
//! stock rewrites only the rows of the mesh it touched (`queue.write_buffer` at their offsets,
//! M2e.2).
//!
//! Source: the wgpu 30 API documentation (render pipelines, vertex buffers, `LineList` and
//! `TriangleList` primitives, depth testing) and egui_wgpu's `CallbackTrait` documentation.

use super::buffers::LINE_VERTEX_BYTES;
use super::buffers::MESH_VERTEX_BYTES;
use super::buffers::OpFocus;
use super::buffers::PALETTE_LEN;
use super::buffers::SceneBuffers;
use super::playback::FieldFrame;
use super::playback::PlaybackBuffers;
use super::playback::STOCK_VERTEX_BYTES;
use super::playback::TOOL_VERTICES;
use egui_wgpu::wgpu;
use egui_wgpu::wgpu::util::DeviceExt;
use std::sync::Arc;
use std::sync::Mutex;

/// The offscreen colour format; the colours in it are sRGB-encoded.
pub const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const UNIFORM_BYTES: usize =
    64 + 16 + 16 + PALETTE_LEN * 16 + 16 + 16 + 16 + 16 + 16 + 64 + super::buffers::OFF_WORDS * 4;

/// What the view shows selected and hovered (M2g.6): the selected part's body tinted with the
/// accent, the hovered part's lighter, both by their runs of mesh vertices
/// ([`SceneBuffers::solid_range`], `[0, 0]` for none); and the selected operation's toolpath
/// tinted, by its slot (0: none).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Highlight {
    /// The accent, sRGB-encoded like the part's colour.
    pub accent: [f32; 3],
    pub selected: [u32; 2],
    pub hovered: [u32; 2],
    pub op: u32,
}

/// What one frame of the view draws with.
#[derive(Debug, Clone, PartialEq)]
pub struct Uniforms {
    pub view_proj: [[f32; 4]; 4],
    /// Unit vector towards the eye.
    pub eye: [f32; 3],
    pub palette: [[f32; 4]; PALETTE_LEN],
    pub part_color: [f32; 4],
    pub background: [f32; 4],
    /// Bit `n`: line class `n` is drawn.
    pub visible: u32,
    pub show_mesh: bool,
    /// The operation in focus, the others hidden (M2b.21), and those switched off (M2d.4).
    pub focus: OpFocus,
    /// Bit `n`: line class `n` is drawn dashed (rapids, M2b.21).
    pub dashed: u32,
    /// The dash period in pixels (`buffers::DASH_PERIOD` points at the screen's scale); 0
    /// draws no dashes.
    pub dash_px: f32,
    /// The selection and the hovered part (M2g.6).
    pub highlight: Highlight,
    /// The level of detail to draw (`SceneBuffers::pick_lod`); not part of the uniform block.
    pub lod: Option<usize>,
    /// The runs of the mesh and of the level's line indices to draw, without the parts hidden
    /// in the job tree (M2g.2, `SceneBuffers::draw_ranges`); `None` draws them whole. Not part
    /// of the uniform block.
    pub draw: Option<super::buffers::DrawRanges>,
}

impl Uniforms {
    /// The uniform block as `view3d.wgsl` declares it, without simulated stock, for a target
    /// of `size` pixels.
    pub fn bytes(&self, size: [u32; 2]) -> Vec<u8> {
        self.bytes_with_stock(None, size)
    }

    /// The uniform block with the simulated stock's top and bottom (relative z) when it is
    /// drawn, for a target of `size` pixels (the dashes are measured in them).
    pub fn bytes_with_stock(&self, stock: Option<[f32; 2]>, size: [u32; 2]) -> Vec<u8> {
        let mut out = Vec::with_capacity(UNIFORM_BYTES);
        let mut f = |v: f32| out.extend_from_slice(&v.to_le_bytes());
        for col in self.view_proj {
            col.into_iter().for_each(&mut f);
        }
        self.eye.into_iter().for_each(&mut f);
        f(0.0);
        self.part_color.into_iter().for_each(&mut f);
        for c in self.palette {
            c.into_iter().for_each(&mut f);
        }
        for v in [self.visible, u32::from(self.show_mesh), 0, 0] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        let [top, bottom] = stock.unwrap_or([0.0, 0.0]);
        for v in [top, bottom, if stock.is_some() { 1.0 } else { 0.0 }, 0.0] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        // 0: all shown; 2: the others hidden (the shader's 1, the others dimmed, is unused).
        let mode = if self.focus.slot == 0 { 0u32 } else { 2 };
        for v in [self.focus.slot, mode, self.dashed, 0] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        let dash = if self.dash_px.is_finite() && self.dash_px > 0.0 {
            self.dash_px
        } else {
            0.0
        };
        for v in [
            size[0] as f32,
            size[1] as f32,
            dash,
            super::buffers::DASH_ON,
        ] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        let [r, g, b, _] = self.background;
        for v in [r, g, b, super::failed::DIM] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        let h = &self.highlight;
        let [r, g, b] = h.accent;
        for v in [
            r,
            g,
            b,
            0.0,
            super::buffers::SELECTED_TINT,
            super::buffers::HOVERED_TINT,
            super::buffers::SELECTED_PATH_TINT,
            0.0,
        ] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in [
            h.selected[0],
            h.selected[1],
            h.hovered[0],
            h.hovered[1],
            h.op,
            0,
            0,
            0,
        ] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for w in self.focus.off {
            out.extend_from_slice(&w.to_le_bytes());
        }
        out
    }
}

/// What the playback draws in one frame.
#[derive(Debug, Clone)]
pub struct PlaybackFrame {
    /// Changes whenever the buffers do.
    pub generation: u64,
    pub buffers: Arc<PlaybackBuffers>,
    /// The stock's mesh (none for a failing program drawn outside its playback).
    pub field: Option<FieldFrame>,
    /// Path segments to draw (those run so far).
    pub path_segments: u32,
    /// Draw the simulated stock.
    pub show_field: bool,
    /// The tool's outline: line vertices, at most [`TOOL_VERTICES`].
    pub tool: Vec<u8>,
    /// Draw the path and the tool over the part and the stock (a program the oracle failed,
    /// M2b.13: a gouge lies inside the part).
    pub on_top: bool,
}

/// The playback's buffers on the GPU.
struct UploadedPlayback {
    generation: u64,
    path: Option<(wgpu::Buffer, wgpu::Buffer)>,
}

/// The stock's mesh on the GPU: its vertex and index buffers, index count, and the layout and
/// version of [`FieldFrame`] they hold.
struct UploadedField {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    layout: u64,
    version: u64,
    stock_z: [f32; 2],
}

/// The thread region's mesh on the GPU (M5.49): its vertex and index buffers, index count,
/// and the version of [`FieldFrame::region`] they hold.
struct UploadedRegion {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    version: u64,
}

/// A scene's buffers on the GPU.
struct Uploaded {
    generation: u64,
    mesh: Option<(wgpu::Buffer, u32)>,
    /// The line vertices, and the index lists: the full one, then each level of detail.
    lines: Option<(wgpu::Buffer, Vec<(wgpu::Buffer, u32)>)>,
}

/// The offscreen target of one size.
struct Target {
    size: [u32; 2],
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    blit: wgpu::BindGroup,
}

/// Pipelines, buffers and the offscreen target; lives in egui_wgpu's callback resources.
pub struct ViewRenderer {
    line: wgpu::RenderPipeline,
    line_on_top: wgpu::RenderPipeline,
    mesh: wgpu::RenderPipeline,
    stock: wgpu::RenderPipeline,
    blit: wgpu::RenderPipeline,
    blit_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniforms: wgpu::Buffer,
    bind: wgpu::BindGroup,
    scene: Option<Uploaded>,
    playback: Option<UploadedPlayback>,
    field: Option<UploadedField>,
    region: Option<UploadedRegion>,
    /// The tool's outline, rewritten each frame.
    tool: wgpu::Buffer,
    target: Option<Target>,
    max_buffer: u64,
    max_texture: u32,
}

fn vertex_layout(stride: usize, attrs: &[wgpu::VertexAttribute]) -> wgpu::VertexBufferLayout<'_> {
    wgpu::VertexBufferLayout {
        array_stride: stride as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: attrs,
    }
}

/// Polls a future once: wgpu-core resolves error scopes at once on native targets.
fn now<F: Future>(f: F) -> Option<F::Output> {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(f).poll(&mut cx) {
        std::task::Poll::Ready(v) => Some(v),
        std::task::Poll::Pending => None,
    }
}

/// Runs `f` with wgpu's validation and out-of-memory errors captured. Uncaptured, wgpu's
/// default handler panics; here a GPU problem becomes an error the view shows (rule 3).
fn guarded<T>(device: &wgpu::Device, f: impl FnOnce() -> T) -> Result<T, String> {
    let oom = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let out = f();
    let e1 = now(validation.pop()).flatten();
    let e2 = now(oom.pop()).flatten();
    match e1.or(e2) {
        Some(e) => Err(e.to_string()),
        None => Ok(out),
    }
}

impl ViewRenderer {
    /// Pipelines for a view that egui draws into a `target_format` pass without depth or
    /// multisampling (eframe's defaults, which the app keeps). A shader or pipeline the device
    /// rejects is an error.
    pub fn new(
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
    ) -> Result<ViewRenderer, String> {
        guarded(device, || ViewRenderer::create(device, target_format))
            .map_err(|e| format!("the 3D view's GPU pipelines: {e}"))
    }

    fn create(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> ViewRenderer {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("pathcraft view3d"),
            source: wgpu::ShaderSource::Wgsl(include_str!("view3d.wgsl").into()),
        });
        let blit_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("pathcraft view3d blit"),
            source: wgpu::ShaderSource::Wgsl(include_str!("blit.wgsl").into()),
        });
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("pathcraft view3d uniforms"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pathcraft view3d uniforms"),
            size: UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pathcraft view3d uniforms"),
            layout: &uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pathcraft view3d"),
            bind_group_layouts: &[Some(&uniform_layout)],
            immediate_size: 0,
        });
        let depth = |write: bool| {
            Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(write),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            })
        };
        let color = [Some(wgpu::ColorTargetState {
            format: COLOR_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let line_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Uint32];
        let mesh_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];
        let stock_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32];
        let pipeline = |label: &str,
                        vs: &str,
                        fs: &str,
                        buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
                        topology: wgpu::PrimitiveTopology,
                        depth_stencil: Option<wgpu::DepthStencilState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers,
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &color,
                }),
                primitive: wgpu::PrimitiveState {
                    topology,
                    ..Default::default()
                },
                depth_stencil,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let line = pipeline(
            "pathcraft view3d lines",
            "vs_line",
            "fs_line",
            &[Some(vertex_layout(LINE_VERTEX_BYTES, &line_attrs))],
            wgpu::PrimitiveTopology::LineList,
            depth(true),
        );
        // A failing program's path and tool over everything (M2b.13): a gouge lies inside the
        // part, which would hide it.
        let line_on_top = pipeline(
            "pathcraft view3d lines on top",
            "vs_line",
            "fs_line",
            &[Some(vertex_layout(LINE_VERTEX_BYTES, &line_attrs))],
            wgpu::PrimitiveTopology::LineList,
            depth(false).map(|d| wgpu::DepthStencilState {
                depth_compare: Some(wgpu::CompareFunction::Always),
                ..d
            }),
        );
        let mesh = pipeline(
            "pathcraft view3d mesh",
            "vs_mesh",
            "fs_mesh",
            &[Some(vertex_layout(MESH_VERTEX_BYTES, &mesh_attrs))],
            wgpu::PrimitiveTopology::TriangleList,
            depth(true),
        );
        let stock = pipeline(
            "pathcraft view3d stock",
            "vs_stock",
            "fs_stock",
            &[Some(vertex_layout(STOCK_VERTEX_BYTES, &stock_attrs))],
            wgpu::PrimitiveTopology::TriangleList,
            depth(true),
        );
        let tool = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pathcraft view3d tool"),
            size: (TOOL_VERTICES * LINE_VERTEX_BYTES) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let blit_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("pathcraft view3d blit"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let blit_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pathcraft view3d blit"),
            bind_group_layouts: &[Some(&blit_layout)],
            immediate_size: 0,
        });
        let blit = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("pathcraft view3d blit"),
            layout: Some(&blit_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &blit_shader,
                entry_point: Some("vs_blit"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &blit_shader,
                entry_point: Some(if target_format.is_srgb() {
                    "fs_blit_srgb"
                } else {
                    "fs_blit"
                }),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("pathcraft view3d blit"),
            ..Default::default()
        });
        let limits = device.limits();
        ViewRenderer {
            line,
            line_on_top,
            mesh,
            stock,
            blit,
            blit_layout,
            sampler,
            uniforms,
            bind,
            scene: None,
            playback: None,
            field: None,
            region: None,
            tool,
            target: None,
            max_buffer: limits.max_buffer_size,
            max_texture: limits.max_texture_dimension_2d,
        }
    }

    /// Uploads `b` unless generation `generation` is already on the GPU. A buffer larger than
    /// the device allows is an error; nothing is drawn then.
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        generation: u64,
        b: &SceneBuffers,
    ) -> Result<(), String> {
        if self
            .scene
            .as_ref()
            .is_some_and(|s| s.generation == generation)
        {
            return Ok(());
        }
        self.scene = None;
        for (what, len) in [
            ("mesh", b.mesh.len()),
            ("line", b.lines.len()),
            ("index", b.line_indices.len()),
        ] {
            if len as u64 > self.max_buffer {
                return Err(format!(
                    "the {what} buffer needs {len} bytes; this GPU allows {}",
                    self.max_buffer
                ));
            }
        }
        let init = |label: &str, contents: &[u8], usage: wgpu::BufferUsages| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        let created = guarded(device, || {
            let mesh = (b.mesh_vertices > 0).then(|| {
                (
                    init("pathcraft view3d mesh", &b.mesh, wgpu::BufferUsages::VERTEX),
                    b.mesh_vertices,
                )
            });
            let lines = (b.line_index_count > 0).then(|| {
                let index = |i: &[u8], n: u32| {
                    (
                        init(
                            "pathcraft view3d line indices",
                            i,
                            wgpu::BufferUsages::INDEX,
                        ),
                        n,
                    )
                };
                let mut lists = vec![index(&b.line_indices, b.line_index_count)];
                lists.extend(b.lods.iter().map(|l| index(&l.indices, l.count)));
                (
                    init(
                        "pathcraft view3d lines",
                        &b.lines,
                        wgpu::BufferUsages::VERTEX,
                    ),
                    lists,
                )
            });
            (mesh, lines)
        });
        let (mesh, lines) = created.map_err(|e| format!("uploading the scene: {e}"))?;
        self.scene = Some(Uploaded {
            generation,
            mesh,
            lines,
        });
        Ok(())
    }

    /// Uploads the playback's path unless its generation is already on the GPU, and brings the
    /// stock's mesh up to the frame's version: the rows changed since the version on the GPU
    /// (`queue.write_buffer` at their offsets), or the whole mesh when its layout changed or the
    /// changes do not reach back to it.
    pub fn upload_playback(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &PlaybackFrame,
    ) -> Result<(), String> {
        self.upload_path(device, frame.generation, &frame.buffers)?;
        match &frame.field {
            Some(f) => {
                self.upload_field(device, queue, f)?;
                self.upload_region(device, f)
            }
            None => {
                self.field = None;
                self.region = None;
                Ok(())
            }
        }
    }

    /// Uploads the thread region's mesh of `f` whole unless its version is on the GPU.
    fn upload_region(&mut self, device: &wgpu::Device, f: &FieldFrame) -> Result<(), String> {
        let Some((r, version)) = &f.region else {
            self.region = None;
            return Ok(());
        };
        if self.region.as_ref().is_some_and(|u| u.version == *version) {
            return Ok(());
        }
        self.region = None;
        for (what, len) in [
            ("thread region", r.vertices.len()),
            ("thread region index", r.indices.len()),
        ] {
            if len as u64 > self.max_buffer {
                return Err(format!(
                    "the {what} buffer needs {len} bytes; this GPU allows {}",
                    self.max_buffer
                ));
            }
        }
        if r.index_count == 0 {
            return Ok(());
        }
        let created = guarded(device, || UploadedRegion {
            vertices: init(
                device,
                "pathcraft playback thread region",
                &r.vertices,
                wgpu::BufferUsages::VERTEX,
            ),
            indices: init(
                device,
                "pathcraft playback thread region indices",
                &r.indices,
                wgpu::BufferUsages::INDEX,
            ),
            count: r.index_count,
            version: *version,
        });
        self.region = Some(created.map_err(|e| format!("uploading the thread region: {e}"))?);
        Ok(())
    }

    fn upload_path(
        &mut self,
        device: &wgpu::Device,
        generation: u64,
        b: &PlaybackBuffers,
    ) -> Result<(), String> {
        if self
            .playback
            .as_ref()
            .is_some_and(|p| p.generation == generation)
        {
            return Ok(());
        }
        self.playback = None;
        for (what, len) in [("path", b.path.len()), ("path index", b.path_indices.len())] {
            if len as u64 > self.max_buffer {
                return Err(format!(
                    "the {what} buffer needs {len} bytes; this GPU allows {}",
                    self.max_buffer
                ));
            }
        }
        let created = guarded(device, || {
            (b.path_vertices > 1).then(|| {
                (
                    init(
                        device,
                        "pathcraft playback path",
                        &b.path,
                        wgpu::BufferUsages::VERTEX,
                    ),
                    init(
                        device,
                        "pathcraft playback path indices",
                        &b.path_indices,
                        wgpu::BufferUsages::INDEX,
                    ),
                )
            })
        });
        let path = created.map_err(|e| format!("uploading the playback: {e}"))?;
        self.playback = Some(UploadedPlayback { generation, path });
        Ok(())
    }

    fn upload_field(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        f: &FieldFrame,
    ) -> Result<(), String> {
        let m = &f.mesh;
        if let Some(up) = self.field.as_mut().filter(|u| u.layout == f.layout)
            && let Some(rows) = f.rows_since(up.version)
        {
            if !rows.is_empty() {
                let written = guarded(device, || {
                    if let Some((at, bytes)) = m.vertex_rows(&rows)
                        && !bytes.is_empty()
                    {
                        queue.write_buffer(&up.vertices, at as u64, bytes);
                    }
                    if let Some((at, bytes)) = m.square_rows(&rows)
                        && !bytes.is_empty()
                    {
                        queue.write_buffer(&up.indices, at as u64, bytes);
                    }
                });
                written.map_err(|e| format!("updating the stock: {e}"))?;
            }
            up.version = f.version;
            return Ok(());
        }
        self.field = None;
        for (what, len) in [
            ("stock", m.vertices.len()),
            ("stock index", m.indices.len()),
        ] {
            if len as u64 > self.max_buffer {
                return Err(format!(
                    "the {what} buffer needs {len} bytes; this GPU allows {}",
                    self.max_buffer
                ));
            }
        }
        if m.index_count == 0 {
            return Ok(());
        }
        // COPY_DST: later versions rewrite rows of them in place.
        let usage = |u: wgpu::BufferUsages| u | wgpu::BufferUsages::COPY_DST;
        let created = guarded(device, || UploadedField {
            vertices: init(
                device,
                "pathcraft playback stock",
                &m.vertices,
                usage(wgpu::BufferUsages::VERTEX),
            ),
            indices: init(
                device,
                "pathcraft playback stock indices",
                &m.indices,
                usage(wgpu::BufferUsages::INDEX),
            ),
            count: m.index_count,
            layout: f.layout,
            version: f.version,
            stock_z: m.stock_z,
        });
        self.field = Some(created.map_err(|e| format!("uploading the stock: {e}"))?);
        Ok(())
    }

    /// Records the scene into the offscreen target of `size` pixels (resized as needed, at most
    /// the device's texture limit). Errors the device reports are returned, not raised.
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        size: [u32; 2],
        u: &Uniforms,
    ) -> Result<(), String> {
        self.render_with(device, queue, encoder, size, u, None)
    }

    /// [`ViewRenderer::render`] with the playback, uploaded by
    /// [`ViewRenderer::upload_playback`].
    pub fn render_with(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        size: [u32; 2],
        u: &Uniforms,
        playback: Option<&PlaybackFrame>,
    ) -> Result<(), String> {
        guarded(device, || {
            self.record(device, queue, encoder, size, u, playback)
        })
        .map_err(|e| format!("drawing the 3D view: {e}"))
    }

    fn record(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        size: [u32; 2],
        u: &Uniforms,
        playback: Option<&PlaybackFrame>,
    ) {
        let size = size.map(|s| s.clamp(1, self.max_texture.max(1)));
        if self.target.as_ref().is_none_or(|t| t.size != size) {
            self.target = Some(self.make_target(device, size));
        }
        let stock_z = playback
            .filter(|p| p.show_field && p.field.is_some())
            .and(self.field.as_ref())
            .map(|f| f.stock_z);
        queue.write_buffer(&self.uniforms, 0, &u.bytes_with_stock(stock_z, size));
        let tool_vertices = playback.map_or(0, |p| {
            let n = p.tool.len().min(TOOL_VERTICES * LINE_VERTEX_BYTES);
            if let Some(bytes) = p.tool.get(..n)
                && n > 0
            {
                queue.write_buffer(&self.tool, 0, bytes);
            }
            (n / LINE_VERTEX_BYTES) as u32
        });
        let Some(target) = &self.target else {
            return;
        };
        let bg = u.background.map(f64::from);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("pathcraft view3d"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: bg[0],
                        g: bg[1],
                        b: bg[2],
                        a: bg[3],
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &target.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let Some(scene) = &self.scene else {
            return;
        };
        pass.set_bind_group(0, &self.bind, &[]);
        if let Some((vb, n)) = &scene.mesh {
            pass.set_pipeline(&self.mesh);
            pass.set_vertex_buffer(0, vb.slice(..));
            match &u.draw {
                None => pass.draw(0..*n, 0..1),
                Some(d) => {
                    for r in d.mesh.iter().filter(|r| r.end <= *n) {
                        pass.draw(r.clone(), 0..1);
                    }
                    // The dimmed parts (M2l.17): instance 1, which the shader dims.
                    for r in d.dim_mesh.iter().filter(|r| r.end <= *n) {
                        pass.draw(r.clone(), 1..2);
                    }
                }
            }
        }
        let list = u.lod.map_or(0, |l| l + 1);
        if let Some((vb, Some((ib, n)))) = scene.lines.as_ref().map(|(vb, l)| (vb, l.get(list))) {
            pass.set_pipeline(&self.line);
            pass.set_vertex_buffer(0, vb.slice(..));
            pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
            match &u.draw {
                None => pass.draw_indexed(0..*n, 0, 0..1),
                Some(d) => {
                    for r in d.lines.iter().filter(|r| r.end <= *n) {
                        pass.draw_indexed(r.clone(), 0, 0..1);
                    }
                    for r in d.dim_lines.iter().filter(|r| r.end <= *n) {
                        pass.draw_indexed(r.clone(), 0, 1..2);
                    }
                }
            }
        }
        let (Some(frame), Some(up)) = (playback, &self.playback) else {
            return;
        };
        if frame.show_field
            && frame.field.is_some()
            && let Some(f) = &self.field
        {
            pass.set_pipeline(&self.stock);
            pass.set_vertex_buffer(0, f.vertices.slice(..));
            pass.set_index_buffer(f.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..f.count, 0, 0..1);
            // The thread region's columns, where the field leaves its cells out.
            if let Some(r) = &self.region {
                pass.set_vertex_buffer(0, r.vertices.slice(..));
                pass.set_index_buffer(r.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..r.count, 0, 0..1);
            }
        }
        pass.set_pipeline(if frame.on_top {
            &self.line_on_top
        } else {
            &self.line
        });
        if let Some((vb, ib)) = &up.path {
            let n = frame
                .path_segments
                .min(frame.buffers.path_vertices.saturating_sub(1))
                .saturating_mul(2);
            pass.set_vertex_buffer(0, vb.slice(..));
            pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..n, 0, 0..1);
        }
        if tool_vertices > 0 {
            pass.set_vertex_buffer(0, self.tool.slice(..));
            pass.draw(0..tool_vertices, 0..1);
        }
    }

    fn make_target(&self, device: &wgpu::Device, size: [u32; 2]) -> Target {
        let tex = |label: &str, format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let color = tex(
            "pathcraft view3d colour",
            COLOR_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
        );
        let depth = tex(
            "pathcraft view3d depth",
            DEPTH_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let blit = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pathcraft view3d blit"),
            layout: &self.blit_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&color),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        Target {
            size,
            color,
            depth,
            blit,
        }
    }

    /// The offscreen colour target, once a frame has been rendered (for the benchmark).
    pub fn color_target(&self) -> Option<&wgpu::TextureView> {
        self.target.as_ref().map(|t| &t.color)
    }

    /// Copies the offscreen target into the pass, over the viewport egui set for the callback.
    pub fn blit(&self, pass: &mut wgpu::RenderPass<'static>) {
        if let Some(t) = &self.target {
            pass.set_pipeline(&self.blit);
            pass.set_bind_group(0, &t.blit, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

/// Problems the GPU side found, for the view to show (it cannot return them otherwise).
#[derive(Debug, Default)]
pub struct GpuStatus {
    pub error: Option<String>,
}

/// One frame of the view, as an egui paint callback.
pub struct ViewCallback {
    pub generation: u64,
    pub buffers: Arc<SceneBuffers>,
    pub uniforms: Uniforms,
    /// The view's size in points.
    pub size: [f32; 2],
    pub status: Arc<Mutex<GpuStatus>>,
    /// The simulation playback, when one is shown (M2.6).
    pub playback: Option<PlaybackFrame>,
}

impl ViewCallback {
    fn report(&self, error: Option<String>) {
        // A poisoned lock still holds the status; take it back rather than cascade (rule 3).
        let mut s = self.status.lock().unwrap_or_else(|p| p.into_inner());
        s.error = error;
    }
}

impl egui_wgpu::CallbackTrait for ViewCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(r) = resources.get_mut::<ViewRenderer>() else {
            self.report(Some("the 3D renderer is not installed".to_owned()));
            return Vec::new();
        };
        let ppp = screen.pixels_per_point;
        let px = self.size.map(|s| {
            let v = (s * ppp).round();
            if v.is_finite() && v >= 1.0 {
                v as u32
            } else {
                1
            }
        });
        let uploaded = r.upload(device, self.generation, &self.buffers);
        let playback = match &self.playback {
            Some(p) => r.upload_playback(device, queue, p),
            None => Ok(()),
        };
        let drawn = r.render_with(
            device,
            queue,
            encoder,
            px,
            &self.uniforms,
            self.playback.as_ref(),
        );
        self.report(uploaded.err().or(playback.err()).or(drawn.err()));
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &egui_wgpu::CallbackResources,
    ) {
        if let Some(r) = resources.get::<ViewRenderer>() {
            r.blit(pass);
        }
    }
}

/// Installs the renderer into eframe's wgpu renderer; the app calls it once at start. An error
/// leaves the view without a renderer, which it says.
pub fn install(state: &egui_wgpu::RenderState) -> Result<(), String> {
    let r = ViewRenderer::new(&state.device, state.target_format)?;
    state.renderer.write().callback_resources.insert(r);
    Ok(())
}

/// A buffer holding `contents`.
fn init(
    device: &wgpu::Device,
    label: &str,
    contents: &[u8],
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents,
        usage,
    })
}

#[cfg(test)]
mod tests {
    use egui_wgpu::wgpu::naga;

    /// Both shaders parse and validate (naga, as wgpu does at pipeline creation), so a shader
    /// mistake fails here and not on a user's GPU.
    #[test]
    fn the_shaders_validate() {
        for (name, src) in [
            ("view3d.wgsl", include_str!("view3d.wgsl")),
            ("blit.wgsl", include_str!("blit.wgsl")),
        ] {
            let module = naga::front::wgsl::parse_str(src)
                .unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(src)));
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::default(),
            )
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        }
    }

    #[test]
    fn the_uniform_block_has_the_size_the_shader_declares() {
        let u = super::Uniforms {
            view_proj: [[0.0; 4]; 4],
            eye: [0.0; 3],
            palette: [[0.0; 4]; super::PALETTE_LEN],
            part_color: [0.0; 4],
            background: [0.0; 4],
            visible: 0,
            show_mesh: true,
            focus: super::OpFocus {
                slot: 2,
                ..Default::default()
            },
            dashed: 1,
            dash_px: 18.0,
            highlight: super::Highlight {
                accent: [0.25, 0.5, 0.75],
                selected: [3, 9],
                hovered: [12, 15],
                op: 2,
            },
            lod: None,
            draw: None,
        };
        // mat4 + 2 × vec4 + 32 × vec4 (the palette, M2l.8) + vec4<u32> + vec4 (the simulated stock) + vec4<u32>
        // (the focus and the dashed classes) + vec4 (the target and the dashes) + vec4 (the
        // background and the dimming) + 2 × vec4 and 2 × vec4<u32> (the highlight, M2g.6) +
        // 8 × vec4<u32> (the operations switched off, M2d.4).
        assert_eq!(
            u.bytes([8, 6]).len(),
            64 + 32 + 512 + 16 + 16 + 16 + 16 + 16 + 64 + 128
        );
        assert_eq!(u.bytes([8, 6]).len(), super::UNIFORM_BYTES);
        let with = u.bytes_with_stock(Some([1.0, -2.0]), [640, 480]);
        assert_eq!(with.len(), super::UNIFORM_BYTES);
        let f32s = |at: usize| -> Vec<f32> {
            with[at..at + 16]
                .chunks(4)
                .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
                .collect()
        };
        let off = super::UNIFORM_BYTES - super::super::buffers::OFF_WORDS * 4;
        let highlight = off - 64;
        let stock = highlight - 64;
        // The accent and the tints' strengths, then the selected and the hovered part's
        // vertices and the selected operation's slot.
        assert_eq!(f32s(highlight)[..3], [0.25, 0.5, 0.75]);
        assert_eq!(
            f32s(highlight + 16),
            [
                super::super::buffers::SELECTED_TINT,
                super::super::buffers::HOVERED_TINT,
                super::super::buffers::SELECTED_PATH_TINT,
                0.0
            ]
        );
        let words: Vec<u32> = with[highlight + 32..highlight + 64]
            .chunks(4)
            .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        assert_eq!(words, [3, 9, 12, 15, 2, 0, 0, 0]);
        assert_eq!(f32s(stock), [1.0, -2.0, 1.0, 0.0]);
        let focus: Vec<u32> = with[stock + 16..stock + 32]
            .chunks(4)
            .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        // Slot 2 alone (mode 2), rapids (class 0) dashed.
        assert_eq!(focus, [2, 2, 1, 0]);
        assert_eq!(
            f32s(stock + 32),
            [640.0, 480.0, 18.0, super::super::buffers::DASH_ON]
        );
        assert_eq!(f32s(stock + 48)[3], super::super::failed::DIM);
        // No operation switched off.
        assert!(with[off..].iter().all(|b| *b == 0));
    }

    /// The operations switched off (M2d.4) are the block's last words, slot 1 in bit 0 of the
    /// first; the shader declares as many and tests the slots up to [`OFF_SLOTS`].
    #[test]
    fn the_switched_off_slots_end_the_uniform_block() {
        use super::super::buffers::OFF_SLOTS;
        use super::super::buffers::OFF_WORDS;
        let mut focus = super::OpFocus::default();
        assert!(focus.set_off(1));
        assert!(focus.set_off(34));
        assert!(focus.set_off(OFF_SLOTS as u32));
        assert!(!focus.set_off(0));
        assert!(!focus.set_off(OFF_SLOTS as u32 + 1));
        let u = super::Uniforms {
            view_proj: [[0.0; 4]; 4],
            eye: [0.0; 3],
            palette: [[0.0; 4]; super::PALETTE_LEN],
            part_color: [0.0; 4],
            background: [0.0; 4],
            visible: 0,
            show_mesh: true,
            focus,
            dashed: 0,
            dash_px: 0.0,
            highlight: super::Highlight::default(),
            lod: None,
            draw: None,
        };
        let bytes = u.bytes([8, 6]);
        let words: Vec<u32> = bytes[super::UNIFORM_BYTES - OFF_WORDS * 4..]
            .chunks(4)
            .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        assert_eq!(words.len(), OFF_WORDS);
        assert_eq!(words[0], 1);
        assert_eq!(words[1], 1 << 1);
        assert_eq!(words[OFF_WORDS - 1], 1 << 31);
        assert!(words[2..OFF_WORDS - 1].iter().all(|w| *w == 0));
        let src = include_str!("view3d.wgsl");
        assert!(src.contains(&format!("off: array<vec4<u32>, {}>", OFF_WORDS / 4)));
        assert!(src.contains(&format!("slot <= {OFF_SLOTS}u")));
    }
}
