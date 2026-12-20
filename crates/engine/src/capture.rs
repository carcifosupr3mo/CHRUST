//! Window screenshots for the self-test (`PrintWindow` with full-content rendering).

use crate::EngineError;
use std::path::Path;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use wry::raw_window_handle::{HasWindowHandle, RawWindowHandle};

const PW_CLIENTONLY_RENDERFULLCONTENT: u32 = 0x1 | 0x2;

/// Raw HWND of a window handle provider.
pub fn hwnd_of(w: &impl HasWindowHandle) -> Result<isize, EngineError> {
    let h = w
        .window_handle()
        .map_err(|e| EngineError::Capture(e.to_string()))?;
    match h.as_raw() {
        RawWindowHandle::Win32(h) => Ok(h.hwnd.get()),
        _ => Err(EngineError::Capture("not a Win32 window".into())),
    }
}

/// Captures the client area of `hwnd` and writes it as PNG. Returns (width, height).
pub fn capture_window_png(hwnd: isize, out: &Path) -> Result<(u32, u32), EngineError> {
    let hwnd = HWND(hwnd as *mut core::ffi::c_void);
    let mut rc = RECT::default();
    // SAFETY: `hwnd` is the live main window; `rc` is a valid out pointer.
    unsafe { GetClientRect(hwnd, &mut rc) }.map_err(|e| EngineError::Capture(e.to_string()))?;
    let (w, h) = ((rc.right - rc.left).max(1), (rc.bottom - rc.top).max(1));

    // SAFETY: standard GDI sequence; every created object is released before returning.
    let pixels = unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bmp.into());
        let ok = PrintWindow(
            hwnd,
            mem,
            PRINT_WINDOW_FLAGS(PW_CLIENTONLY_RENDERFULLCONTENT),
        );
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let lines = GetDIBits(
            mem,
            bmp,
            0,
            h as u32,
            Some(buf.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        if !ok.as_bool() || lines == 0 {
            return Err(EngineError::Capture("PrintWindow/GetDIBits failed".into()));
        }
        buf
    };

    // BGRA -> RGBA, opaque.
    let mut rgba = pixels;
    for px in rgba.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
        px[3] = 255;
    }
    if let Some(dir) = out.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let file = std::fs::File::create(out).map_err(|e| EngineError::Capture(e.to_string()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc
        .write_header()
        .map_err(|e| EngineError::Capture(e.to_string()))?;
    writer
        .write_image_data(&rgba)
        .map_err(|e| EngineError::Capture(e.to_string()))?;
    Ok((w as u32, h as u32))
}
