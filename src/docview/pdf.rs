//! Decode one PDF page at a time on a bounded document worker. No embedded
//! PDF scripts, launch actions, external URLs or file attachments are executed.
use base64::Engine;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};
use std::io::Read;
use std::path::Path;

const MAX_BYTES: u64 = 96 * 1024 * 1024;
const MAX_SIDE: f32 = 1920.0;

fn scale(width: f32, height: f32) -> Option<f32> {
    if !width.is_finite() || !height.is_finite() || width < 1. || height < 1. {
        return None;
    }
    let factor = (MAX_SIDE / width.max(height)).min(2.0);
    (factor >= 0.01).then_some(factor)
}

pub(super) fn page(path: &Path, requested: usize) -> Result<String, String> {
    let mut data = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() as u64 > MAX_BYTES {
        return Err("PDF exceeds 96 MiB".into());
    }
    std::panic::catch_unwind(move || render_page(data, requested))
        .map_err(|_| "PDF rendering failed".to_string())?
}

fn render_page(data: Vec<u8>, requested: usize) -> Result<String, String> {
    let pdf = Pdf::new(data).map_err(|e| format!("PDF: {e:?}"))?;
    let count = pdf.pages().len();
    if count == 0 {
        return Err("Empty PDF".into());
    }
    let number = requested.clamp(1, count);
    let page = &pdf.pages()[number - 1];
    let (w, h) = page.render_dimensions();
    let factor = scale(w, h).ok_or("PDF page dimensions out of range")?;
    let pixmap = render(
        page,
        &RenderCache::new(),
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &PixmapSettings {
            x_scale: factor,
            y_scale: factor,
            bg_color: WHITE,
        },
    );
    let bytes = pixmap.into_png().map_err(|e| format!("PNG: {e:?}"))?;
    let png = base64::engine::general_purpose::STANDARD.encode(bytes);
    let width = (w * 4.0 / 3.0).clamp(250.0, 1480.0) as usize;
    Ok(format!(
        r#"<nav class="pdf-pages" aria-label="PDF"><button type="button" class="icon-btn" data-step="-1" {}>‹</button>
        <input aria-label="Page" type="number" id="pdf-number" min="1" max="{count}" value="{number}"> / {count}
        <button type="button" class="icon-btn" data-step="1" {}>›</button></nav>
        <img class="pdf-page" width="{width}" alt="PDF {number}" src="data:image/png;base64,{png}">"#,
        if number == 1 { "disabled" } else { "" },
        if number == count { "disabled" } else { "" }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounds_raster_even_for_extreme_media_boxes() {
        assert_eq!(scale(0., 100.), None);
        assert_eq!(scale(f32::INFINITY, 10.), None);
        assert_eq!(scale(99999999., 100.), None);
        assert_eq!(scale(595., 842.), Some(2.));
        assert!(4000. * scale(4000., 1000.).unwrap() <= MAX_SIDE);
    }
}
