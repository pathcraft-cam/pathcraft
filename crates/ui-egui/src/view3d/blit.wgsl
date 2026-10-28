// The copy of the 3D view's offscreen target into egui's render pass (gpu.rs).

struct BlitOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@group(0) @binding(0) var blit_tex: texture_2d<f32>;
@group(0) @binding(1) var blit_sampler: sampler;

// One triangle covering the viewport egui set for the callback.
@vertex
fn vs_blit(@builtin(vertex_index) i: u32) -> BlitOut {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    var o: BlitOut;
    o.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    o.uv = vec2<f32>(x, y);
    return o;
}

@fragment
fn fs_blit(i: BlitOut) -> @location(0) vec4<f32> {
    return textureSample(blit_tex, blit_sampler, i.uv);
}

// For an sRGB target: the offscreen colours are already sRGB-encoded, so decode them first.
@fragment
fn fs_blit_srgb(i: BlitOut) -> @location(0) vec4<f32> {
    let c = textureSample(blit_tex, blit_sampler, i.uv);
    return vec4<f32>(pow(c.rgb, vec3<f32>(2.2)), c.a);
}
