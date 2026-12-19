use super::*;

// Render a mask at high resolution. Fit the visible ink, not the font's
// bounding box, so that even 100 fits inside a small notification icon.
pub unsafe fn pixels(value: Option<i32>, light: bool) -> [u32; 1024] {
    let mut info: BITMAPINFO = zeroed();
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: 40,
        biWidth: 256,
        biHeight: -160,
        biPlanes: 1,
        biBitCount: 32,
        ..zeroed()
    };
    let mut bits = null_mut();
    let dc = CreateCompatibleDC(null_mut());
    let bm = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    let mut out = [0u32; 1024];
    if bm.is_null() {
        DeleteDC(dc);
        return out;
    }
    let prev = SelectObject(dc, bm);
    PatBlt(dc, 0, 0, 256, 160, BLACKNESS);
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, 0xffffff);
    let font = CreateFontW(-120, 0, 0, 0, 800, 0, 0, 0, 1, 0, 0, 4, 0, w!("Segoe UI"));
    let old_font = SelectObject(dc, font);
    let label = value.map(|n| n.to_string()).unwrap_or("-".into());
    let mut txt: Vec<_> = label.encode_utf16().collect();
    let mut r = RECT {
        left: 0,
        top: 0,
        right: 256,
        bottom: 160,
    };
    DrawTextW(
        dc,
        txt.as_mut_ptr(),
        txt.len() as i32,
        &mut r,
        DT_SINGLELINE | DT_CENTER | DT_VCENTER,
    );
    GdiFlush();
    let src = std::slice::from_raw_parts(bits as *const u32, 256 * 160);
    let (mut l, mut t, mut right, mut bottom) = (256usize, 160usize, 0usize, 0usize);
    for (i, p) in src.iter().enumerate() {
        if p & 255 > 20 {
            l = l.min(i % 256);
            t = t.min(i / 256);
            right = right.max(i % 256 + 1);
            bottom = bottom.max(i / 256 + 1);
        }
    }
    let fill = if let Some(v) = value {
        if light {
            light_color(v)
        } else {
            quota_color(v)
        }
    } else if light {
        0x526077
    } else {
        0xb2bdce
    };
    // The ring and numerals share a colour. Leave the rest transparent.
    let (width, height) = match value {
        None => (10, 3),
        Some(100) => (22, 12),
        Some(1) => (8, 16),
        Some(0..=9) => (12, 16),
        _ => (20, 14),
    };
    if right > l && bottom > t {
        for y in 0..32usize {
            for x in 0..32usize {
                let mut total = 0u32;

                for j in 0..4 {
                    for i in 0..4 {
                        let u = x * 4 + i;
                        let v = y * 4 + j;
                        let dx = u as f32 - 63.5;
                        let dy = v as f32 - 63.5;
                        let radius2 = dx * dx + dy * dy;
                        if radius2 > 64. * 64. {
                            continue;
                        }
                        if radius2 >= 56. * 56. {
                            total += 255;
                            continue;
                        }
                        let a = 64 - width * 2;
                        let b = 64 - height * 2;
                        if (a..a + 4 * width).contains(&u) && (b..b + 4 * height).contains(&v) {
                            let sx = l + (u - a) * (right - l) / (4 * width);
                            let sy = t + (v - b) * (bottom - t) / (4 * height);
                            total += src[sy * 256 + sx] & 255;
                        }
                    }
                }
                let channel =
                    |shift: u32| ((((fill >> shift) & 255) * total + 2040) / 4080) << shift;
                out[y * 32 + x] =
                    (((total + 8) / 16) << 24) | channel(16) | channel(8) | channel(0);
            }
        }
    }
    SelectObject(dc, old_font);
    DeleteObject(font);
    SelectObject(dc, prev);
    DeleteObject(bm);
    DeleteDC(dc);
    out
}
pub unsafe fn icon(value: Option<i32>) -> HICON {
    let data = pixels(value, SYSTEM_LIGHT.load(Relaxed));
    let mut info: BITMAPINFO = zeroed();
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: 40,
        biWidth: 32,
        biHeight: -32,
        biPlanes: 1,
        biBitCount: 32,
        ..zeroed()
    };
    let mut bits = null_mut();
    let bm = CreateDIBSection(null_mut(), &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if bm.is_null() {
        return null_mut();
    }
    std::ptr::copy_nonoverlapping(data.as_ptr(), bits as *mut u32, 1024);
    let mask = CreateBitmap(32, 32, 1, 1, [0u8; 128].as_ptr() as _);
    let details = ICONINFO {
        fIcon: 1,
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask,
        hbmColor: bm,
    };
    let handle = CreateIconIndirect(&details);
    DeleteObject(bm);
    DeleteObject(mask);
    handle
}
#[test]
fn numeric_badges() {
    unsafe {
        let mut sheet = vec![0u8; 54 + 200 * 80 * 4];
        sheet[..2].copy_from_slice(b"BM");
        for (i, v) in [
            (2, 64054u32),
            (10, 54),
            (14, 40),
            (18, 200),
            (22, 80),
            (26, 0x200001),
        ] {
            sheet[i..i + 4].copy_from_slice(&v.to_le_bytes());
        }
        for light in [false, true] {
            let mut seen = std::collections::HashSet::new();
            for num in 0..=100 {
                let data = pixels(Some(num), light);
                assert_eq!(data[0], 0);
                assert_eq!(data[3 * 32 + 16], 0);
                assert!(data[16] >> 24 > 200);
                let center: Vec<_> = data
                    .chunks_exact(32)
                    .skip(8)
                    .take(16)
                    .flat_map(|r| r[5..27].iter().map(|p| p >> 24))
                    .collect();
                assert!(center.iter().any(|a| *a > 128));
                assert!(seen.insert(center));
            }
        }
        for (i, v) in [100, 75, 50, 10, 1].into_iter().enumerate() {
            let h = icon(Some(v));
            assert!(!h.is_null());
            DestroyIcon(h);
            for light in [false, true] {
                let pic = pixels(Some(v), light);
                assert_ne!(pic, pixels(None, light));
                for (j, p) in pic.iter().enumerate() {
                    let x = 4 + 40 * i + j % 32;
                    let y = 4 + 40 * light as usize + j / 32;
                    let start = 54 + 4 * ((79 - y) * 200 + x);
                    let bg = if light { 245 } else { 26 };
                    let c = (p & 0xffffff) + ((255 - (p >> 24)) * bg / 255) * 0x10101;
                    sheet[start..start + 4].copy_from_slice(&(c | 0xff000000).to_le_bytes());
                }
            }
        }
        std::fs::write("badges.bmp", sheet).unwrap();
    }
}
