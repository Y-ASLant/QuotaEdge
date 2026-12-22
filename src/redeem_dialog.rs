//! Keep native check/trackbar semantics and dialog keyboard navigation.
use super::*;
use windows_sys::Win32::UI::{
    Controls::{
        InitCommonControlsEx, ICC_BAR_CLASSES, INITCOMMONCONTROLSEX, TBM_SETPAGESIZE, TBM_SETPOS,
        TBM_SETRANGE, TBS_NOTICKS,
    },
    Input::KeyboardAndMouse::{
        EnableWindow, GetCapture, GetFocus, ReleaseCapture, SetCapture, SetFocus,
    },
    Shell::{DefSubclassProc, SetWindowSubclass},
};
const ENABLE: i32 = 101;
const TBM_GETPOS: u32 = WM_USER;
const MINUTES: i32 = 102;
const ON: isize = 1 << 16;
const WIDTH: i32 = 340;
const HEIGHT: i32 = 271;
const TRACK: i32 = WIDTH - 52;

fn template() -> Vec<u32> {
    let style = WS_POPUP | WS_CLIPCHILDREN | DS_SETFONT as u32;
    let mut d = vec![
        style as u16,
        (style >> 16) as u16,
        0,
        0,
        4,
        0,
        0,
        220,
        160,
        0,
        0,
    ];
    fn text(d: &mut Vec<u16>, s: &str) {
        d.extend(s.encode_utf16());
        d.push(0)
    }
    text(&mut d, "临期自动用卡");
    d.push(10);
    text(&mut d, "Microsoft YaHei UI");
    for (id, flags, title) in [
        (ENABLE, BS_AUTOCHECKBOX as u32, "自动使用重置卡"),
        (MINUTES, TBS_NOTICKS, "提前时间（分钟）"),
        (IDCANCEL, 0, "取消"),
        (IDOK, BS_DEFPUSHBUTTON as u32, "保存"),
    ] {
        if d.len() % 2 != 0 {
            d.push(0);
        }
        let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | flags;
        d.extend([
            style as u16,
            (style >> 16) as u16,
            0,
            0,
            0,
            0,
            1,
            1,
            id as u16,
        ]);
        if id == MINUTES {
            text(&mut d, "msctls_trackbar32")
        } else {
            d.extend([0xffff, 0x80])
        }
        text(&mut d, title);
        d.push(0);
    }
    if d.len() % 2 != 0 {
        d.push(0)
    }
    d.chunks_exact(2)
        .map(|p| p[0] as u32 | (p[1] as u32) << 16)
        .collect()
}
unsafe fn minutes(h: HWND) -> u32 {
    SendDlgItemMessageW(h, MINUTES, TBM_GETPOS, 0, 0) as u32
}
unsafe fn enabled(h: HWND) -> bool {
    SendDlgItemMessageW(h, ENABLE, BM_GETCHECK, 0, 0) == 1
}
// Reserve the first quarter of the track for one-minute choices.
// The rest snaps to five minutes. Arrow keys always move one minute.
fn fraction(m: u32) -> f64 {
    if m <= 60 {
        m.saturating_sub(1) as f64 / 236.
    } else {
        0.25 + (m - 60) as f64 / 880.
    }
}
fn value(f: f64) -> u32 {
    let f = f.clamp(0., 1.);
    if f <= 0.25 {
        1 + (f * 236.).round() as u32
    } else {
        60 + 5 * ((f - 0.25) * 176.).round() as u32
    }
}
fn preview(on: bool, m: u32) -> String {
    if !on {
        return "已关闭，重置卡由你手动使用".into();
    }
    let at = now();
    let d = DATA.lock().unwrap();
    match d
        .as_ref()
        .and_then(|u| u.cards.target.map(|c| (c, u.cards.prefs.skipped)))
    {
        Some((c, skip)) if c.expires == skip => "本次已跳过，设置从下一张卡生效".into(),
        Some((c, _)) if c.expires > at => {
            let due = c.expires - i64::from(m) * 60;
            if due <= at {
                "已进入用卡时段，保存后先弹窗提醒".into()
            } else {
                format!("下次计划用卡     {}", local(due))
            }
        }
        _ => "暂无可自动使用的限时重置卡".into(),
    }
}
unsafe fn paint(h: HWND, id: i32) {
    let mut ps = zeroed();
    let dest = BeginPaint(h, &mut ps);
    let mut r = zeroed();
    GetClientRect(h, &mut r);
    let zoom = if id == MINUTES || id == ENABLE { 3 } else { 1 };
    let dc = CreateCompatibleDC(dest);
    let bitmap = CreateCompatibleBitmap(dest, r.right * zoom, r.bottom * zoom);
    if !dc.is_null() && !bitmap.is_null() {
        let old = SelectObject(dc, bitmap);
        let c = Canvas(dc, GetDpiForWindow(h) as i32 * zoom);
        let p = palette();
        let accent = if LIGHT.load(Relaxed) {
            0x1264ce
        } else {
            0x3379db
        };
        let bg = CreateSolidBrush(color(p.bg));
        FillRect(
            dc,
            &RECT {
                right: r.right * zoom,
                bottom: r.bottom * zoom,
                ..zeroed()
            },
            bg,
        );
        DeleteObject(bg);
        SetBkMode(dc, TRANSPARENT as i32);
        let parent = if id == 0 { h } else { GetParent(h) };
        let on = enabled(parent);
        let m = minutes(parent);
        let focus = GetFocus() == h;
        match id {
            0 => {
                c.rect(0, 0, WIDTH, HEIGHT, 24, p.border);
                c.rect(1, 1, WIDTH - 2, HEIGHT - 2, 22, p.bg);
                c.text(19, 16, 246, 16, 700, p.ink, DT_LEFT, "临期自动用卡");
                c.rect(19, 54, 302, 1, 0, p.line);
                c.text(19, 62, 105, 13, 500, p.ink, DT_LEFT, "到期前");
                c.text(
                    116,
                    61,
                    205,
                    17,
                    700,
                    if on { p.link } else { p.dim },
                    DT_RIGHT,
                    &lead_time(m),
                );
                for (n, label) in [
                    (1, "1 分钟"),
                    (60, "1 小时"),
                    (360, "6 小时"),
                    (720, "12 小时"),
                ] {
                    let x = 26 + (TRACK as f64 * fraction(n)).round() as i32;
                    let (left, align) = match n {
                        1 => (19, DT_LEFT),
                        720 => (251, DT_RIGHT),
                        _ => (x - 35, DT_CENTER),
                    };
                    c.text(left, 113, 70, 12, 400, p.dim, align, label);
                }
                c.rect(19, 146, 302, 36, 14, p.chip);
                c.rect(30, 160, 8, 8, 8, if on { accent } else { p.dim });
                c.text(
                    46,
                    152,
                    270,
                    13,
                    600,
                    if on { p.ink } else { p.dim },
                    DT_LEFT,
                    &preview(on, m),
                );
                let legacy = GetWindowLongPtrW(h, GWLP_USERDATA) > MAX_MINUTES as isize;
                let note = if legacy {
                    "旧设置超过 12 小时，保存后使用上方时间"
                } else if on {
                    "用卡前 1 分钟提醒，额度全满时跳过"
                } else {
                    "仅对本机当前账号生效"
                };
                c.text(
                    19,
                    185,
                    304,
                    12,
                    400,
                    if legacy || ERROR.get().is_some() {
                        p.warning
                    } else {
                        p.dim
                    },
                    DT_LEFT,
                    ERROR.get().unwrap_or(note),
                );
            }
            ENABLE => {
                c.rect(4, 5, 44, 24, 24, if on { accent } else { 0x788494 });
                c.rect(if on { 27 } else { 7 }, 8, 18, 18, 18, 0xffffff);
            }
            MINUTES => {
                let x = 12 + (fraction(m) * TRACK as f64).round() as i32;
                c.rect(12, 15, TRACK, 5, 5, p.track);
                if on {
                    c.rect(12, 15, x - 12, 5, 5, accent)
                }
                for n in [60, 360] {
                    let t = 12 + (fraction(n) * TRACK as f64).round() as i32;
                    c.rect(
                        t - 1,
                        16,
                        3,
                        3,
                        3,
                        if on && t <= x { 0xffffff } else { p.dim },
                    );
                }
                c.rect(x - 9, 8, 18, 18, 18, if on { accent } else { p.border });
                c.rect(x - 5, 12, 10, 10, 10, 0xffffff);
            }
            _ => {
                let primary = id == IDOK;
                let down = SendMessageW(h, BM_GETSTATE, 0, 0) & 4 != 0;
                c.rect(
                    1,
                    1,
                    84,
                    34,
                    16,
                    match (primary, down) {
                        (true, true) => 0x174b99,
                        (true, false) => accent,
                        (false, true) => p.track,
                        _ => p.chip,
                    },
                );
                c.text(
                    1,
                    6,
                    84,
                    14,
                    600,
                    if primary { 0xffffff } else { p.ink },
                    DT_CENTER,
                    if primary { "保存" } else { "取消" },
                );
            }
        }
        if zoom > 1 {
            SetStretchBltMode(dest, HALFTONE);
            SetBrushOrgEx(dest, 0, 0, null_mut());
        }
        StretchBlt(
            dest,
            0,
            0,
            r.right,
            r.bottom,
            dc,
            0,
            0,
            r.right * zoom,
            r.bottom * zoom,
            SRCCOPY,
        );
        if focus && id != 0 && SendMessageW(h, WM_QUERYUISTATE, 0, 0) & 1 == 0 {
            DrawFocusRect(dest, &r);
        }
        SelectObject(dc, old);
    }
    DeleteObject(bitmap);
    DeleteDC(dc);
    EndPaint(h, &ps);
}
unsafe fn redraw(h: HWND) {
    EnableWindow(GetDlgItem(h, MINUTES), enabled(h) as i32);
    for id in [ENABLE, MINUTES] {
        InvalidateRect(GetDlgItem(h, id), null(), 0);
    }
    InvalidateRect(h, null(), 0);
}
unsafe extern "system" fn control(
    h: HWND,
    msg: u32,
    wp: usize,
    lp: isize,
    _: usize,
    _: usize,
) -> isize {
    let id = GetDlgCtrlID(h);
    match msg {
        WM_PAINT => {
            paint(h, id);
            return 0;
        }
        WM_ERASEBKGND => return 1,
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_MOUSEMOVE | WM_LBUTTONUP if id == MINUTES => {
            if msg == WM_LBUTTONDOWN || msg == WM_LBUTTONDBLCLK {
                SetFocus(h);
                SetCapture(h);
            }
            if GetCapture() == h {
                let mut r = zeroed();
                GetClientRect(h, &mut r);
                let f = (lp as i16 as f64 * (TRACK + 24) as f64 / r.right.max(1) as f64 - 12.)
                    / TRACK as f64;
                let m = value(f);
                let parent = GetParent(h);
                if m != minutes(parent) {
                    SendMessageW(h, TBM_SETPOS, 0, m as isize);
                    redraw(parent);
                }
                if msg == WM_LBUTTONUP {
                    ReleaseCapture();
                }
            }
            return 0;
        }
        _ => {}
    }
    let ret = DefSubclassProc(h, msg, wp, lp);
    if matches!(
        msg,
        WM_SETFOCUS
            | WM_KILLFOCUS
            | WM_ENABLE
            | BM_SETSTATE
            | WM_UPDATEUISTATE
            | WM_LBUTTONDOWN
            | WM_LBUTTONUP
    ) {
        InvalidateRect(h, null(), 0);
    }
    ret
}
unsafe extern "system" fn proc(h: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        WM_INITDIALOG => {
            let bar = GetWindow(h, GW_OWNER);
            let dpi = GetDpiForWindow(if bar.is_null() { h } else { bar }).max(96) as i32;
            place(h, bar, dpi);
            SetWindowLongPtrW(h, GWLP_USERDATA, lp & 0xffff);
            SendDlgItemMessageW(h, ENABLE, BM_SETCHECK, ((lp & ON) != 0) as usize, 0);
            SendDlgItemMessageW(
                h,
                MINUTES,
                TBM_SETRANGE,
                0,
                1 | ((MAX_MINUTES as isize) << 16),
            );
            SendDlgItemMessageW(h, MINUTES, TBM_SETPAGESIZE, 0, 60);
            SendDlgItemMessageW(h, MINUTES, TBM_SETPOS, 0, lp & 0xffff);
            for id in [ENABLE, MINUTES, IDOK, IDCANCEL] {
                SetWindowSubclass(GetDlgItem(h, id), Some(control), 1, 0);
            }
            redraw(h);
        }
        WM_ERASEBKGND => return 1,
        WM_PAINT => paint(h, 0),
        WM_HSCROLL | WM_SYSCOLORCHANGE | WM_THEMECHANGED => redraw(h),
        WM_COMMAND => match wp as u16 as i32 {
            IDOK => match save_panel(h) {
                Ok(()) => {
                    DestroyWindow(h);
                }
                Err(msg) => {
                    ERROR.set(Some(msg));
                    redraw(h);
                }
            },
            IDCANCEL => {
                DestroyWindow(h);
            }
            ENABLE => redraw(h),
            _ => return 0,
        },
        WM_ACTIVATE if wp as u16 == 0 && PANEL.get() == h => {
            PostMessageW(h, WM_CLOSE, 0, 0);
            return 0;
        }
        WM_CLOSE => {
            DestroyWindow(h);
        }
        WM_DESTROY if PANEL.get() == h => {
            PANEL.set(null_mut());
            ACCOUNT.set(None);
            EDITING.set(false);
            let bar = GetWindow(h, GW_OWNER);
            if !bar.is_null() {
                PostMessageW(bar, WM_TIMER, TIMER, 0);
                PostMessageW(bar, WM_TIMER, 3, 0);
            }
        }
        _ => return 0,
    }
    1
}
unsafe fn init_slider() {
    InitCommonControlsEx(&INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_BAR_CLASSES,
    });
}
thread_local! {
    static PANEL: Cell<HWND> = const { Cell::new(null_mut()) };
    static ACCOUNT: Cell<Option<u64>> = const { Cell::new(None) };
    static ERROR: Cell<Option<&'static str>> = const { Cell::new(None) };
}
pub fn panel_open() -> bool {
    !PANEL.get().is_null()
}
pub unsafe fn panel_key(msg: &MSG) -> bool {
    let h = PANEL.get();
    !h.is_null()
        && (WM_KEYFIRST..=WM_KEYLAST).contains(&msg.message)
        && (msg.hwnd == h || IsChild(h, msg.hwnd) != 0)
        && IsDialogMessageW(h, msg) != 0
}
pub unsafe fn dismiss_panel() {
    let h = PANEL.get();
    if !h.is_null() {
        DestroyWindow(h);
    }
}
fn anchor(b: RECT, area: RECT, w: i32, height: i32, gap: i32) -> (i32, i32) {
    let x = if b.left - area.left >= area.right - b.right {
        b.left - w - gap
    } else {
        b.right + gap
    };
    let y = b.top + (b.bottom - b.top - height) / 2;
    (
        x.min(area.right - w).max(area.left),
        y.min(area.bottom - height).max(area.top),
    )
}
unsafe fn place(h: HWND, bar: HWND, dpi: i32) {
    let px = |n: i32| (n * dpi + 48) / 96;
    let b = bounds(bar);
    let area = desktop::work(POINT {
        x: (b.left + b.right) / 2,
        y: (b.top + b.bottom) / 2,
    });
    let (x, y) = anchor(b, area, px(WIDTH), px(HEIGHT), px(7));
    SetWindowPos(h, HWND_TOPMOST, x, y, px(WIDTH), px(HEIGHT), SWP_NOACTIVATE);
    let region = CreateRoundRectRgn(0, 0, px(WIDTH) + 1, px(HEIGHT) + 1, px(24), px(24));
    if SetWindowRgn(h, region, 1) == 0 {
        DeleteObject(region);
    }
    for (id, x, y, w, height) in [
        (ENABLE, 270, 11, 52, 34),
        (MINUTES, 14, 83, TRACK + 24, 34),
        (IDCANCEL, 139, 219, 86, 36),
        (IDOK, 235, 219, 86, 36),
    ] {
        SetWindowPos(
            GetDlgItem(h, id),
            null_mut(),
            px(x),
            px(y),
            px(w),
            px(height),
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}
unsafe fn save_panel(h: HWND) -> Result<(), &'static str> {
    let owner = ACCOUNT.get().ok_or("请登录并刷新额度后重试")?;
    let mut p = load(owner);
    p.enabled = enabled(h);
    p.minutes = minutes(h);
    let mut d = DATA.lock().unwrap();
    let u = d
        .as_mut()
        .filter(|u| u.profile == Some(owner) && (!p.enabled || !intel::stale(u)))
        .ok_or("账号或额度有变化，请刷新后重试")?;
    write(owner, p).map_err(|_| "保存失败，请检查配置目录权限")?;
    u.cards.prefs = p;
    Ok(())
}
pub unsafe fn settings(bar: HWND) {
    if panel_open() {
        dismiss_panel();
        return;
    }
    hide_tip(bar);
    if ACTIVE.get().is_some() {
        watch::notice::coach(bar, "正在核对用卡结果", "请稍后再调整。".into());
        return;
    }
    let Some(owner) = DATA.lock().unwrap().as_ref().and_then(|u| u.profile) else {
        watch::notice::coach(
            bar,
            "暂时无法设置自动用卡",
            "请先登录 Codex 并刷新额度。".into(),
        );
        refresh(bar);
        return;
    };
    let p = load(owner);
    init_slider();
    let tpl = template();
    let h = CreateDialogIndirectParamW(
        GetModuleHandleW(null()),
        tpl.as_ptr().cast(),
        bar,
        Some(proc),
        p.minutes as isize | if p.enabled { ON } else { 0 },
    );
    if h.is_null() {
        return;
    }
    ACCOUNT.set(Some(owner));
    ERROR.set(None);
    PANEL.set(h);
    EDITING.set(true);
    disarm();
    KillTimer(bar, TIMER);
    ShowWindow(h, SW_SHOW);
    SetForegroundWindow(h);
}
#[test]
fn slider_scale_and_labels() {
    assert_eq!(lead_time(59), "59 分钟");
    assert_eq!(lead_time(60), "1 小时");
    assert_eq!(lead_time(90), "1 小时 30 分钟");
    assert_eq!(lead_time(720), "12 小时");
    for m in (1..60).chain((60..=720).step_by(5)) {
        assert_eq!(value(fraction(m)), m);
    }
    assert_eq!(value(-0.5), 1);
    assert_eq!(value(1.5), 720);
}
#[test]
#[ignore]
fn editor_keyboard_and_minutes() {
    unsafe {
        init_slider();
        let tpl = template();
        let h = CreateDialogIndirectParamW(
            GetModuleHandleW(null()),
            tpl.as_ptr().cast(),
            null_mut(),
            Some(proc),
            ON | 10,
        );
        assert!(!h.is_null());
        assert!(enabled(h));
        assert_eq!(minutes(h), 10);
        let slider = GetDlgItem(h, MINUTES);
        for n in [1, 5, 25, 59, 60, 89, 720, 0, 1440] {
            SendMessageW(slider, TBM_SETPOS, 1, n);
            assert_eq!(minutes(h), n.clamp(1, 720) as u32);
        }
        let width = bounds(slider).right - bounds(slider).left;
        SendMessageW(
            slider,
            WM_LBUTTONDOWN,
            1,
            (width * (12 + TRACK / 4) / (TRACK + 24)) as isize,
        );
        SendMessageW(
            slider,
            WM_LBUTTONUP,
            0,
            (width * (12 + TRACK / 4) / (TRACK + 24)) as isize,
        );
        assert_eq!(minutes(h), 60);
        SendMessageW(slider, WM_KEYDOWN, 39, 0);
        SendMessageW(slider, WM_KEYUP, 39, 0);
        assert_eq!(minutes(h), 61);
        SendDlgItemMessageW(h, ENABLE, BM_CLICK, 0, 0);
        assert!(!enabled(h));
        assert_eq!(
            windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(slider),
            0
        );
        SendDlgItemMessageW(h, ENABLE, BM_CLICK, 0, 0);
        assert!(enabled(h));
        assert_eq!(minutes(h), 61);
        DestroyWindow(h);
    }
}
#[test]
#[ignore]
fn floating_editor_save_and_cancel() {
    unsafe {
        let user = data::parse(json!({"accountId":"test-panel","rateLimits":{"primary":{
            "windowDurationMins":300,"usedPercent":20,"resetsAt":now()+600
        }}}))
        .unwrap();
        let owner = user.profile.unwrap();
        write(owner, Prefs::default()).unwrap();
        let old = DATA.lock().unwrap().replace(user);
        let (bar, tip) = create_pair().unwrap();
        settings(bar);
        let h = PANEL.get();
        assert_ne!(IsWindowVisible(h), 0);
        assert_ne!(
            windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(bar),
            0
        );
        assert_eq!(GetWindowLongW(h, GWL_STYLE) as u32 & WS_CAPTION, 0);
        assert!(bounds(h).right < bounds(bar).left);
        assert_eq!(IsWindowVisible(tip), 0);
        SendDlgItemMessageW(h, ENABLE, BM_CLICK, 0, 0);
        SendDlgItemMessageW(h, MINUTES, TBM_SETPOS, 1, 90);
        SendMessageW(h, WM_COMMAND, IDOK as usize, 0);
        assert!(!panel_open() && !EDITING.get());
        assert_eq!(load(owner).minutes, 90);
        settings(bar);
        let h = PANEL.get();
        SendDlgItemMessageW(h, MINUTES, TBM_SETPOS, 1, 30);
        let key = MSG {
            hwnd: GetDlgItem(h, MINUTES),
            message: WM_KEYDOWN,
            wParam: 27,
            ..zeroed()
        };
        assert!(panel_key(&key));
        assert!(!panel_open() && !EDITING.get());
        assert_eq!(load(owner).minutes, 90);
        DestroyWindow(bar);
        *DATA.lock().unwrap() = old;
    }
}
#[test]
fn panel_anchors_on_screen() {
    let area = RECT {
        left: -1920,
        top: 0,
        right: 0,
        bottom: 1040,
    };
    let mut b = RECT {
        left: -106,
        top: 907,
        right: 0,
        bottom: 1040,
    };
    assert_eq!(anchor(b, area, 340, 271, 7), (-453, 769));
    b = RECT {
        left: -1920,
        top: 0,
        right: -1814,
        bottom: 133,
    };
    assert_eq!(anchor(b, area, 340, 271, 7), (-1807, 0));
}
