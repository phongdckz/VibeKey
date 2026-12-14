//! Renders the VibeKey logo (the same code the tray uses) into
//! `assets/vibekey.ico` and, optionally, a preview sheet.
//!
//!     cargo run -p vibekey --example make_icon -- crates/vibekey/assets/vibekey.ico [preview.png]
//!
//! The .ico is a checked-in build input; run this again only after changing
//! `draw_logo` in `src/gfx.rs`.

#[cfg(windows)]
#[allow(dead_code)]
#[path = "../src/gfx.rs"]
mod gfx;

#[cfg(windows)]
fn main() {
    use gfx::*;
    use std::ptr::null_mut;
    use windows_sys::Win32::Graphics::GdiPlus::*;
    use windows_sys::core::GUID;

    const PNG_ENCODER: GUID = GUID {
        data1: 0x557C_F406,
        data2: 0x1A04,
        data3: 0x11D3,
        data4: [0x9A, 0x73, 0x00, 0x00, 0xF8, 0x1E, 0xF3, 0x2E],
    };
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }
    fn save_png(img: *mut GpImage, path: &std::path::Path) -> bool {
        let w = wide(&path.display().to_string());
        unsafe { GdipSaveImageToFile(img, w.as_ptr(), &PNG_ENCODER, std::ptr::null()) == 0 }
    }

    let mut args = std::env::args().skip(1);
    let ico_path = args.next().expect("usage: make_icon <out.ico> [preview.png]");
    let preview = args.next();

    let _gdi = Startup::new().expect("GDI+ failed to start");
    let gfx = Gfx::new();
    let tmp = std::env::temp_dir().join("vibekey_icon_tmp.png");

    // --- .ico: the Vietnamese (blue) logo at every size Windows asks for.
    let sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256];
    let mut images: Vec<(i32, Vec<u8>)> = Vec::new();
    for &size in &sizes {
        let bmp = render_logo(size, true, &gfx, false);
        assert!(!bmp.is_null(), "render {size} failed");
        assert!(save_png(bmp as *mut GpImage, &tmp), "PNG save failed");
        unsafe { GdipDisposeImage(bmp as *mut GpImage) };
        images.push((size, std::fs::read(&tmp).expect("read png")));
    }
    let mut ico: Vec<u8> = Vec::new();
    ico.extend_from_slice(&[0, 0, 1, 0]);
    ico.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len();
    for (size, data) in &images {
        let dim = if *size >= 256 { 0u8 } else { *size as u8 };
        ico.extend_from_slice(&[dim, dim, 0, 0]);
        ico.extend_from_slice(&1u16.to_le_bytes()); // planes
        ico.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        ico.extend_from_slice(&(data.len() as u32).to_le_bytes());
        ico.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += data.len();
    }
    for (_, data) in &images {
        ico.extend_from_slice(data);
    }
    std::fs::write(&ico_path, &ico).expect("write ico");
    println!("wrote {ico_path} ({} bytes, {} images)", ico.len(), images.len());

    // --- preview sheet: both modes on light and dark, native and magnified.
    if let Some(out) = preview {
        unsafe {
            let (w, h) = (1000, 560);
            let mut sheet: *mut GpBitmap = null_mut();
            GdipCreateBitmapFromScan0(w, h, 0, PIXEL_FORMAT_32BPP_ARGB, std::ptr::null(), &mut sheet);
            let mut g: *mut GpGraphics = null_mut();
            GdipGetImageGraphicsContext(sheet as *mut GpImage, &mut g);
            GdipSetInterpolationMode(g, InterpolationModeNearestNeighbor);
            GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
            for (panel, bg) in [(0, rgb(0xF3, 0xF3, 0xF3)), (1, rgb(0x20, 0x20, 0x20))] {
                let px = panel * 500;
                let mut brush: *mut GpSolidFill = null_mut();
                GdipCreateSolidFill(bg, &mut brush);
                GdipFillRectangleI(g, brush as *mut GpBrush, px, 0, 500, h);
                GdipDeleteBrush(brush as *mut GpBrush);
                for (row, vn) in [true, false].into_iter().enumerate() {
                    let y0 = 10 + row as i32 * 275;
                    // native sizes
                    let mut x = px + 10;
                    for size in [128, 48, 32, 24, 16] {
                        let b = render_logo(size, vn, &gfx, false);
                        GdipDrawImageRectI(g, b as *mut GpImage, x, y0, size, size);
                        GdipDisposeImage(b as *mut GpImage);
                        x += size + 14;
                    }
                    // small sizes magnified without smoothing, to judge the pixels
                    let mut x = px + 10;
                    for (size, zoom) in [(16, 6), (24, 4), (32, 3)] {
                        let b = render_logo(size, vn, &gfx, false);
                        GdipDrawImageRectI(g, b as *mut GpImage, x, y0 + 140, size * zoom, size * zoom);
                        GdipDisposeImage(b as *mut GpImage);
                        x += size * zoom + 14;
                    }
                }
            }
            GdipDeleteGraphics(g);
            assert!(save_png(sheet as *mut GpImage, std::path::Path::new(&out)), "sheet save failed");
            GdipDisposeImage(sheet as *mut GpImage);
            println!("wrote preview {out}");
        }
    }
    let _ = std::fs::remove_file(&tmp);
}

#[cfg(not(windows))]
fn main() {}
