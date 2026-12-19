//! Export an A4 PDF from the same rendered pixels as a full-page screenshot.
use std::io::{self, Write};

use flate2::{Compression, write::ZlibEncoder};
use image::RgbaImage;
use serde_json::json;

use super::page::Format;
use crate::app::App;

impl App {
    pub(crate) fn print_tab(&mut self) {
        self.hide_popups();
        let Some(page) = self.tab(self.active()) else {
            return;
        };
        let Some(wv) = &page.wv else { return };
        let title = page.title.clone();
        super::snapshot::capture(wv, true, &self.proxy, pdf, move |app, data| {
            if let Some(data) = data {
                app.save_document(&title, Format::Pdf, &data);
            } else {
                app.toast("info", json!({"text":"save_page_failed"}));
            }
        });
    }
}

fn pdf(image: RgbaImage) -> Option<Vec<u8>> {
    write_pdf(&image).ok()
}

fn write_pdf(image: &RgbaImage) -> io::Result<Vec<u8>> {
    let (width, height) = image.dimensions();
    let rows = width.saturating_mul(794) / 547;
    if width == 0 || height == 0 || height.div_ceil(rows) > 256 {
        return Err(io::Error::other("Invalid PDF page dimensions"));
    }
    let pages = height.div_ceil(rows);
    let mut output = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::new();
    let mut start = |out: &mut Vec<u8>| {
        offsets.push(out.len());
        writeln!(out, "{} 0 obj", offsets.len())
    };
    start(&mut output)?;
    writeln!(output, "<< /Type /Catalog /Pages 2 0 R >>\nendobj")?;
    start(&mut output)?;
    write!(output, "<< /Type /Pages /Count {pages} /Kids [")?;
    for i in 0..pages {
        write!(output, "{} 0 R ", 3 + i * 3)?;
    }
    writeln!(output, "] >>\nendobj")?;
    for i in 0..pages {
        let top = i * rows;
        let count = rows.min(height - top);
        let h = 547.0 * f64::from(count) / f64::from(width);
        start(&mut output)?;
        writeln!(
            output,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /XObject << /Im {} 0 R >> >> /Contents {} 0 R >>\nendobj",
            5 + i * 3,
            4 + i * 3
        )?;
        start(&mut output)?;
        let content = format!("q 547 0 0 {h:.4} 24 {:.4} cm /Im Do Q\n", 818.0 - h);
        writeln!(output, "<< /Length {} >>\nstream\n{content}endstream\nendobj", content.len())?;
        let mut stream = ZlibEncoder::new(Vec::new(), Compression::fast());
        let mut row = Vec::with_capacity(width as usize * 3);
        for y in top..top + count {
            row.clear();
            for x in 0..width {
                let [r, g, b, a] = image.get_pixel(x, y).0;
                row.extend([r, g, b].map(|c| (255 - (255 - u16::from(c)) * u16::from(a) / 255) as u8));
            }
            stream.write_all(&row)?;
        }
        let data = stream.finish()?;
        start(&mut output)?;
        writeln!(
            output,
            "<< /Type /XObject /Subtype /Image /Width {width} /Height {count} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream",
            data.len()
        )?;
        output.write_all(&data)?;
        writeln!(output, "\nendstream\nendobj")?;
    }
    let xref = output.len();
    let total = offsets.len() + 1;
    writeln!(output, "xref\n0 {total}\n0000000000 65535 f ")?;
    for offset in offsets {
        writeln!(output, "{offset:010} 00000 n ")?;
    }
    writeln!(output, "trailer\n<< /Size {total} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF")?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a4_pages_point_to_their_streams_and_preserve_the_final_row() {
        let image = RgbaImage::from_pixel(547, 795, image::Rgba([180, 40, 30, 255]));
        let output = pdf(image).unwrap();
        let body = String::from_utf8_lossy(&output);
        assert!(body.starts_with("%PDF-1.4"));
        assert!(body.contains("/Count 2 /Kids [3 0 R 6 0 R "));
        assert!(body.contains("/Height 794 "));
        assert!(body.contains("/Height 1 "));
        let (_, startxref) = body.rsplit_once("startxref\n").unwrap();
        let pointer: usize = startxref.lines().next().unwrap().parse().unwrap();
        let table = std::str::from_utf8(&output[pointer..]).unwrap();
        assert!(table.starts_with("xref\n0 9\n0000000000 65535 f "));
        for (index, line) in table.lines().skip(3).take(8).enumerate() {
            let offset: usize = line[..10].parse().unwrap();
            assert!(output[offset..].starts_with(format!("{} 0 obj\n", index + 1).as_bytes()));
        }
    }

    #[test]
    fn empty_or_extremely_tall_pages_cannot_produce_broken_pdf_files() {
        assert!(pdf(RgbaImage::new(0, 100)).is_none());
        assert!(pdf(RgbaImage::new(100, 0)).is_none());
        assert!(pdf(RgbaImage::new(1, 257)).is_none());
    }
}
