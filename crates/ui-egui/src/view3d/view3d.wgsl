// The 3D view's shaders (crates/ui-egui/src/view3d/gpu.rs): flat-shaded part meshes and
// palette-coloured lines into an offscreen target; blit.wgsl copies it into egui's pass.

struct Uniforms {
    view_proj: mat4x4<f32>,
    // Unit vector towards the eye (headlight), w unused.
    eye: vec4<f32>,
    part_color: vec4<f32>,
    palette: array<vec4<f32>, 32>,
    // x: bit n set = line class n is drawn; y: 1 = draw the meshes.
    flags: vec4<u32>,
    // The simulated stock (playback): x its top, y its bottom (relative z), z 1 = drawn.
    stock: vec4<f32>,
    // x: the operation slot in focus (0: none); y: 0 all shown, 2 the others hidden; z: bit n
    // set = line class n is drawn dashed.
    focus: vec4<u32>,
    // x, y: the target's size in pixels; z: the dash period in pixels (0: none); w: the part
    // of a period drawn.
    dash: vec4<f32>,
    // The view's background (rgb) and, in w, how much of its colour a dimmed part keeps
    // (M2l.17: the parts drawn as instance 1; the failing program is dimmed in its palette,
    // view3d/failed.rs).
    background: vec4<f32>,
    // The selection (M2g.6, gpu.rs `Highlight`): the accent (rgb), sRGB-encoded.
    accent: vec4<f32>,
    // How strongly the accent tints: x the selected part, y the hovered part, z the selected
    // operation's toolpath.
    tint: vec4<f32>,
    // x..y: the selected part's mesh vertices [x, y); z..w: the hovered part's.
    picked: vec4<u32>,
    // x: the selected operation's slot (0: none).
    chosen: vec4<u32>,
    // The operation slots switched off (M2d.4): bit n % 32 of word n / 32 for slot n + 1, four
    // words to a vector (buffers.rs, `OpFocus::off`).
    off: array<vec4<u32>, 8>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

// A line vertex's code: the class number in the low 5 bits, the operation's slot above them
// (buffers.rs, `line_code`). Flat values come from a segment's first vertex.
struct LineOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) cls: u32,
    // The segment's first vertex in clip space: dashes are measured from it, in pixels, so
    // they look the same at any zoom and along any direction.
    @location(1) @interpolate(flat) start: vec4<f32>,
    // 1: a part the setup does not use (M2l.17), dimmed towards the background.
    @location(2) @interpolate(flat) dim: u32,
};

// A colour dimmed towards the background as a dimmed part is (M2l.17).
fn dimmed(c: vec3<f32>) -> vec3<f32> {
    return mix(u.background.rgb, c, u.background.w);
}

@vertex
fn vs_line(
    @builtin(instance_index) inst: u32,
    @location(0) p: vec3<f32>,
    @location(1) cls: u32,
) -> LineOut {
    var o: LineOut;
    o.dim = inst;
    o.pos = u.view_proj * vec4<f32>(p, 1.0);
    o.start = o.pos;
    // Lines lying on a face win over it.
    o.pos.z = max(o.pos.z - 2e-4 * o.pos.w, 0.0);
    o.cls = cls;
    return o;
}

@fragment
fn fs_line(i: LineOut) -> @location(0) vec4<f32> {
    let c = i.cls & 31u;
    let slot = i.cls >> 5u;
    if ((u.flags.x >> c) & 1u) == 0u {
        discard;
    }
    // An operation switched off (buffers.rs, `shade`): hidden until it is calculated again.
    if slot != 0u && slot <= 1024u {
        let n = slot - 1u;
        let w = n / 32u;
        if ((u.off[w / 4u][w % 4u] >> (n % 32u)) & 1u) == 1u {
            discard;
        }
    }
    // One operation in focus (buffers.rs, `shade`): the others hidden; lines of no operation
    // (drawings, stock, the playback) stay as they are.
    if u.focus.x != 0u && slot != 0u && slot != u.focus.x {
        discard;
    }
    var colour = u.palette[c];
    // The selected operation's toolpath (M2g.6) is tinted with the accent; the others stay as
    // they are.
    if u.chosen.x != 0u && slot == u.chosen.x {
        colour = vec4<f32>(mix(colour.rgb, u.accent.rgb, u.tint.z), colour.a);
    }
    if i.dim == 1u {
        colour = vec4<f32>(dimmed(colour.rgb), colour.a);
    }
    if ((u.focus.z >> c) & 1u) == 1u && u.dash.z > 0.0 {
        let ndc = i.start.xy / i.start.w;
        let first = vec2<f32>((ndc.x * 0.5 + 0.5) * u.dash.x, (0.5 - ndc.y * 0.5) * u.dash.y);
        if fract(distance(i.pos.xy, first) / u.dash.z) > u.dash.w {
            discard;
        }
    }
    return colour;
}

struct MeshOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) n: vec3<f32>,
    // How strongly the accent tints the vertex's part (M2g.6): selected, hovered or not.
    @location(1) @interpolate(flat) tint: f32,
    // 1: a part the setup does not use (M2l.17), dimmed towards the background.
    @location(2) @interpolate(flat) dim: u32,
};

@vertex
fn vs_mesh(
    @builtin(vertex_index) vi: u32,
    @builtin(instance_index) inst: u32,
    @location(0) p: vec3<f32>,
    @location(1) n: vec3<f32>,
) -> MeshOut {
    var o: MeshOut;
    o.dim = inst;
    o.tint = 0.0;
    if vi >= u.picked.z && vi < u.picked.w {
        o.tint = u.tint.y;
    }
    // The selected part wins over the hovered one.
    if vi >= u.picked.x && vi < u.picked.y {
        o.tint = u.tint.x;
    }
    o.pos = u.view_proj * vec4<f32>(p, 1.0);
    if u.flags.y == 0u {
        // Outside the clip volume: nothing is drawn.
        o.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    o.n = n;
    return o;
}

@fragment
fn fs_mesh(i: MeshOut) -> @location(0) vec4<f32> {
    // Two-sided Lambert with the light at the eye, plus ambient.
    let shade = 0.30 + 0.70 * abs(dot(normalize(i.n), u.eye.xyz));
    let base = mix(u.part_color.rgb, u.accent.rgb, i.tint);
    if i.dim == 1u {
        return vec4<f32>(dimmed(base * shade), 1.0);
    }
    return vec4<f32>(base * shade, 1.0);
}

// The oracle's stock as a height field (playback): uncut stock sand-coloured, cut stock blue
// from the bottom (dark) to the top (light), as sim.render_png draws it. `cut` is 1 at
// vertices of cut cells.
struct StockOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) n: vec3<f32>,
    @location(1) z: f32,
    @location(2) cut: f32,
};

@vertex
fn vs_stock(
    @location(0) p: vec3<f32>,
    @location(1) n: vec3<f32>,
    @location(2) cut: f32,
) -> StockOut {
    var o: StockOut;
    o.pos = u.view_proj * vec4<f32>(p, 1.0);
    // Where the stock lies on the part's surface, the part wins.
    o.pos.z = min(o.pos.z + 2e-4 * o.pos.w, o.pos.w);
    if u.stock.z == 0.0 {
        o.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    o.n = n;
    o.z = p.z;
    o.cut = cut;
    return o;
}

@fragment
fn fs_stock(i: StockOut) -> @location(0) vec4<f32> {
    let top = u.stock.x;
    let bottom = u.stock.y;
    var base = vec3<f32>(0.839, 0.769, 0.627);
    if i.cut > 0.5 {
        let t = clamp((i.z - bottom) / max(top - bottom, 1e-6), 0.0, 1.0);
        base = mix(vec3<f32>(0.235, 0.392, 0.647), vec3<f32>(0.686, 0.804, 0.922), t);
    }
    let shade = 0.30 + 0.70 * abs(dot(normalize(i.n), u.eye.xyz));
    return vec4<f32>(base * shade, 1.0);
}
