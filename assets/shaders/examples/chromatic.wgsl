// Chromatic (an effect, for the visualizer or the background): splits the red and
// blue apart, outward from the middle, like a cheap lens. More on the beat.
//
// An effect changes what's already there: `image(uv)` is what's been drawn so far,
// and what this returns takes its place (see docs/shaders.md). This one only reads
// the image, so it works in either place.
//
// @setting amount: float(0, 10, 0.5) = 2 "Amount" "px"
// @setting on_beat: int(0, 300, 10) = 150 "On the beat" "%"
// @help How much more it splits on a hit.

fn effect(uv: vec2<f32>, t: f32) -> vec4<f32> {
    let px = settings.amount * (1.0 + f32(settings.on_beat) / 100.0 * beat());
    // Outward from the middle, in uv, `px` logical pixels at the edges.
    let away = (uv - vec2<f32>(0.5)) * 2.0 * px / resolution();
    let red = image(uv + away);
    let middle = image(uv);
    let blue = image(uv - away);
    // Each color as much as it covers (the visualizer is see-through around the bars).
    let a = max(middle.a, max(red.a, blue.a));
    if (a <= 0.0) {
        return vec4<f32>(0.0);
    }
    let rgb = vec3<f32>(red.r * red.a, middle.g * middle.a, blue.b * blue.a) / a;
    return vec4<f32>(rgb, a);
}
