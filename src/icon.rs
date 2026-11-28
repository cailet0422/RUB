//! Procedurally drawn app icon (no binary assets needed).

use tao::window::Icon;

const BOLT: [(f64, f64); 7] = [(0.60, 0.12), (0.27, 0.56), (0.47, 0.56), (0.39, 0.89), (0.74, 0.42), (0.53, 0.42), (0.64, 0.12)];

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

fn in_rrect(x: f64, y: f64, r: f64) -> bool {
    let cx = x.clamp(r, 1.0 - r);
    let cy = y.clamp(r, 1.0 - r);
    let (dx, dy) = (x - cx, y - cy);
    dx * dx + dy * dy <= r * r
}

pub fn rgba(size: u32) -> Vec<u8> {
    let mut out = vec![0u8; (size * size * 4) as usize];
    let ss = 4;
    for py in 0..size {
        for px in 0..size {
            let (mut bg, mut fg) = (0.0, 0.0);
            for sy in 0..ss {
                for sx in 0..ss {
                    let x = (px as f64 + (sx as f64 + 0.5) / ss as f64) / size as f64;
                    let y = (py as f64 + (sy as f64 + 0.5) / ss as f64) / size as f64;
                    if in_rrect(x, y, 0.22) {
                        bg += 1.0;
                        if in_poly(x, y, &BOLT) {
                            fg += 1.0;
                        }
                    }
                }
            }
            let n = (ss * ss) as f64;
            let (bg, fg) = (bg / n, fg / n);
            let t = (px + py) as f64 / (2 * size) as f64;
            let (r1, g1, b1) = (18.0, 186.0, 160.0);
            let (r2, g2, b2) = (44.0, 120.0, 240.0);
            let mix = |a: f64, b: f64| a + (b - a) * t;
            let (mut r, mut g, mut b) = (mix(r1, r2), mix(g1, g2), mix(b1, b2));
            if bg > 0.0 {
                let f = fg / bg;
                r = r * (1.0 - f) + 255.0 * f;
                g = g * (1.0 - f) + 255.0 * f;
                b = b * (1.0 - f) + 255.0 * f;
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

pub fn window_icon() -> Icon {
    Icon::from_rgba(rgba(64), 64, 64).expect("icon")
}
