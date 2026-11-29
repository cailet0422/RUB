use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

pub struct TabPreview(HWND);

impl TabPreview {
    pub fn new(point: POINT, scale: f64, title: &str, dark: bool) -> Option<Self> {
        let px = |logical: f64| (logical * scale).round() as i32;
        let (width, height) = (px(216.0), px(34.0));
        let style = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
        unsafe {
            let hwnd = CreateWindowExW(
                style, w!("STATIC"), w!("RUB tab drag"), WS_POPUP,
                point.x, point.y, width, height, None, None, None, None,
            ).ok()?;
            let preview = Self(hwnd);
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() { return None; }
            let result = preview.draw(dc, point, width, height, px(7.0), px(13.0), title, dark);
            let _ = DeleteDC(dc);
            result.ok()?;
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            Some(preview)
        }
    }

    unsafe fn draw(
        &self, dc: HDC, point: POINT, width: i32, height: i32,
        radius: i32, font_height: i32, title: &str, dark: bool,
    ) -> windows::core::Result<()> {
        let header = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width, biHeight: -height, biPlanes: 1, biBitCount: 32,
            biCompression: BI_RGB.0, ..Default::default()
        };
        let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        unsafe {
            let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let previous_bitmap = SelectObject(dc, bitmap.into());
            let fill = if dark { 0xff272b31 } else { 0xfff8fafc };
            let edge = if dark { 0xff666f79 } else { 0xff94a3b0 };
            let covered = |x: i32, y: i32| {
                let dx = (radius - x.min(width - 1 - x)).max(0);
                let dy = (radius - y.min(height - 1 - y)).max(0);
                dx * dx + dy * dy <= radius * radius
            };
            let len = (width * height) as usize;
            let pixels = std::slice::from_raw_parts_mut(bits.cast::<u32>(), len);
            for y in 0..height {
                for x in 0..width {
                    pixels[(y * width + x) as usize] = if !covered(x, y) { 0 }
                        else if x == 0 || y == 0 || x == width - 1 || y == height - 1 { edge }
                        else { fill };
                }
            }
            let font = CreateFontW(
                -font_height, 0, 0, 0, FW_NORMAL.0 as i32, 0, 0, 0, DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, w!("Segoe UI"),
            );
            let previous_font = SelectObject(dc, font.into());
            let mut title: Vec<_> = title.encode_utf16().take(180).collect();
            let color = if dark { 0x00f3f4f6 } else { 0x00242220 };
            let _ = SetTextColor(dc, COLORREF(color));
            let _ = SetBkMode(dc, TRANSPARENT);
            let mut text_rect = RECT { left: radius * 2, top: 0, right: width - radius * 2, bottom: height };
            DrawTextW(dc, &mut title, &mut text_rect, DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
            let _ = GdiFlush();
            // GDI text leaves alpha unset in the 32-bit DIB.
            let pixels = std::slice::from_raw_parts_mut(bits.cast::<u32>(), len);
            for (i, pixel) in pixels.iter_mut().enumerate() {
                if covered(i as i32 % width, i as i32 / width) {
                    *pixel |= 0xff000000;
                }
            }
            let blend = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 237, AlphaFormat: 1 };
            let destination = offset(point);
            let size = SIZE { cx: width, cy: height };
            let result = UpdateLayeredWindow(
                self.0, None, Some(&destination), Some(&size), Some(dc), Some(&POINT::default()),
                COLORREF(0), Some(&blend), ULW_ALPHA,
            );
            let _ = SelectObject(dc, previous_font);
            let _ = SelectObject(dc, previous_bitmap);
            let _ = DeleteObject(font.into());
            let _ = DeleteObject(bitmap.into());
            result
        }
    }

    pub fn move_to(&self, point: POINT) {
        let point = offset(point);
        unsafe {
            let _ = SetWindowPos(self.0, None, point.x, point.y, 0, 0, SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER);
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, Some(self.0), 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
        }
    }

    pub fn set_visible(&self, visible: bool) {
        unsafe {
            let _ = ShowWindow(self.0, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }
}

fn offset(point: POINT) -> POINT {
    POINT { x: point.x.saturating_add(10), y: point.y.saturating_add(12) }
}

impl Drop for TabPreview {
    fn drop(&mut self) {
        unsafe { let _ = DestroyWindow(self.0); }
    }
}

#[cfg(test)]
#[test]
fn layered_tab_preview_moves_on_both_axes() {
    let initial = POINT { x: -25_000, y: -25_000 };
    let preview = TabPreview::new(initial, 1.0, "RUB", true).expect("native drag preview");
    let pointer = POINT { x: initial.x + 61, y: initial.y + 44 };
    preview.move_to(pointer);
    let mut rect = RECT::default();
    unsafe { GetWindowRect(preview.0, &mut rect).unwrap(); }
    assert_eq!((rect.left, rect.top), (pointer.x + 10, pointer.y + 12));
    assert_eq!((rect.right - rect.left, rect.bottom - rect.top), (216, 34));
}
