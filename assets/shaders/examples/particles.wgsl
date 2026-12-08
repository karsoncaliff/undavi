// Particles (an effect, for the background): soft specks of light drifting up
// through the picture, in three layers for depth. They twinkle, and light up on the
// beat.
//
// An effect changes what's already there: `image(uv)` is the background so far, and
// what this returns takes its place (see docs/shaders.md). `t` is the background
// clock, so the particles rest when the music does.
//
// @for background
// @setting amount: int(5, 100, 5) = 40 "Amount" "%"
// @setting size: float(1, 8, 0.5) = 3 "Size" "px"
// @setting speed: int(0, 200, 5) = 60 "Speed" "%"
// @setting color: choice("Accent", "Cover", "White") = "Accent" "Color"
// @setting on_beat: toggle = true "Light up on the beat"

// Two numbers 0..1 for a grid cell (Dave Hoskins' "hash without sine").
fn particle_hash(p: vec2<f32>) -> vec2<f32> {
    var q = fract(vec3<f32>(p.xyx) * vec3<f32>(0.1031, 0.1030, 0.0973));
    q = q + dot(q, q.yzx + 33.33);
    return fract((q.xx + q.yz) * q.zy);
}

fn particle_color(seed: f32) -> vec3<f32> {
    if (settings.color == COLOR_COVER) {
        return palette(i32(seed * 4.0) % 4);
    }
    if (settings.color == COLOR_WHITE) {
        return vec3<f32>(1.0);
    }
    return accent();
}

fn effect(uv: vec2<f32>, t: f32) -> vec4<f32> {
    let p = uv * resolution();
    let speed = f32(settings.speed) / 100.0;
    let amount = f32(settings.amount) / 100.0;
    var light = vec3<f32>(0.0);
    for (var layer = 0; layer < 3; layer = layer + 1) {
        // Farther layers: smaller, dimmer, slower, and more of them.
        let depth = 1.0 + 0.7 * f32(layer);
        let cell = 110.0 / depth;
        let rise = vec2<f32>(0.0, 22.0 * speed * t / depth);
        let q = (p + rise) / cell + vec2<f32>(19.7 * f32(layer));
        let home = floor(q);
        for (var dy = -1; dy <= 1; dy = dy + 1) {
            for (var dx = -1; dx <= 1; dx = dx + 1) {
                let c = home + vec2<f32>(f32(dx), f32(dy));
                let h = particle_hash(c);
                if (h.x > amount) {
                    continue;
                }
                // Somewhere in its cell, swaying from side to side.
                let sway = 0.25 * sin(0.6 * t + TAU * h.y);
                let center = c + vec2<f32>(0.5 + 0.4 * (h.y - 0.5) + sway, 0.5 + 0.4 * (fract(7.3 * h.x) - 0.5));
                let d = length((q - center) * cell);
                let r = settings.size / depth;
                let core = 1.0 - smoothstep(0.5 * r, r, d);
                let glow = 0.35 * exp(-d / (2.5 * r));
                let twinkle = 0.65 + 0.35 * sin(t * (1.0 + 2.0 * h.y) + TAU * h.x);
                light = light + particle_color(h.y) * (core + glow) * twinkle / depth;
            }
        }
    }
    var lift = 0.6;
    if (settings.on_beat != 0) {
        lift = lift + 1.2 * beat();
    }
    return vec4<f32>(image(uv).rgb + light * lift, 1.0);
}
