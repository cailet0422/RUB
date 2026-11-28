//! Procedurally drawn app icons (no binary assets needed).

use std::path::Path;

use tao::window::Icon;

use crate::hooks::WinKind;

const BOLT: [(f64, f64); 7] = [(0.60, 0.12), (0.27, 0.56), (0.47, 0.56), (0.39, 0.89), (0.74, 0.42), (0.53, 0.42), (0.64, 0.12)];
const BOLT_SMALL: [(f64, f64); 7] = [(0.565, 0.30), (0.40, 0.53), (0.50, 0.53), (0.46, 0.71), (0.62, 0.47), (0.52, 0.47), (0.585, 0.30)];

fn in_poly(x: f64, y: f64, p: &[(f64, f64)]) -> bool {
    let mut inside = false;
    let mut j = p.len() - 1;
    for i in 0..p.len() {
        let (xi, yi) = p[i];
        let (xj, yj) = p[j];
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn in_rrect(x: f64, y: f64, x0: f64, y0: f64, x1: f64, y1: f64, r: f64) -> bool {
    if x < x0 || x > x1 || y < y0 || y > y1 {
        return false;
    }
    let cx = x.clamp(x0 + r, x1 - r);
    let cy = y.clamp(y0 + r, y1 - r);
    let (dx, dy) = (x - cx, y - cy);
    dx * dx + dy * dy <= r * r
}

struct Style {
    c1: (f64, f64, f64),
    c2: (f64, f64, f64),
    fg: (f64, f64, f64),
    phone: bool,
}

fn style(kind: WinKind) -> Style {
    match kind {
        WinKind::Normal => Style { c1: (18.0, 186.0, 160.0), c2: (44.0, 120.0, 240.0), fg: (255.0, 255.0, 255.0), phone: false },
        WinKind::Incognito => Style { c1: (74.0, 64.0, 110.0), c2: (28.0, 24.0, 44.0), fg: (196.0, 181.0, 253.0), phone: false },
        WinKind::Mobile => Style { c1: (255.0, 140.0, 66.0), c2: (236.0, 72.0, 120.0), fg: (255.0, 255.0, 255.0), phone: true },
    }
}

pub fn rgba_for(size: u32, kind: WinKind) -> Vec<u8> {
    let st = style(kind);
    let mut out = vec![0u8; (size * size * 4) as usize];
    let ss = 4;
    for py in 0..size {
        for px in 0..size {
            let (mut bg, mut fg) = (0.0, 0.0);
            for sy in 0..ss {
                for sx in 0..ss {
                    let x = (px as f64 + (sx as f64 + 0.5) / ss as f64) / size as f64;
                    let y = (py as f64 + (sy as f64 + 0.5) / ss as f64) / size as f64;
                    if in_rrect(x, y, 0.0, 0.0, 1.0, 1.0, 0.22) {
                        bg += 1.0;
                        let on = if st.phone {
                            let outer = in_rrect(x, y, 0.30, 0.14, 0.70, 0.86, 0.09);
                            let inner = in_rrect(x, y, 0.36, 0.22, 0.64, 0.78, 0.04);
                            (outer && !inner) || in_poly(x, y, &BOLT_SMALL)
                        } else {
                            in_poly(x, y, &BOLT)
                        };
                        if on {
                            fg += 1.0;
                        }
                    }
                }
            }
            let n = (ss * ss) as f64;
            let (bg, fg) = (bg / n, fg / n);
            let t = (px + py) as f64 / (2 * size) as f64;
            let mix = |a: f64, b: f64| a + (b - a) * t;
            let (mut r, mut g, mut b) = (mix(st.c1.0, st.c2.0), mix(st.c1.1, st.c2.1), mix(st.c1.2, st.c2.2));
            if bg > 0.0 {
                let f = fg / bg;
                r = r * (1.0 - f) + st.fg.0 * f;
                g = g * (1.0 - f) + st.fg.1 * f;
                b = b * (1.0 - f) + st.fg.2 * f;
            }
            let i = ((py * size + px) * 4) as usize;
            out[i] = r as u8;
            out[i + 1] = g as u8;
            out[i + 2] = b as u8;
            out[i + 3] = (bg * 255.0) as u8;
        }
    }
    out
}

pub fn window_icon_for(kind: WinKind) -> Icon {
    Icon::from_rgba(rgba_for(64, kind), 64, 64).expect("icon")
}

/// Write the .ico files used by jump list tasks.
pub fn ensure_icon_files(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    for (name, kind) in [("rub.ico", WinKind::Normal), ("incognito.ico", WinKind::Incognito), ("mobile.ico", WinKind::Mobile)] {
        let p = dir.join(name);
        if !p.is_file() {
            crate::jumplist::write_ico_rgba(&p, rgba_for(48, kind), 48);
        }
    }
}
