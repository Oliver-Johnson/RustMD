//! LaTeX maths: `$inline$`, `$$display$$` and ```` ```math ```` blocks.
//!
//! latex-rust (pure Rust, with the STIX Two Math font built in) lays each formula out as an
//! SVG, and resvg turns that into an image at the screen's pixel density. Both run on a
//! background thread, so a page full of formulas doesn't hold up the first frame, and each
//! image is kept until another document is opened. A formula latex-rust can't handle is
//! shown as its LaTeX source in code style, with the reason in a tooltip.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock, Weak, mpsc};

use eframe::egui;
use latex_rust::{Color, Dim, MathFont, MathStyle, SvgOptions};

/// Maths is drawn a little larger than the body text: STIX Two's letters are smaller than
/// Segoe UI's at the same nominal size.
const SIZE_FACTOR: f32 = 1.1;
/// Longer formulas are shown as source instead (nothing real is this long).
const MAX_TEX_BYTES: usize = 16 * 1024;
/// Space above and below a display formula, in points (on top of the paragraph spacing).
const DISPLAY_GAP: f32 = 2.0;

/// The maths hook type egui_commonmark takes.
pub type MathFn = Box<egui_commonmark_backend::RenderMathFn>;

pub struct MathRenderer {
    ctx: egui::Context,
    me: Weak<MathRenderer>,
    state: Mutex<State>,
    /// The background thread, started by the first formula (so pages without maths never
    /// load the maths font).
    jobs: OnceLock<mpsc::Sender<Job>>,
}

#[derive(Default)]
struct State {
    done: HashMap<u64, Result<Formula, String>>,
    queued: HashSet<u64>,
    /// Bumped when a new document opens; results for older documents are dropped.
    generation: u64,
}

struct Formula {
    texture: egui::TextureHandle,
    /// Size in points.
    size: egui::Vec2,
    /// Distance from the top of the image to the maths baseline, in points.
    baseline: f32,
}

struct Job {
    key: u64,
    generation: u64,
    tex: String,
    display: bool,
    color: egui::Color32,
    size_pt: f32,
    pixels_per_point: f32,
}

impl MathRenderer {
    pub fn new(ctx: egui::Context) -> Arc<Self> {
        Arc::new_cyclic(|me| Self { ctx, me: me.clone(), state: Mutex::default(), jobs: OnceLock::new() })
    }

    /// Forgets the previous document's formulas (and frees their images).
    pub fn clear(&self) {
        let mut state = self.state.lock().unwrap();
        state.done.clear();
        state.queued.clear();
        state.generation += 1;
    }

    /// egui_commonmark's maths hook (`$...$` and `$$...$$`).
    pub fn math_fn(self: &Arc<Self>) -> MathFn {
        let this = Arc::clone(self);
        Box::new(move |ui: &mut egui::Ui, tex: &str, inline: bool| this.show(ui, tex, !inline))
    }

    /// A code block hook for ```` ```math ```` fences, which GitHub also draws as maths.
    pub fn math_block_fn(self: &Arc<Self>) -> crate::highlight::CodeBlockFn {
        let this = Arc::clone(self);
        Box::new(move |ui: &mut egui::Ui, tex: String| this.show(ui, &tex, true))
    }

    fn send(&self, job: Job) {
        let jobs = self.jobs.get_or_init(|| {
            let (jobs, rx) = mpsc::channel();
            let owner = self.me.clone();
            let _ = std::thread::Builder::new()
                .name("maths".into())
                // Deeply nested formulas recurse; give the layout room.
                .stack_size(8 * 1024 * 1024)
                .spawn(move || worker(&rx, &owner));
            jobs
        });
        let _ = jobs.send(job);
    }

    fn show(&self, ui: &mut egui::Ui, tex: &str, display: bool) {
        let tex = tex.trim();
        if tex.is_empty() {
            return;
        }
        let body = egui::TextStyle::Body.resolve(ui.style());
        let color = ui.visuals().text_color();
        let size_pt = body.size * SIZE_FACTOR;
        let pixels_per_point = ui.ctx().pixels_per_point();
        let key = hash((tex, display, color.to_array(), size_pt.to_bits(), pixels_per_point.to_bits()));

        let ready = {
            let mut state = self.state.lock().unwrap();
            match state.done.get(&key) {
                Some(Ok(f)) => Some(Ok((f.texture.id(), f.size, f.baseline))),
                Some(Err(e)) => Some(Err(e.clone())),
                None => {
                    if state.queued.insert(key) {
                        let generation = state.generation;
                        self.send(Job { key, generation, tex: tex.into(), display, color, size_pt, pixels_per_point });
                    }
                    None
                }
            }
        };
        match ready {
            // Still being drawn (a frame or two): leave the space empty for now.
            None => {}
            Some(Ok((texture, size, _))) if display => show_display(ui, texture, size),
            Some(Ok((texture, size, baseline))) => show_inline(ui, texture, size, baseline, body),
            Some(Err(error)) => show_source(ui, tex, display, &error),
        }
    }
}

/// An inline formula, sitting on the text's baseline.
///
/// egui_commonmark lines up everything in a line of text by its bottom edge, which is the
/// text's baseline plus the font's descent. So the image goes in a box whose bottom is that
/// far below the formula's baseline (or lower, for something deep like a fraction).
fn show_inline(ui: &mut egui::Ui, texture: egui::TextureId, size: egui::Vec2, baseline: f32, body: egui::FontId) {
    let scale = (ui.max_rect().width() / size.x).min(1.0);
    let (size, baseline) = (size * scale, baseline * scale);
    let descent = text_descent(ui, body);
    let below = (size.y - baseline).max(descent);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size.x, baseline + below), egui::Sense::hover());
    let top = rect.bottom() - below - baseline;
    let image = egui::Rect::from_min_size(egui::pos2(rect.left(), top), size);
    ui.painter().image(texture, image, uv(), egui::Color32::WHITE);
}

/// A display formula: centred on a line of its own, shrunk if it's wider than the page.
/// Taking the full width pushes whatever follows onto the next line.
fn show_display(ui: &mut egui::Ui, texture: egui::TextureId, size: egui::Vec2) {
    start_line(ui);
    let width = ui.available_width();
    let size = size * (width / size.x).min(1.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, size.y + 2.0 * DISPLAY_GAP), egui::Sense::hover());
    let image = egui::Rect::from_center_size(rect.center(), size);
    ui.painter().image(texture, image, uv(), egui::Color32::WHITE);
}

/// A formula that couldn't be drawn, as LaTeX source.
fn show_source(ui: &mut egui::Ui, tex: &str, display: bool, error: &str) {
    if display {
        start_line(ui);
    }
    ui.label(egui::RichText::new(tex).code())
        .on_hover_text(format!("RustMD couldn't draw this formula: {error}"));
}

/// Moves to a new line, unless already at the start of one (a display formula is usually a
/// paragraph of its own, and egui_commonmark has already started a line for it).
fn start_line(ui: &mut egui::Ui) {
    if ui.cursor().min.x > ui.max_rect().min.x + 1.0 {
        ui.end_row();
    }
}

fn uv() -> egui::Rect {
    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0))
}

/// How far the body font reaches below its baseline, in points.
fn text_descent(ui: &egui::Ui, body: egui::FontId) -> f32 {
    let galley = ui.fonts_mut(|f| f.layout_no_wrap("x".into(), body, egui::Color32::WHITE));
    let baseline = galley.rows.first().and_then(|row| row.glyphs.first()).map_or(0.0, |g| g.pos.y);
    (galley.size().y - baseline).max(0.0)
}

fn hash(value: impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn worker(jobs: &mpsc::Receiver<Job>, owner: &Weak<MathRenderer>) {
    let font = MathFont::stix_two_math();
    while let Ok(job) = jobs.recv() {
        let result = match &font {
            Ok(font) => render(font, &job).and_then(|(image, size, baseline)| {
                let Some(owner) = owner.upgrade() else { return Err(String::new()) };
                let name = format!("math-{}", job.key);
                let texture = owner.ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
                Ok(Formula { texture, size, baseline })
            }),
            Err(e) => Err(format!("the maths font didn't load ({e})")),
        };
        let Some(owner) = owner.upgrade() else { return };
        {
            let mut state = owner.state.lock().unwrap();
            state.queued.remove(&job.key);
            if state.generation == job.generation {
                state.done.insert(job.key, result);
            }
        }
        owner.ctx.request_repaint();
    }
}

/// Lays out and rasterises one formula. Returns the image, its size in points, and its
/// baseline (from the top, in points).
fn render(font: &MathFont, job: &Job) -> Result<(egui::ColorImage, egui::Vec2, f32), String> {
    if job.tex.len() > MAX_TEX_BYTES {
        return Err("it's too long".into());
    }
    let svg = layout_svg(font, &job.tex, job.display, job.color, job.size_pt)?;
    let size = egui::vec2(to_f32(&svg.width_pt), to_f32(&svg.height_pt));
    let baseline = to_f32(&svg.baseline_pt);

    let tree = resvg::usvg::Tree::from_str(&svg.svg, &resvg::usvg::Options::default()).map_err(|e| e.to_string())?;
    // Rasterise at the screen's real pixel density, so formulas are as sharp as text.
    let pixels = (size * job.pixels_per_point).round();
    let (w, h) = (pixels.x.max(1.0) as u32, pixels.y.max(1.0) as u32);
    if u64::from(w) * u64::from(h) > 8192 * 8192 {
        return Err("it's too big to draw".into());
    }
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h).ok_or("it has no size")?;
    let transform =
        resvg::tiny_skia::Transform::from_scale(w as f32 / tree.size().width(), h as f32 / tree.size().height());
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let image = egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], pixmap.data());
    Ok((image, size, baseline))
}

fn layout_svg(
    font: &MathFont,
    tex: &str,
    display: bool,
    color: egui::Color32,
    size_pt: f32,
) -> Result<latex_rust::SvgImage, String> {
    let ast = latex_rust::parse(tex).map_err(|e| e.to_string())?;
    let style = if display { MathStyle::Display } else { MathStyle::Text };
    let size = Dim::from_ieee32_bits(size_pt.to_bits());
    let tree = latex_rust::layout_with_em_size_pt(&ast, font, style, &size).map_err(|e| e.to_string())?;
    let options = SvgOptions { font_size_pt: size, color: Color::rgb(color.r(), color.g(), color.b()), display };
    latex_rust::render_svg_with_metrics(&tree, font, &options).map_err(|e| e.to_string())
}

fn to_f32(d: &Dim) -> f32 {
    f32::from_bits(d.to_ieee32_bits())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(tex: &str, display: bool) -> Job {
        Job {
            key: 0,
            generation: 0,
            tex: tex.into(),
            display,
            color: egui::Color32::BLACK,
            size_pt: 16.5,
            pixels_per_point: 1.5,
        }
    }

    #[test]
    fn renders_formulas() {
        let font = MathFont::stix_two_math().unwrap();
        for (tex, display) in [
            (r"e^{i\pi} + 1 = 0", false),
            (r"\frac{a}{b} + \sqrt{x^2 + y^2}", false),
            (r"\sum_{k=1}^{n} k = \frac{n(n+1)}{2}", true),
            (r"\begin{pmatrix} 1 & 0 \\ 0 & 1 \end{pmatrix}", true),
            (r"\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}", true),
            (r"\alpha \le \beta \Rightarrow \mathbb{R}", false),
        ] {
            let (image, size, baseline) = render(&font, &job(tex, display)).unwrap_or_else(|e| panic!("{tex}: {e}"));
            assert!(size.x > 5.0 && size.y > 5.0, "{tex}: {size:?}");
            assert!(baseline > 0.0 && baseline <= size.y + 0.01, "{tex}: baseline {baseline} of {size:?}");
            assert_eq!(image.width(), (size.x * 1.5).round() as usize);
            assert!(image.pixels().iter().any(|p| p.a() > 0), "{tex}: image is blank");
        }
    }

    #[test]
    fn reports_bad_formulas() {
        let font = MathFont::stix_two_math().unwrap();
        assert!(render(&font, &job(r"\frac{1}{", false)).is_err());
        assert!(render(&font, &job(r"\notacommand{x}", false)).is_err());
    }

    #[test]
    fn display_maths_is_bigger() {
        let font = MathFont::stix_two_math().unwrap();
        let inline = render(&font, &job(r"\sum_{k=1}^n k", false)).unwrap().1;
        let display = render(&font, &job(r"\sum_{k=1}^n k", true)).unwrap().1;
        assert!(display.y > inline.y);
    }
}
