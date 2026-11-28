use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Graphics::Gdi::HDC;

#[repr(C)]
struct GdiplusStartupInput {
    gdiplus_version: u32,
    debug_event_callback: usize,
    suppress_background_thread: i32,
    suppress_external_codecs: i32,
}

#[link(name = "gdiplus")]
extern "system" {
    fn GdiplusStartup(token: *mut usize, input: *const GdiplusStartupInput, output: *mut c_void) -> i32;
    fn GdiplusShutdown(token: usize);
    fn GdipCreateFromHDC(hdc: HDC, graphics: *mut *mut c_void) -> i32;
    fn GdipDeleteGraphics(graphics: *mut c_void) -> i32;
    fn GdipSetSmoothingMode(graphics: *mut c_void, mode: i32) -> i32;
    fn GdipSetPixelOffsetMode(graphics: *mut c_void, mode: i32) -> i32;
    fn GdipCreateSolidFill(color: u32, brush: *mut *mut c_void) -> i32;
    fn GdipDeleteBrush(brush: *mut c_void) -> i32;
    fn GdipCreatePen1(color: u32, width: f32, unit: i32, pen: *mut *mut c_void) -> i32;
    fn GdipSetPenStartCap(pen: *mut c_void, cap: i32) -> i32;
    fn GdipSetPenEndCap(pen: *mut c_void, cap: i32) -> i32;
    fn GdipDeletePen(pen: *mut c_void) -> i32;
    fn GdipCreatePath(fill_mode: i32, path: *mut *mut c_void) -> i32;
    fn GdipDeletePath(path: *mut c_void) -> i32;
    fn GdipAddPathArc(path: *mut c_void, x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32) -> i32;
    fn GdipClosePathFigure(path: *mut c_void) -> i32;
    fn GdipFillPath(graphics: *mut c_void, brush: *mut c_void, path: *mut c_void) -> i32;
    fn GdipDrawPath(graphics: *mut c_void, pen: *mut c_void, path: *mut c_void) -> i32;
    fn GdipFillEllipse(graphics: *mut c_void, brush: *mut c_void, x: f32, y: f32, w: f32, h: f32) -> i32;
    fn GdipDrawEllipse(graphics: *mut c_void, pen: *mut c_void, x: f32, y: f32, w: f32, h: f32) -> i32;
    fn GdipDrawLine(graphics: *mut c_void, pen: *mut c_void, x1: f32, y1: f32, x2: f32, y2: f32) -> i32;
}

pub struct GdiPlusToken(usize);

impl GdiPlusToken {
    pub fn startup() -> Self {
        let mut token = 0usize;
        let input = GdiplusStartupInput {
            gdiplus_version: 1,
            debug_event_callback: 0,
            suppress_background_thread: 0,
            suppress_external_codecs: 0,
        };
        unsafe { GdiplusStartup(&mut token, &input, null_mut()); }
        Self(token)
    }
}

impl Drop for GdiPlusToken {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe { GdiplusShutdown(self.0); }
        }
    }
}

/// Đổi màu GDI (0x00BBGGRR) sang ARGB của GDI+ (0xAARRGGBB)
pub const fn to_argb(bgr: u32, alpha: u8) -> u32 {
    let r = bgr & 0xFF;
    let g = (bgr >> 8) & 0xFF;
    let b = (bgr >> 16) & 0xFF;
    ((alpha as u32) << 24) | (r << 16) | (g << 8) | b
}

pub struct Graphics(*mut c_void);

impl Graphics {
    pub unsafe fn from_hdc(hdc: HDC) -> Self {
        let mut g = null_mut();
        GdipCreateFromHDC(hdc, &mut g);
        GdipSetSmoothingMode(g, 4);   // SmoothingModeAntiAlias
        GdipSetPixelOffsetMode(g, 2); // PixelOffsetModeHighQuality
        Self(g)
    }

    unsafe fn round_path(x: f32, y: f32, w: f32, h: f32, rad: f32) -> *mut c_void {
        let mut p = null_mut();
        GdipCreatePath(0, &mut p);
        let d = (rad * 2.0).min(w).min(h).max(1.0);
        GdipAddPathArc(p, x, y, d, d, 180.0, 90.0);
        GdipAddPathArc(p, x + w - d, y, d, d, 270.0, 90.0);
        GdipAddPathArc(p, x + w - d, y + h - d, d, d, 0.0, 90.0);
        GdipAddPathArc(p, x, y + h - d, d, d, 90.0, 90.0);
        GdipClosePathFigure(p);
        p
    }

    pub unsafe fn fill_round(&self, x: f32, y: f32, w: f32, h: f32, rad: f32, bgr: u32, alpha: u8) {
        let path = Self::round_path(x, y, w, h, rad);
        let mut br = null_mut();
        GdipCreateSolidFill(to_argb(bgr, alpha), &mut br);
        GdipFillPath(self.0, br, path);
        GdipDeleteBrush(br);
        GdipDeletePath(path);
    }

    pub unsafe fn draw_round(&self, x: f32, y: f32, w: f32, h: f32, rad: f32, bgr: u32, width: f32) {
        let path = Self::round_path(x + 0.5, y + 0.5, w - 1.0, h - 1.0, rad);
        let mut pen = null_mut();
        GdipCreatePen1(to_argb(bgr, 255), width, 2, &mut pen);
        GdipDrawPath(self.0, pen, path);
        GdipDeletePen(pen);
        GdipDeletePath(path);
    }

    pub unsafe fn fill_circle(&self, cx: f32, cy: f32, r: f32, bgr: u32, alpha: u8) {
        let mut br = null_mut();
        GdipCreateSolidFill(to_argb(bgr, alpha), &mut br);
        GdipFillEllipse(self.0, br, cx - r, cy - r, r * 2.0, r * 2.0);
        GdipDeleteBrush(br);
    }

    pub unsafe fn draw_circle(&self, cx: f32, cy: f32, r: f32, bgr: u32, width: f32) {
        let mut pen = null_mut();
        GdipCreatePen1(to_argb(bgr, 255), width, 2, &mut pen);
        GdipDrawEllipse(self.0, pen, cx - r, cy - r, r * 2.0, r * 2.0);
        GdipDeletePen(pen);
    }

    pub unsafe fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32, bgr: u32, width: f32) {
        let mut pen = null_mut();
        GdipCreatePen1(to_argb(bgr, 255), width, 2, &mut pen);
        GdipSetPenStartCap(pen, 2); // LineCapRound
        GdipSetPenEndCap(pen, 2);
        GdipDrawLine(self.0, pen, x1, y1, x2, y2);
        GdipDeletePen(pen);
    }
}

impl Drop for Graphics {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { GdipDeleteGraphics(self.0); }
        }
    }
}

#[allow(dead_code)]
fn _unused() {
    let _ = null::<c_void>();
}