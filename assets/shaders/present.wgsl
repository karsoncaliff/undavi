// After shader effects: their result onto the window. The colors are premultiplied
// by their alpha (a visualizer is see-through where nothing's drawn), and converted
// to linear for an sRGB target.

struct Present {
    // 1 when the target is sRGB, unused ×3.
    flags: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: Present;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) i: u32) -> VOut {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var out: VOut;
    out.pos = vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
    out.uv = vec2<f32>(uv.x, 1.0 - uv.y);
    return out;
}

@fragment
fn fs(in: VOut) -> @location(0) vec4<f32> {
    let c = textureSampleLevel(src, samp, in.uv, 0.0);
    if (u.flags.x < 0.5 || c.a <= 0.0) {
        return c;
    }
    let rgb = c.rgb / c.a;
    let lin = select(pow((rgb + 0.055) / 1.055, vec3<f32>(2.4)), rgb / 12.92, rgb <= vec3<f32>(0.04045));
    return vec4<f32>(lin * c.a, c.a);
}
