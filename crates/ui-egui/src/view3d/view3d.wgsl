// The 3D view's shaders (crates/ui-egui/src/view3d/gpu.rs): flat-shaded part meshes and
// palette-coloured lines into an offscreen target; blit.wgsl copies it into egui's pass.

struct Uniforms {
    view_proj: mat4x4<f32>,
    // Unit vector towards the eye (headlight), w unused.
    eye: vec4<f32>,
    part_color: vec4<f32>,
    palette: array<vec4<f32>, 16>,
    // x: bit n set = line class n is drawn; y: 1 = draw the meshes.
    flags: vec4<u32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

struct LineOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) cls: u32,
};

@vertex
fn vs_line(@location(0) p: vec3<f32>, @location(1) cls: u32) -> LineOut {
    var o: LineOut;
    o.pos = u.view_proj * vec4<f32>(p, 1.0);
    // Lines lying on a face win over it.
    o.pos.z = max(o.pos.z - 2e-4 * o.pos.w, 0.0);
    o.cls = cls;
    return o;
}

@fragment
fn fs_line(i: LineOut) -> @location(0) vec4<f32> {
    let c = i.cls & 15u;
    if ((u.flags.x >> c) & 1u) == 0u {
        discard;
    }
    return u.palette[c];
}

struct MeshOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) n: vec3<f32>,
};

@vertex
fn vs_mesh(@location(0) p: vec3<f32>, @location(1) n: vec3<f32>) -> MeshOut {
    var o: MeshOut;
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
    return vec4<f32>(u.part_color.rgb * shade, 1.0);
}
