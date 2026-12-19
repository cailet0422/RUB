//! App icons, drawn from the 32x32 pixel-art rubies in `assets/icon`.
//! (Regenerate the .ico/.png sets with `assets/icon/make_icons.py`.)

use std::path::Path;

use winit::window::Icon;

use crate::hooks::WinKind;

const RUBY: &[u8] = include_bytes!("../assets/icon/ruby32.png");
const INCOGNITO: &[u8] = include_bytes!("../assets/icon/incognito32.png");
const MOBILE: &[u8] = include_bytes!("../assets/icon/mobile32.png");
/// Bump when the artwork changes so cached .ico files are rewritten.
const ICON_VERSION: &str = "ruby-1";

fn master(kind: WinKind) -> image::RgbaImage {
    let bytes = match kind {
        WinKind::Normal | WinKind::WebApp => RUBY,
        WinKind::Incognito => INCOGNITO,
        WinKind::Mobile => MOBILE,
    };
    image::load_from_memory_with_format(bytes, image::ImageFormat::Png).map(|i| i.to_rgba8()).unwrap_or_else(|_| image::RgbaImage::new(32, 32))
}

/// Crisp nearest-neighbour for multiples of 32, area average (premultiplied) otherwise.
pub fn rgba_for(size: u32, kind: WinKind) -> Vec<u8> {
    let m = master(kind);
    let n = m.width().max(1);
    let mut out = vec![0u8; (size * size * 4) as usize];
    if size % n == 0 {
        let k = size / n;
        for y in 0..size {
            for x in 0..size {
                let p = m.get_pixel(x / k, y / k).0;
                let i = ((y * size + x) * 4) as usize;
                out[i..i + 4].copy_from_slice(&p);
            }
        }
        return out;
    }
    // Each output pixel covers `step` source pixels; add up exact overlaps.
    let step = n as f64 / size as f64;
    for y in 0..size {
        for x in 0..size {
            let (x0, y0) = (x as f64 * step, y as f64 * step);
            let (x1, y1) = (x0 + step, y0 + step);
            let mut acc = [0f64; 4];
            let mut sy = y0.floor() as u32;
            while (sy as f64) < y1 && sy < n {
                let hy = (y1.min(sy as f64 + 1.0) - y0.max(sy as f64)).max(0.0);
                let mut sx = x0.floor() as u32;
                while (sx as f64) < x1 && sx < n {
                    let wx = (x1.min(sx as f64 + 1.0) - x0.max(sx as f64)).max(0.0);
                    let w = wx * hy;
                    let p = m.get_pixel(sx, sy).0;
                    let a = p[3] as f64 / 255.0;
                    acc[0] += p[0] as f64 * a * w;
                    acc[1] += p[1] as f64 * a * w;
                    acc[2] += p[2] as f64 * a * w;
                    acc[3] += a * w;
                    sx += 1;
                }
                sy += 1;
            }
            let area = step * step;
            let a = acc[3] / area;
            let i = ((y * size + x) * 4) as usize;
            if a > 0.0 {
                out[i] = (acc[0] / acc[3]).round().clamp(0.0, 255.0) as u8;
                out[i + 1] = (acc[1] / acc[3]).round().clamp(0.0, 255.0) as u8;
                out[i + 2] = (acc[2] / acc[3]).round().clamp(0.0, 255.0) as u8;
                out[i + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

pub fn window_icon_for(kind: WinKind) -> Icon {
    Icon::from_rgba(rgba_for(64, kind), 64, 64).expect("icon")
}

fn png_of(size: u32, kind: WinKind) -> Option<Vec<u8>> {
    let img = image::RgbaImage::from_raw(size, size, rgba_for(size, kind))?;
    rgba_png(img)
}

fn rgba_png(img: image::RgbaImage) -> Option<Vec<u8>> {
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

/// Multi-size .ico (PNG entries) for one window kind.
pub fn ico_bytes(kind: WinKind) -> Vec<u8> {
    encode_ico(|size| png_of(size, kind))
}

#[cfg(windows)]
pub fn web_app_ico(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(24 * 1024 * 1024);
    reader.limits(limits);
    let original = reader.decode().ok()?;
    Some(encode_ico(|size| {
        let scaled = original.resize(size, size, image::imageops::FilterType::Lanczos3).into_rgba8();
        let mut square = image::RgbaImage::new(size, size);
        let x = i64::from((size - scaled.width()) / 2);
        let y = i64::from((size - scaled.height()) / 2);
        image::imageops::overlay(&mut square, &scaled, x, y);
        rgba_png(square)
    }))
}

fn encode_ico(png: impl Fn(u32) -> Option<Vec<u8>>) -> Vec<u8> {
    let sizes = [16u32, 24, 32, 48, 64, 256];
    let pngs: Vec<(u32, Vec<u8>)> = sizes.into_iter().filter_map(|size| png(size).map(|data| (size, data))).collect();
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(pngs.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * pngs.len() as u32;
    for (s, p) in &pngs {
        let d = if *s >= 256 { 0 } else { *s as u8 };
        out.extend_from_slice(&[d, d, 0, 0, 1, 0, 32, 0]);
        out.extend_from_slice(&(p.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += p.len() as u32;
    }
    for (_, p) in pngs {
        out.extend_from_slice(&p);
    }
    out
}

/// Write the .ico files used by jump list tasks (rewritten when the artwork changes).
pub fn ensure_icon_files(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    let marker = dir.join("version");
    let fresh = std::fs::read_to_string(&marker).map(|v| v.trim() == ICON_VERSION).unwrap_or(false);
    for (name, kind) in [("rub.ico", WinKind::Normal), ("incognito.ico", WinKind::Incognito), ("mobile.ico", WinKind::Mobile)] {
        let p = dir.join(name);
        if !fresh || !p.is_file() {
            let _ = crate::util::write_atomic(&p, &ico_bytes(kind));
        }
    }
    if !fresh {
        let _ = std::fs::write(&marker, ICON_VERSION);
    }
}

/// PNG of the app icon for internal pages (`rub://` logo).
pub fn logo_png(size: u32) -> Vec<u8> {
    png_of(size, WinKind::Normal).unwrap_or_default()
}
