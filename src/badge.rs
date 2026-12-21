use super::*;
use data::Meters;

// Render a mask at high resolution. Fit the visible ink, not the font's
// bounding box, so that even 100 fits inside a small notification icon.
pub unsafe fn pixels(meters: Meters, light: bool) -> [u32; 1024] {
    let value = meters.focus().map(|v| v as i32);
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
    let ink = |v: i32| {
        if light {
            light_color(v)
        } else {
            quota_color(v)
        }
    };
    let fill = value
        .map(ink)
        .unwrap_or(if light { 0x526077 } else { 0xb2bdce });
    let track = if light { 0x98a7ba } else { 0x68798e };
    // Reuse the desktop sweeps at tray resolution. The numeric value stays
    // unscaled on single-window accounts, with no second arc for missing data.
    let outer = meters
        .five
        .map(|v| smooth::Gauge::new(128, 60. / 128., 4. / 128., Some(v), fill));
    let inner = meters
        .week
        .filter(|_| meters.dual())
        .map(|v| smooth::Gauge::new(128, 48. / 128., 3.6 / 128., Some(v), ink(v as i32)));
    let (width, height) = match value {
        Some(100) if meters.dual() => (18, 10),
        Some(0..=9) if meters.dual() => (10, 13),
        Some(_) if meters.dual() => (17, 12),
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
                let mut channels = [0u32; 3];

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
                        let arc = if let Some(rim) = outer.as_ref() {
                            inner
                                .as_ref()
                                .filter(|_| radius2 < 54. * 54.)
                                .unwrap_or(rim)
                                .sample(dx, dy, track)
                        } else {
                            (radius2 >= 56. * 56.).then_some((fill, 255))
                        };
                        let (rgb, alpha) = if let Some(p) = arc {
                            p
                        } else {
                            let a = 64 - width * 2;
                            let b = 64 - height * 2;
                            if !(a..a + 4 * width).contains(&u) || !(b..b + 4 * height).contains(&v)
                            {
                                continue;
                            }
                            let sx = l + (u - a) * (right - l) / (4 * width);
                            let sy = t + (v - b) * (bottom - t) / (4 * height);
                            (fill, src[sy * 256 + sx] & 255)
                        };
                        total += alpha;
                        for (channel, shift) in channels.iter_mut().zip([16, 8, 0]) {
                            *channel += ((rgb >> shift) & 255) * alpha;
                        }
                    }
                }
                let [r, g, b] = channels.map(|c| (c + 2040) / 4080);
                out[y * 32 + x] = (((total + 8) / 16) << 24) | (r << 16) | (g << 8) | b;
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
pub unsafe fn icon(meters: Meters) -> HICON {
    let data = pixels(meters, SYSTEM_LIGHT.load(Relaxed));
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
        let weekly = |n| Meters {
            five: None,
            week: Some(n),
        };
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
                let data = pixels(weekly(num), light);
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
            let h = icon(weekly(v));
            assert!(!h.is_null());
            DestroyIcon(h);
            for light in [false, true] {
                let pic = pixels(weekly(v), light);
                assert_ne!(pic, pixels(Meters::default(), light));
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
#[test]
fn short_and_weekly_tray_meters() {
    unsafe {
        for light in [false, true] {
            let meters = |five, week| Meters {
                five: Some(five),
                week: Some(week),
            };
            let pair = pixels(meters(32, 78), light);
            assert!(pair[31 * 32 + 16] >> 24 < 200);
            assert!(pair[28 * 32 + 16] >> 24 > 225);
            assert!(pair[16 * 32 + 31] >> 24 > 225);
            let opposite = pixels(meters(100, 0), light);
            assert!(opposite[31 * 32 + 16] >> 24 > 225);
            assert!(opposite[28 * 32 + 16] >> 24 < 200);
            let short = pixels(
                Meters {
                    five: Some(32),
                    week: None,
                },
                light,
            );
            assert_eq!(short[28 * 32 + 16], 0);
            let mut seen = std::collections::HashSet::new();
            for n in 0..=100 {
                let pix = pixels(meters(n, 78), light);
                let center = pix
                    .chunks_exact(32)
                    .skip(10)
                    .take(12)
                    .flat_map(|row| row[7..25].iter().map(|p| p >> 24))
                    .collect::<Vec<_>>();
                assert!(center.iter().any(|&a| a > 128));
                assert!(seen.insert(center));
            }
            let handle = icon(meters(32, 78));
            assert!(!handle.is_null());
            DestroyIcon(handle);
        }
    }
}
