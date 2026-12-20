use super::*;
use windows_sys::Win32::Foundation::SIZE as Dimensions;

// Render at 4x on both axes, then average premultiplied samples.
// This covers the external silhouette too, unlike a binary window region.
pub unsafe fn pixels(dc: HDC, width: i32, height: i32, dpi: i32, detail: bool) -> Vec<u32> {
    render_pixels(dc, width, height, dpi, detail, |c| {
        if detail && slider::active() {
            slider::paint(c)
        } else {
            c.render(detail)
        }
    })
}
pub(super) unsafe fn render_pixels(
    dc: HDC,
    width: i32,
    height: i32,
    dpi: i32,
    detail: bool,
    paint: impl FnOnce(&Canvas),
) -> Vec<u32> {
    let factor = 4;
    let (w, h) = (width * factor, height * factor);
    let mut info: BITMAPINFO = zeroed();
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: 40,
        biWidth: w,
        biHeight: -h,
        biPlanes: 1,
        biBitCount: 32,
        ..zeroed()
    };
    let mut raw = null_mut();
    let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut raw, null_mut(), 0);
    if bitmap.is_null() {
        return Vec::new();
    }
    let old = SelectObject(dc, bitmap);
    let c = Canvas(dc, dpi * factor);
    paint(&c);
    GdiFlush();
    let src = std::slice::from_raw_parts(raw as *const u32, (w * h) as usize);
    let pal = palette();
    let state = DATA.lock().unwrap();
    let failed = FAILED.load(Relaxed)
        || state
            .as_ref()
            .is_some_and(|a| now() - a.updated > 600 || a.reset <= now());
    let accent = if failed {
        pal.warning
    } else {
        state
            .as_ref()
            .map_or(pal.dim, |a| display_color(a.pct as i32))
    };
    let ring = !detail && RING.load(Relaxed);
    let fraction = if failed {
        0.0
    } else {
        state
            .as_ref()
            .map_or(0.0, |a| a.pct.clamp(0, 100) as f32 / 100.0)
    };
    drop(state);
    let radius = w as f32 * 0.42;
    let stroke = w as f32 * 0.043;
    let sweep = std::f32::consts::TAU * fraction;
    let (sin, cos) = sweep.sin_cos();
    let light = LIGHT.load(Relaxed);
    let halo = if light { 0xffffff } else { 0x080d18 };
    let track = if light { 0x94a3b8 } else { 0x66758b };
    let outline = if light { 0xf5f8ff } else { 0x0c1420 };
    let step = (dpi / 32).clamp(2, 8);
    let offsets = [
        (-step, 0),
        (step, 0),
        (0, step),
        (0, -step),
        (-step / 2, -step / 2),
        (step / 2, -step / 2),
        (step / 2, step / 2),
        (-step / 2, step / 2),
    ];
    let r = if detail { c.px(11) } else { w / 2 };
    let mut out = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        for x in 0..width {
            let (mut red, mut green, mut blue, mut alpha) = (0u32, 0u32, 0u32, 0u32);
            for j in 0..factor {
                let v = y * factor + j;
                let dy = (2 * v + 1 - 2 * r).min(0) + (2 * v + 1 - 2 * (h - r)).max(0);
                for i in 0..factor {
                    let u = x * factor + i;
                    let dx = (2 * u + 1 - 2 * r).min(0) + (2 * u + 1 - 2 * (w - r)).max(0);
                    let d = dx * dx + dy * dy;
                    let p = src[(v * w + u) as usize];
                    if detail {
                        if d > 4 * r * r {
                            continue;
                        }
                        red += (p >> 16) & 255;
                        green += (p >> 8) & 255;
                        blue += p & 255;
                        alpha += 255;
                        continue;
                    }
                    // No opaque panel. The glyph has a narrow contrast keyline.
                    let (rgb, a) = if ring
                        && p == 0
                        && d as f32 > 4.0 * (radius - stroke - step as f32).powi(2)
                    {
                        let x = dx as f32 * 0.5;
                        let y = dy as f32 * 0.5;
                        let dist = ((d as f32).sqrt() * 0.5 - radius).abs();
                        if dist > stroke + step as f32 {
                            continue;
                        }
                        if dist > stroke {
                            (halo, 130)
                        } else {
                            // Clockwise from noon, with circular end caps.
                            let cap = |x: f32, y: f32| x * x + y * y <= stroke * stroke;
                            let filled = fraction > 0.0
                                && (fraction >= 1.0
                                    || x.atan2(-y).rem_euclid(std::f32::consts::TAU) <= sweep
                                    || cap(x, y + radius)
                                    || cap(x - radius * sin, y + radius * cos));
                            if filled {
                                (accent, 255)
                            } else {
                                (track, 155)
                            }
                        }
                    } else if p & 255 != 0 {
                        let shine = (((h - v) * 17) / h) as u32;
                        let ch = |s: u32| (((accent >> s) & 255) + shine).min(255) << s;
                        (ch(16) | ch(8) | ch(0), 255)
                    } else if p & 0xff00 != 0 {
                        if p & 0xff00 == 0xff00 {
                            (outline, 158)
                        } else {
                            (track, 141)
                        }
                    } else if p & 0xff0000 != 0 {
                        (accent, 255)
                    } else {
                        let edge = offsets.iter().any(|&(sx, sy)| {
                            let (xx, yy) = (u + sx, v + sy);
                            xx >= 0
                                && xx < w
                                && yy >= 0
                                && yy < h
                                && src[(yy * w + xx) as usize] != 0
                        });
                        if edge {
                            (halo, if ring || v < c.px(24) { 189 } else { 56 })
                        } else if ring || (u - w / 2).abs() < c.px(9) {
                            (0, 1)
                        } else {
                            continue;
                        }
                    };
                    red += (((rgb >> 16) & 255) * a + 127) / 255;
                    green += (((rgb >> 8) & 255) * a + 127) / 255;
                    blue += ((rgb & 255) * a + 127) / 255;
                    alpha += a;
                }
            }
            out.push(
                (((alpha + 8) / 16) << 24)
                    | (((red + 8) / 16) << 16)
                    | (((green + 8) / 16) << 8)
                    | ((blue + 8) / 16),
            );
        }
    }
    SelectObject(dc, old);
    DeleteObject(bitmap);
    out
}
pub unsafe fn draw(h: HWND, detail: bool) -> bool {
    let rect = bounds(h);
    let dims = Dimensions {
        cx: rect.right - rect.left,
        cy: rect.bottom - rect.top,
    };
    if dims.cx <= 0 || dims.cy <= 0 {
        return false;
    }
    let dpi = GetDpiForWindow(h) as i32;
    let dpi = if detail {
        dpi
    } else {
        (dpi * SIZE.load(Relaxed) + 50) / 100
    };
    let dc = CreateCompatibleDC(null_mut());
    let pixels = if !detail && PET.load(Relaxed) {
        dragon::compose(dc, dims.cx, dims.cy, dpi)
    } else {
        pixels(dc, dims.cx, dims.cy, dpi, detail)
    };
    let ok = present(h, dc, dims, &pixels);
    DeleteDC(dc);
    ok
}
pub(super) unsafe fn present(h: HWND, dc: HDC, dims: Dimensions, pixels: &[u32]) -> bool {
    if pixels.len() != (dims.cx * dims.cy) as usize {
        return false;
    }
    let mut info: BITMAPINFO = zeroed();
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: 40,
        biWidth: dims.cx,
        biHeight: -dims.cy,
        biPlanes: 1,
        biBitCount: 32,
        ..zeroed()
    };
    let mut raw = null_mut();
    let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut raw, null_mut(), 0);
    let mut ok = false;
    if !bitmap.is_null() && !pixels.is_empty() {
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), raw as *mut u32, pixels.len());
        let old = SelectObject(dc, bitmap);
        let blend = BLENDFUNCTION {
            BlendOp: 0,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: 1,
        };
        ok = UpdateLayeredWindow(
            h,
            null_mut(),
            null(),
            &dims,
            dc,
            &POINT { x: 0, y: 0 },
            0,
            &blend,
            ULW_ALPHA,
        ) != 0;
        SelectObject(dc, old);
    }
    DeleteObject(bitmap);
    ok
}
