// What an effect gets besides its place's prelude (visualizer.wgsl or scene.wgsl):
// what has been drawn there so far, to change (docs/shaders.md). The composer
// (src/shaders/mod.rs) puts that texture's binding, `undavi_image`, in front of
// this, then the file's `settings` struct and the hooks calling `effect`.
//
// The texture holds premultiplied colors in the visualizer (where it can be see-
// through) and opaque ones in the background.

// What's drawn at `uv` (0..1 across the area) so far: red, green, blue and alpha, all
// 0..1. In a background, alpha is always 1.
fn image(uv: vec2<f32>) -> vec4<f32> {
    let c = textureSampleLevel(undavi_image, undavi_samp, uv, 0.0);
    if (c.a <= 0.0) {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(c.rgb / c.a, c.a);
}

// The size of one of the image's pixels, in `uv`.
fn texel() -> vec2<f32> {
    return vec2<f32>(1.0) / vec2<f32>(textureDimensions(undavi_image));
}
