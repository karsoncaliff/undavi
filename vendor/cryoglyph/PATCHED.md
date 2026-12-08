# cryoglyph 0.1.0, patched

A copy of [cryoglyph 0.1.0](https://crates.io/crates/cryoglyph) from crates.io (iced's
fork of glyphon, which draws iced's text), used through `[patch.crates-io]` in
Undavi's `Cargo.toml`. Its examples, benchmarks and their sample files are left out.

cryoglyph is under the MIT, Apache 2.0 or zlib license, at your choice
(`LICENSE-MIT`, `LICENSE-APACHE`, `LICENSE-ZLIB`), © Héctor Ramón Jiménez and the
glyphon contributors. The changed files stay under them.

## The changes

Most of it is in a file of its own, `src/glyph.rs`; `src/lib.rs`, `src/text_atlas.rs`,
`src/text_render.rs`, `src/cache.rs` and `src/shader.wgsl` use it.

1. **Placed exactly** (`TextArea::exact_position`). cosmic-text places a glyph to a
   quarter pixel across and a whole pixel up and down, so text that moves slowly steps
   instead of gliding (Undavi's drifting lyrics did). With it, a glyph is drawn into the
   atlas at the nearest quarter pixel both ways, without hinting (which would pull it
   back onto the pixel grid), and its quad is moved by what's left (an eighth of a
   pixel at most), sampled smoothly. The rasterizer (swash) measures its offset up, as
   in a font, so the key is made for the glyph's position turned upside down
   (`glyph::place_exactly`).

2. **Smooth sampling, and a clear border.** The atlas sampler is linear instead of
   nearest (the same on whole pixels, where it samples texel centers), and every glyph
   has a clear border a texel wide in the atlas (`glyph::PAD`), so a quad moved between
   pixels never picks up a neighbor. The vertex has the offset (`GlyphToRender::offset`,
   shader location 6).

3. **Blur** (`TextArea::blur`, px). Glyphs are blurred with a Gaussian (`glyph::image`),
   in half-pixel steps so each blurred glyph is kept and reused like any other: the
   atlas's key is cosmic-text's and the blur (`glyph::GlyphKey`).

Without `exact_position` and `blur`, text is drawn as before.

Undavi's patched `iced_wgpu` turns both on for text drawn on a canvas only (the
lyrics; the blur where the canvas asks for one), so the rest of the interface's text
stays hinted, on whole pixels, as crisp as before.

Drop this copy (and the `[patch.crates-io]` entry) if cosmic-text or cryoglyph come to
offer these.
