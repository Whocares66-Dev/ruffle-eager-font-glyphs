//! Minimal repro for upstream Ruffle:
//! `Font::from_font2_tag` (code < 128) and `Font::from_font1_tag` eagerly tessellate and register
//! GPU meshes for every ASCII / DefineFont1 glyph on load even when zero text is rendered, whereas
//! non-ASCII glyphs (`code >= 128`) are already tessellated lazily on first draw.

use std::borrow::Cow;
use std::num::NonZeroU32;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use ruffle_core::PlayerBuilder;
use ruffle_core::tag_utils::SwfMovieData;
use ruffle_render::backend::null::NullRenderer;
use ruffle_render::backend::{
    BitmapCacheEntry, Context3D, Context3DProfile, PixelBenderOutput, PixelBenderTarget, RenderBackend, ShapeHandle,
    ViewportDimensions,
};
use ruffle_render::bitmap::{Bitmap, BitmapHandle, BitmapSource, PixelRegion, RgbaBufRead, SyncHandle};
use ruffle_render::commands::CommandList;
use ruffle_render::error::Error as RenderError;
use ruffle_render::pixel_bender::{PixelBenderShader, PixelBenderShaderHandle};
use ruffle_render::pixel_bender_support::PixelBenderShaderArgument;
use ruffle_render::quality::StageQuality;
use ruffle_render::shape_utils::DistilledShape;
use ruffle_render_wgpu::backend::WgpuRenderBackend;
use swf::{
    Compression, Fixed8, Font1, Font2, FontFlag, FontLayout, Glyph, Header, Language, Point, PointDelta, Rectangle,
    ShapeRecord, StyleChangeData, SwfStr, Tag, Twips,
};

struct CountingRenderer {
    inner: NullRenderer,
    shapes_registered: Arc<AtomicUsize>,
}

impl CountingRenderer {
    fn new(counter: Arc<AtomicUsize>) -> Self {
        Self {
            inner: NullRenderer::new(ViewportDimensions {
                width: 64,
                height: 64,
                scale_factor: 1.0,
            }),
            shapes_registered: counter,
        }
    }
}

impl RenderBackend for CountingRenderer {
    fn viewport_dimensions(&self) -> ViewportDimensions {
        self.inner.viewport_dimensions()
    }
    fn set_viewport_dimensions(&mut self, dimensions: ViewportDimensions) {
        self.inner.set_viewport_dimensions(dimensions);
    }
    fn register_shape(&mut self, shape: DistilledShape, bitmap_source: &dyn BitmapSource) -> ShapeHandle {
        self.shapes_registered.fetch_add(1, Ordering::Relaxed);
        self.inner.register_shape(shape, bitmap_source)
    }
    fn render_offscreen(
        &mut self,
        handle: BitmapHandle,
        commands: CommandList,
        quality: StageQuality,
        bounds: PixelRegion,
    ) -> Option<Box<dyn SyncHandle>> {
        self.inner.render_offscreen(handle, commands, quality, bounds)
    }
    fn submit_frame(&mut self, clear: swf::Color, commands: CommandList, cache_entries: Vec<BitmapCacheEntry>) {
        self.inner.submit_frame(clear, commands, cache_entries);
    }
    fn create_empty_texture(&mut self, width: NonZeroU32, height: NonZeroU32) -> Result<BitmapHandle, RenderError> {
        self.inner.create_empty_texture(width, height)
    }
    fn register_bitmap(&mut self, bitmap: Bitmap<'_>) -> Result<BitmapHandle, RenderError> {
        self.inner.register_bitmap(bitmap)
    }
    fn update_texture(
        &mut self,
        handle: &BitmapHandle,
        bitmap: Bitmap<'_>,
        region: PixelRegion,
    ) -> Result<(), RenderError> {
        self.inner.update_texture(handle, bitmap, region)
    }
    fn create_context3d(&mut self, profile: Context3DProfile) -> Result<Box<dyn Context3D>, RenderError> {
        self.inner.create_context3d(profile)
    }
    fn debug_info(&self) -> Cow<'static, str> {
        self.inner.debug_info()
    }
    fn name(&self) -> &'static str {
        self.inner.name()
    }
    fn set_quality(&mut self, quality: StageQuality) {
        self.inner.set_quality(quality);
    }
    fn compile_pixelbender_shader(&mut self, shader: PixelBenderShader) -> Result<PixelBenderShaderHandle, RenderError> {
        self.inner.compile_pixelbender_shader(shader)
    }
    fn run_pixelbender_shader(
        &mut self,
        handle: PixelBenderShaderHandle,
        arguments: &[PixelBenderShaderArgument],
        target: &PixelBenderTarget,
    ) -> Result<PixelBenderOutput, RenderError> {
        self.inner.run_pixelbender_shader(handle, arguments, target)
    }
    fn resolve_sync_handle(&mut self, handle: Box<dyn SyncHandle>, with_rgba: RgbaBufRead) -> Result<(), RenderError> {
        self.inner.resolve_sync_handle(handle, with_rgba)
    }
}

fn square_records() -> Vec<ShapeRecord> {
    vec![
        ShapeRecord::StyleChange(Box::new(StyleChangeData {
            move_to: Some(Point::new(Twips::new(0), Twips::new(0))),
            fill_style_0: Some(1),
            fill_style_1: None,
            line_style: None,
            new_styles: None,
        })),
        ShapeRecord::StraightEdge {
            delta: PointDelta::new(Twips::new(500), Twips::new(0)),
        },
        ShapeRecord::StraightEdge {
            delta: PointDelta::new(Twips::new(0), Twips::new(-500)),
        },
        ShapeRecord::StraightEdge {
            delta: PointDelta::new(Twips::new(-500), Twips::new(0)),
        },
        ShapeRecord::StraightEdge {
            delta: PointDelta::new(Twips::new(0), Twips::new(500)),
        },
    ]
}

fn make_font2_swf(num_fonts: u16, code_start: u16, glyphs_per_font: u16) -> Vec<u8> {
    let mut tags = Vec::with_capacity(num_fonts as usize + 1);
    let names: Vec<String> = (0..num_fonts).map(|i| format!("TestFont{i}")).collect();
    for (i, name) in names.iter().enumerate() {
        let glyphs: Vec<Glyph> = (0..glyphs_per_font)
            .map(|g| Glyph {
                shape_records: square_records(),
                code: code_start + g,
                advance: 600,
                bounds: Some(Rectangle {
                    x_min: Twips::new(0),
                    x_max: Twips::new(500),
                    y_min: Twips::new(-500),
                    y_max: Twips::new(0),
                }),
            })
            .collect();
        tags.push(Tag::DefineFont2(Box::new(Font2 {
            version: 3,
            id: (i as u16) + 1,
            name: SwfStr::from_utf8_str(name),
            language: Language::Latin,
            layout: Some(FontLayout {
                ascent: 800,
                descent: 200,
                leading: 100,
                kerning: Vec::new(),
            }),
            glyphs,
            flags: FontFlag::HAS_LAYOUT | FontFlag::HAS_WIDE_OFFSETS | FontFlag::HAS_WIDE_CODES,
        })));
    }
    tags.push(Tag::ShowFrame);
    encode_swf(&tags)
}

fn make_font1_swf(num_fonts: u16, glyphs_per_font: u16) -> Vec<u8> {
    let mut tags = Vec::with_capacity(num_fonts as usize + 1);
    for i in 0..num_fonts {
        let glyphs: Vec<Vec<ShapeRecord>> = (0..glyphs_per_font).map(|_| square_records()).collect();
        tags.push(Tag::DefineFont(Font1 {
            id: i + 1,
            glyphs,
        }));
    }
    tags.push(Tag::ShowFrame);
    encode_swf(&tags)
}

fn encode_swf(tags: &[Tag<'_>]) -> Vec<u8> {
    let header = Header {
        compression: Compression::None,
        version: 8,
        stage_size: Rectangle {
            x_min: Twips::ZERO,
            x_max: Twips::from_pixels(64.0),
            y_min: Twips::ZERO,
            y_max: Twips::from_pixels(64.0),
        },
        frame_rate: Fixed8::from_f32(30.0),
        num_frames: 1,
    };
    let mut out = Vec::new();
    swf::write_swf(&header, tags, &mut out).expect("write synthetic swf");
    out
}

fn count_eager_registrations(swf_bytes: &[u8]) -> usize {
    let counter = Arc::new(AtomicUsize::new(0));
    let movie = SwfMovieData::from_data(swf_bytes, "file:///repro.swf".to_owned(), None, None).expect("parse swf");
    let player = PlayerBuilder::new()
        .with_renderer(CountingRenderer::new(counter.clone()))
        .with_movie(movie)
        .build();
    player.lock().unwrap().run_frame();
    counter.load(Ordering::Relaxed)
}

#[cfg(target_os = "macos")]
fn sample_macos_gpu_mem() -> Option<(String, String)> {
    let pid = std::process::id().to_string();
    let out = std::process::Command::new("/usr/bin/vmmap")
        .args(["--summary", &pid])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut footprint = String::new();
    let mut ioaccel = String::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("Physical footprint:") {
            footprint = rest.trim().to_owned();
        } else if line.starts_with("IOAccelerator ") {
            let cols: Vec<&str> = line["IOAccelerator".len()..].split_whitespace().collect();
            if cols.len() >= 5 {
                ioaccel = format!("resident={} dirty={} regions={}", cols[1], cols[2], cols[cols.len() - 1]);
            }
        }
    }
    Some((footprint, ioaccel))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut write_swf_path: Option<String> = None;
    let mut num_fonts: u16 = 10;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--write-swf" {
            if let Some(path) = args.get(i + 1) {
                write_swf_path = Some(path.clone());
                i += 2;
                continue;
            }
        } else if let Ok(n) = args[i].parse::<u16>() {
            num_fonts = n;
        }
        i += 1;
    }
    let glyphs_per_font: u16 = 95; // U+0020..=U+007E (printable ASCII)

    let font3_ascii = make_font2_swf(num_fonts, 0x0020, glyphs_per_font);
    if let Some(path) = write_swf_path {
        std::fs::write(&path, &font3_ascii).expect("write repro swf");
        println!("Wrote {path} ({} bytes: {num_fonts} DefineFont3 ASCII fonts x {glyphs_per_font} glyphs, 0 text fields)", font3_ascii.len());
        return ExitCode::SUCCESS;
    }
    let font3_cyrillic = make_font2_swf(num_fonts, 0x0400, glyphs_per_font);
    let font1 = make_font1_swf(num_fonts, glyphs_per_font);

    let eager_font3_ascii = count_eager_registrations(&font3_ascii);
    let eager_font3_cyrillic = count_eager_registrations(&font3_cyrillic);
    let eager_font1 = count_eager_registrations(&font1);

    println!(
        "Loaded SWFs with {num_fonts} fonts x {glyphs_per_font} glyphs and ZERO text fields (0 glyphs rendered):"
    );
    println!("  DefineFont3 (ASCII U+0020..=U+007E):     {eager_font3_ascii:>5} eager register_shape() calls");
    println!("  DefineFont3 (non-ASCII U+0400..=U+045E): {eager_font3_cyrillic:>5} eager register_shape() calls");
    println!("  DefineFont1 (all glyphs):                {eager_font1:>5} eager register_shape() calls");

    // Also measure real GPU memory impact on WgpuRenderBackend when loading the unrendered ASCII fonts.
    if let Ok(backend) = WgpuRenderBackend::for_offscreen(
        (64, 64),
        wgpu::Backends::PRIMARY,
        wgpu::PowerPreference::HighPerformance,
    ) {
        let info = backend.descriptors().adapter.get_info();
        println!("\nHeadless wgpu measurement ({}, {:?}):", info.name, info.backend);
        #[cfg(target_os = "macos")]
        if let Some((fp, io)) = sample_macos_gpu_mem() {
            println!("  before load:                physical_footprint={fp}  IOAccelerator({io})");
        }
        let movie =
            SwfMovieData::from_data(&font3_ascii, "file:///repro_wgpu.swf".to_owned(), None, None).expect("parse swf");
        let player = PlayerBuilder::new()
            .with_renderer(backend)
            .with_movie(movie)
            .build();
        player.lock().unwrap().run_frame();
        #[cfg(target_os = "macos")]
        if let Some((fp, io)) = sample_macos_gpu_mem() {
            println!("  after loading {num_fonts} ASCII fonts (0 drawn): physical_footprint={fp}  IOAccelerator({io})");
        }
        drop(player);
    }

    if eager_font3_ascii > 0 || eager_font1 > 0 {
        println!("\nFAIL: unrendered fonts eagerly registered GPU shapes on load.");
        ExitCode::from(1)
    } else {
        println!("\nPASS: zero eager GPU shape registrations for unrendered fonts.");
        ExitCode::SUCCESS
    }
}
