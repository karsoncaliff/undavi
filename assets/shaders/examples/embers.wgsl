// Embers (an effect, for the visualizer): sparks rising from the bars, more of them
// where it's loud, in the bars' colors.
//
// An effect changes what's already there: `image(uv)` is the visualizer so far, and
// what this returns takes its place (see docs/shaders.md). It can use what the
// visualizer has (`spectrum`, `bar_color`, …), but only draw inside its area.
//
// @for visualizer
// @setting amount: int(10, 100, 5) = 60 "Amount" "%"
// @setting height: int(10, 100, 5) = 50 "Height" "%"
// @help How far up they go.
// @setting size: float(1, 6, 0.5) = 3 "Size" "px"
// @setting rise_from: choice("Middle", "Bottom") = "Middle" "Bars grow from"
// @help Where the bars start, so the sparks leave from their tops.

fn ember_hash(p: vec2<f32>) -> vec2<f32> {
    var q = fract(vec3<f32>(p.xyx) * vec3<f32>(0.1031, 0.1030, 0.0973));
    q = q + dot(q, q.yzx + 33.33);
    return fract((q.xx + q.yz) * q.zy);
}

fn effect(uv: vec2<f32>, t: f32) -> vec4<f32> {
    let size = resolution();
    let p = uv * size;
    let cell = 22.0;
    // Columns of cells, each with a spark that rises, then starts over.
    let q = p / cell;
    var sparks = vec4<f32>(0.0);
    for (var dx = -1; dx <= 1; dx = dx + 1) {
        let column = floor(q.x) + f32(dx);
        let h = ember_hash(vec2<f32>(column, 3.1));
        let x = (column + 0.5 + 0.35 * (h.y - 0.5)) / (size.x / cell);
        let loud = spectrum(clamp(x, 0.0, 1.0));
        if (h.x * 1.2 > loud * f32(settings.amount) / 100.0 + 0.05) {
            continue;
        }
        // Where it is in its climb (0 at the bar's top, 1 at its highest).
        let life = fract(0.35 * t * (0.6 + 0.8 * h.y) + h.x);
        var start = (1.0 - loud) * size.y;
        if (settings.rise_from == RISE_FROM_MIDDLE) {
            start = 0.5 * start;
        }
        let top = f32(settings.height) / 100.0 * size.y;
        let center = vec2<f32>(x * size.x + 6.0 * sin(5.0 * life + TAU * h.y), start - life * top);
        let d = length(p - center);
        let r = settings.size * (1.0 - 0.6 * life);
        let a = (1.0 - smoothstep(0.5 * r, r + 0.5, d)) * (1.0 - life);
        sparks = over(sparks, vec4<f32>(bar_color(x), a));
    }
    return over(image(uv), sparks);
}
