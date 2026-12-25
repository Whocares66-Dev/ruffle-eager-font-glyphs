# ruffle-eager-font-glyphs

Minimal repro showing that `ruffle_core`'s `Font::from_font2_tag` (for `code < 128`) and `Font::from_font1_tag` eagerly tessellate and upload GPU buffers for every ASCII / DefineFont1 glyph on load even when zero text is rendered, while non-ASCII glyphs (`code >= 128`) are already tessellated lazily on first draw via `Glyph::glyph_render_data`.

Pinned to upstream `ruffle-rs/ruffle` `master` at `8ac301c9348f11229d988b301eec4727d758e2fe`.

## Usage

```sh
cargo run --release
# Optional: pass font count (default 10)
cargo run --release -- 20
# Regenerate standalone repro.swf (10 DefineFont3 ASCII fonts x 95 glyphs, 0 text fields)
cargo run --release -- --write-swf repro.swf
```

A pre-generated standalone `repro.swf` is included in the repository root and can be loaded directly in `ruffle_desktop` or `ruffle_web`.

## Results

Measured on Apple M4 Max (Metal):

```text
Loaded SWFs with 10 fonts x 95 glyphs and ZERO text fields (0 glyphs rendered):
  DefineFont3 (ASCII U+0020..=U+007E):       950 eager register_shape() calls
  DefineFont3 (non-ASCII U+0400..=U+045E):     0 eager register_shape() calls
  DefineFont1 (all glyphs):                  950 eager register_shape() calls

Headless wgpu measurement (Apple M4 Max, Metal):
  before load:                physical_footprint=26.2M  IOAccelerator(resident=1056K dirty=224K regions=22)
  after loading 10 ASCII fonts (0 drawn): physical_footprint=37.1M  IOAccelerator(resident=4432K dirty=2256K regions=72)

FAIL: unrendered fonts eagerly registered GPU shapes on load.
```
