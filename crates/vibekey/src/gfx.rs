//! Thin wrapper over the GDI+ flat API: anti-aliased rounded shapes and text.
//! GDI+ ships with Windows, so this adds nothing to the download size.

use std::cell::RefCell;
use std::ptr::null_mut;
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::Graphics::GdiPlus::*;
use windows_sys::Win32::UI::WindowsAndMessaging::HICON;

/// GDI+ PixelFormat32bppPARGB
const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E_200B;
/// GDI+ PixelFormat32bppARGB
#[allow(dead_code)]
pub const PIXEL_FORMAT_32BPP_ARGB: i32 = 0x0026_200A;

/// 0xAARRGGBB
pub type Color = u32;

pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
    0xFF00_0000 | ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}

pub const fn with_alpha(c: Color, a: u8) -> Color {
    (c & 0x00FF_FFFF) | ((a as u32) << 24)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Regular,
    Semibold,
}

/// Keeps GDI+ alive for the life of the program.
pub struct Startup(usize);

impl Startup {
    pub fn new() -> Option<Startup> {
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: 0,
            SuppressExternalCodecs: 0,
        };
        let mut token = 0usize;
        let mut out = GdiplusStartupOutput::default();
        let st = unsafe { GdiplusStartup(&mut token, &input, &mut out) };
        (st == 0).then_some(Startup(token))
    }
}

impl Drop for Startup {
    fn drop(&mut self) {
        unsafe { GdiplusShutdown(self.0) };
    }
}

/// Fonts and text format, created once per window.
pub struct Gfx {
    regular: *mut GpFontFamily,
    semibold: *mut GpFontFamily,
    fmt: *mut GpStringFormat,
    fonts: RefCell<Vec<(i32, Face, *mut GpFont)>>,
}

unsafe fn family(names: &[&str]) -> *mut GpFontFamily {
    for n in names {
        let w = wide(n);
        let mut f: *mut GpFontFamily = null_mut();
        if unsafe { GdipCreateFontFamilyFromName(w.as_ptr(), null_mut(), &mut f) } == 0 && !f.is_null() {
            return f;
        }
    }
    null_mut()
}

impl Gfx {
    pub fn new() -> Gfx {
        unsafe {
            let regular = family(&["Segoe UI Variable Text", "Segoe UI", "Arial"]);
            let semibold = family(&["Segoe UI Semibold", "Segoe UI Variable Text", "Segoe UI", "Arial"]);
            let mut fmt: *mut GpStringFormat = null_mut();
            GdipCreateStringFormat(StringFormatFlagsNoWrap, 0, &mut fmt);
            GdipSetStringFormatTrimming(fmt, StringTrimmingEllipsisCharacter);
            Gfx {
                regular,
                semibold,
                fmt,
                fonts: RefCell::new(Vec::new()),
            }
        }
    }

    fn font(&self, size_px: f32, face: Face) -> *mut GpFont {
        let key = (size_px * 10.0) as i32;
        let mut cache = self.fonts.borrow_mut();
        if let Some((_, _, f)) = cache.iter().find(|(k, fc, _)| *k == key && *fc == face) {
            return *f;
        }
        let fam = if face == Face::Semibold { self.semibold } else { self.regular };
        let mut font: *mut GpFont = null_mut();
        unsafe { GdipCreateFont(fam, size_px, 0, UnitPixel, &mut font) };
        cache.push((key, face, font));
        font
    }
}

impl Drop for Gfx {
    fn drop(&mut self) {
        unsafe {
            for (_, _, f) in self.fonts.borrow().iter() {
                GdipDeleteFont(*f);
            }
            GdipDeleteStringFormat(self.fmt);
            GdipDeleteFontFamily(self.regular);
            GdipDeleteFontFamily(self.semibold);
        }
    }
}

/// Drawing surface. All coordinates are device pixels.
pub struct Canvas<'a> {
    g: *mut GpGraphics,
    gfx: &'a Gfx,
    owned: bool,
}

impl<'a> Canvas<'a> {
    pub fn from_hdc(hdc: HDC, gfx: &'a Gfx) -> Option<Canvas<'a>> {
        let mut g: *mut GpGraphics = null_mut();
        if unsafe { GdipCreateFromHDC(hdc, &mut g) } != 0 || g.is_null() {
            return None;
        }
        unsafe {
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
            GdipSetTextRenderingHint(g, TextRenderingHintClearTypeGridFit);
        }
        Some(Canvas { g, gfx, owned: true })
    }

    pub fn clear(&self, c: Color) {
        unsafe { GdipGraphicsClear(self.g, c) };
    }

    unsafe fn round_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut GpPath {
        unsafe {
            let mut p: *mut GpPath = null_mut();
            GdipCreatePath(FillModeAlternate, &mut p);
            let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
            if r < 0.5 {
                GdipAddPathLine(p, x, y, x + w, y);
                GdipAddPathLine(p, x + w, y, x + w, y + h);
                GdipAddPathLine(p, x + w, y + h, x, y + h);
            } else {
                let d = r * 2.0;
                GdipAddPathArc(p, x, y, d, d, 180.0, 90.0);
                GdipAddPathArc(p, x + w - d, y, d, d, 270.0, 90.0);
                GdipAddPathArc(p, x + w - d, y + h - d, d, d, 0.0, 90.0);
                GdipAddPathArc(p, x, y + h - d, d, d, 90.0, 90.0);
            }
            GdipClosePathFigure(p);
            p
        }
    }

    pub fn fill_round(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Color) {
        unsafe {
            let p = Self::round_path(x, y, w, h, r);
            let mut b: *mut GpSolidFill = null_mut();
            GdipCreateSolidFill(c, &mut b);
            GdipFillPath(self.g, b as *mut GpBrush, p);
            GdipDeleteBrush(b as *mut GpBrush);
            GdipDeletePath(p);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stroke_round(&self, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, c: Color) {
        unsafe {
            let half = width / 2.0;
            let p = Self::round_path(x + half, y + half, w - width, h - width, r - half);
            let mut pen: *mut GpPen = null_mut();
            GdipCreatePen1(c, width, UnitPixel, &mut pen);
            GdipSetPenLineJoin(pen, LineJoinRound);
            GdipDrawPath(self.g, pen, p);
            GdipDeletePen(pen);
            GdipDeletePath(p);
        }
    }

    /// Open polyline with round caps and joins.
    pub fn polyline(&self, pts: &[(f32, f32)], width: f32, c: Color) {
        let points: Vec<PointF> = pts.iter().map(|&(x, y)| PointF { X: x, Y: y }).collect();
        unsafe {
            let mut pen: *mut GpPen = null_mut();
            GdipCreatePen1(c, width, UnitPixel, &mut pen);
            GdipSetPenLineCap197819(pen, LineCapRound, LineCapRound, 0);
            GdipSetPenLineJoin(pen, LineJoinRound);
            GdipDrawLines(self.g, pen, points.as_ptr(), points.len() as i32);
            GdipDeletePen(pen);
        }
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, r: f32, c: Color) {
        unsafe {
            let mut b: *mut GpSolidFill = null_mut();
            GdipCreateSolidFill(c, &mut b);
            GdipFillEllipse(self.g, b as *mut GpBrush, cx - r, cy - r, r * 2.0, r * 2.0);
            GdipDeleteBrush(b as *mut GpBrush);
        }
    }

    pub fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, c: Color) {
        unsafe {
            let mut pen: *mut GpPen = null_mut();
            GdipCreatePen1(c, width, UnitPixel, &mut pen);
            GdipDrawLine(self.g, pen, x1, y1, x2, y2);
            GdipDeletePen(pen);
        }
    }

    /// Draw `s` inside the box, vertically centred.
    #[allow(clippy::too_many_arguments)]
    pub fn text(&self, s: &str, x: f32, y: f32, w: f32, h: f32, size_px: f32, face: Face, c: Color, align: Align) {
        unsafe {
            // Whole-pixel sizes keep glyph edges crisp at fractional DPI scales.
            let font = self.gfx.font(size_px.round(), face);
            let w16 = wide(s);
            let rect = RectF { X: x, Y: y, Width: w, Height: h };
            GdipSetStringFormatAlign(
                self.gfx.fmt,
                match align {
                    Align::Left => StringAlignmentNear,
                    Align::Center => StringAlignmentCenter,
                    Align::Right => StringAlignmentFar,
                },
            );
            GdipSetStringFormatLineAlign(self.gfx.fmt, StringAlignmentCenter);
            let mut b: *mut GpSolidFill = null_mut();
            GdipCreateSolidFill(c, &mut b);
            GdipDrawString(self.g, w16.as_ptr(), (w16.len() - 1) as i32, font, &rect, self.gfx.fmt, b as *const GpBrush);
            GdipDeleteBrush(b as *mut GpBrush);
        }
    }

    /// Draw the VibeKey logo at (x, y) in a `size` square.
    pub fn logo(&self, x: f32, y: f32, size: f32, vietnamese: bool) {
        unsafe { GdipTranslateWorldTransform(self.g, x, y, MatrixOrderPrepend) };
        draw_logo(self, size, vietnamese);
        unsafe { GdipResetWorldTransform(self.g) };
    }
}

impl Drop for Canvas<'_> {
    fn drop(&mut self) {
        if self.owned {
            unsafe { GdipDeleteGraphics(self.g) };
        }
    }
}

// ---------------------------------------------------------------------------
// The VibeKey logo. One drawing routine serves the tray icon, the window icon
// and (through the `make_icon` example) the .ico embedded in the exe.

const LOGO_BLUE: Color = rgb(0x0F, 0x6C, 0xBD);
const LOGO_SLATE: Color = rgb(0x5C, 0x64, 0x70);
const LOGO_MARK: Color = rgb(0xFF, 0xC8, 0x3D);
const LOGO_WHITE: Color = rgb(0xFF, 0xFF, 0xFF);

/// Draw the logo into a `size` x `size` square.
///
/// Vietnamese: a white V under an amber tone mark on blue.
/// English: a white E on slate grey, without the mark.
pub fn draw_logo(cv: &Canvas, size: f32, vietnamese: bool) {
    let s = size;
    let p = |x: f32, y: f32| (x * s, y * s);
    cv.fill_round(0.0, 0.0, s, s, s * 0.22, if vietnamese { LOGO_BLUE } else { LOGO_SLATE });
    // Thinner strokes would fill in at 16 px, so the weight has a floor.
    let stroke = (s * 0.16).max(2.4);
    if vietnamese {
        cv.polyline(&[p(0.21, 0.39), p(0.50, 0.86), p(0.79, 0.39)], stroke, LOGO_WHITE);
        cv.polyline(&[p(0.56, 0.25), p(0.70, 0.13)], (s * 0.1).max(1.8), LOGO_MARK);
    } else {
        let bar = (s * 0.14).max(2.2);
        cv.polyline(&[p(0.70, 0.25), p(0.33, 0.25), p(0.33, 0.75), p(0.70, 0.75)], bar, LOGO_WHITE);
        cv.polyline(&[p(0.33, 0.50), p(0.63, 0.50)], bar, LOGO_WHITE);
    }
}

/// Render the logo to a 32-bit bitmap (caller disposes it with `GdipDisposeImage`).
/// `premultiplied` selects the pixel format: icons need PARGB, PNG files ARGB.
pub fn render_logo(size: i32, vietnamese: bool, gfx: &Gfx, premultiplied: bool) -> *mut GpBitmap {
    unsafe {
        let format = if premultiplied { PIXEL_FORMAT_32BPP_PARGB } else { PIXEL_FORMAT_32BPP_ARGB };
        let mut bmp: *mut GpBitmap = null_mut();
        if GdipCreateBitmapFromScan0(size, size, 0, format, std::ptr::null(), &mut bmp) != 0 {
            return null_mut();
        }
        let mut g: *mut GpGraphics = null_mut();
        GdipGetImageGraphicsContext(bmp as *mut GpImage, &mut g);
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
        let cv = Canvas { g, gfx, owned: true };
        draw_logo(&cv, size as f32, vietnamese);
        drop(cv);
        bmp
    }
}

/// The tray / window icon for the current mode.
pub fn make_icon(size: i32, vietnamese: bool, gfx: &Gfx) -> HICON {
    unsafe {
        let bmp = render_logo(size, vietnamese, gfx, true);
        if bmp.is_null() {
            return null_mut();
        }
        let mut icon: HICON = null_mut();
        GdipCreateHICONFromBitmap(bmp, &mut icon);
        GdipDisposeImage(bmp as *mut GpImage);
        icon
    }
}
