//! Native Windows drag feedback for RUB's own title bar.

use std::time::{Duration, Instant};
use super::{run, Proxy};

pub fn root_at(point: winit::dpi::PhysicalPosition<i32>) -> isize {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, WindowFromPoint};
    unsafe { GetAncestor(WindowFromPoint(POINT { x: point.x, y: point.y }), GA_ROOT).0 as isize }
}

// A drag can lose pointer capture while crossing native windows.
pub fn watch_tab_release(
    proxy: &Proxy, source: u64, sequence: u64,
    origin: winit::dpi::PhysicalPosition<i32>, strip_height: f64, width: f64, scale: f64,
    title: String, dark: bool,
) {
    use winit::dpi::PhysicalPosition;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON};
    use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetSystemMetrics, SM_SWAPBUTTON};

    let button = unsafe { if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON } };
    let held = move || unsafe { GetAsyncKeyState(i32::from(button.0)) < 0 };
    if !held() { return; }
    let proxy = proxy.clone();
    std::thread::spawn(move || {
        let _ = unsafe { windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        ) };
        let start = Instant::now();
        let mut preview: Option<crate::tab_preview_win::TabPreview> = None;
        let mut preview_visible = false;
        let mut preview_available = true;
        let mut last_pt = POINT { x: i32::MIN, y: i32::MIN };
        let point = loop {
            if unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE.0)) < 0 } || start.elapsed() > Duration::from_secs(60) {
                break None;
            }
            if !held() {
                let mut point = POINT::default();
                break unsafe { GetCursorPos(&mut point) }.ok().map(|_| PhysicalPosition::new(point.x, point.y));
            }
            let mut current = POINT::default();
            if unsafe { GetCursorPos(&mut current) }.is_ok() {
                let x = (f64::from(current.x) - f64::from(origin.x)) / scale;
                let y = (f64::from(current.y) - f64::from(origin.y)) / scale;
                let outside_strip = x < -14.0 || x > width + 14.0 || y < -14.0 || y > strip_height + 16.0;
                if outside_strip {
                    if let Some(p) = &preview {
                        if !preview_visible {
                            p.set_visible(true);
                            preview_visible = true;
                        }
                        p.move_to(current);
                    } else if preview_available {
                        preview = crate::tab_preview_win::TabPreview::new(current, scale, &title, dark);
                        preview_available = preview.is_some();
                        preview_visible = preview_available;
                    }
                } else if preview_visible {
                    if let Some(p) = &preview {
                        p.set_visible(false);
                    }
                    preview_visible = false;
                }
                if current.x != last_pt.x || current.y != last_pt.y {
                    last_pt = current;
                    let pt = PhysicalPosition::new(current.x, current.y);
                    run(&proxy, move |app| app.on_tab_drag_hover(source, sequence, pt));
                }
            }
            std::thread::sleep(Duration::from_millis(12));
        };
        drop(preview);
        // Only yield briefly for JS pointerup if released inside the source chrome area.
        if let Some(pt) = point {
            let rx = (f64::from(pt.x) - f64::from(origin.x)) / scale;
            let ry = (f64::from(pt.y) - f64::from(origin.y)) / scale;
            if rx >= 0.0 && rx <= width && ry >= 0.0 && ry <= strip_height + 10.0 {
                std::thread::sleep(Duration::from_millis(24));
            }
        }
        run(&proxy, move |app| app.finish_native_tab_drag(source, sequence, point));
    });
}
