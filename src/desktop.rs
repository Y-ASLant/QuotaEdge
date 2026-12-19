use super::*;
use std::{
    cell::Cell,
    sync::atomic::{AtomicI32, AtomicU32},
};
use windows_sys::Win32::{
    System::Registry::*,
    UI::{Input::KeyboardAndMouse::*, Shell::*},
};
pub const TRAY: u32 = WM_APP + 1;
pub static TASKBAR: AtomicU32 = AtomicU32::new(0);
pub static SIZE: AtomicI32 = AtomicI32::new(100);
pub static RING: AtomicBool = AtomicBool::new(true);
pub const DIAMETER: i32 = 54;
static LEFT: AtomicBool = AtomicBool::new(false);
static LOCK: AtomicBool = AtomicBool::new(false);
static Y: AtomicI32 = AtomicI32::new(500);
static X: AtomicI32 = AtomicI32::new(0);
thread_local! {static DRAG:Cell<Option<(i32,i32,i32,i32,bool)>>=const{Cell::new(None)};}
fn path() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("QuotaEdge")
}
pub fn status(ok: bool) {
    let _ = std::fs::create_dir_all(path());
    let _ = std::fs::write(
        path().join("status.txt"),
        format!("{} {}", now(), if ok { "ok" } else { "retry" }),
    );
}
pub fn load() {
    RING.store(std::fs::read_to_string(path().join("shape")).ok().as_deref() != Some("bar"), Relaxed);
    if let Ok(s) = std::fs::read_to_string(path().join("position")) {
        let v: Vec<i32> = s
            .split_whitespace()
            .filter_map(|p| p.parse().ok())
            .collect();
        if let [x, y, left, lock, size] = v[..] {
            X.store(x, Relaxed);
            Y.store(y.clamp(0, 1000), Relaxed);
            LEFT.store(left == 1, Relaxed);
            LOCK.store(lock == 1, Relaxed);
            SIZE.store(size.clamp(70, 180), Relaxed);
        }
    }
}
pub fn save() {
    let _ = std::fs::create_dir_all(path());
    let _ = std::fs::write(
        path().join("position"),
        format!(
            "{} {} {} {} {}",
            X.load(Relaxed),
            Y.load(Relaxed),
            LEFT.load(Relaxed) as u8,
            LOCK.load(Relaxed) as u8,
            SIZE.load(Relaxed)
        ),
    );
}
unsafe fn work(p: POINT) -> RECT {
    let mut info: MONITORINFO = zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut info);
    info.rcWork
}
pub unsafe fn position(h: HWND, tip: bool) {
    let left = LEFT.load(Relaxed);
    let a = work(POINT {
        x: X.load(Relaxed),
        y: 0,
    });
    let dpi = GetDpiForWindow(h) as i32;
    let px = |n: i32| (n * dpi + 48) / 96;
    let scale = |n: i32| (n * dpi * SIZE.load(Relaxed) + 4800) / 9600;
    let (width, height) = if tip {
        (px(TIP_WIDTH), px(tip_height()))
    } else if RING.load(Relaxed) {
        (scale(DIAMETER), scale(DIAMETER))
    } else {
        (scale(38), scale(98))
    };
    let (x, center) = if tip {
        let mut bar = bounds(GetWindow(h, GW_OWNER));
        if slider::active() {
            let extent = px(if RING.load(Relaxed) { 98 } else { 69 });
            bar.right = bar.left + extent;
            if !left {
                bar.left = a.right - extent;
            }
        }
        (
            if left {
                bar.right + px(7)
            } else {
                bar.left - px(7) - width
            },
            (bar.top + bar.bottom) / 2,
        )
    } else {
        (
            if left { a.left } else { a.right - width },
            a.top + (a.bottom - a.top) * Y.load(Relaxed) / 1000,
        )
    };
    let top = (center - height / 2).min(a.bottom - height).max(a.top);
    SetWindowPos(h, HWND_TOPMOST, x, top, width, height, SWP_NOACTIVATE);
    smooth::draw(h, tip);
}
unsafe fn cursor() -> POINT {
    let mut p = zeroed();
    GetCursorPos(&mut p);
    p
}
pub unsafe fn hide_tip(h: HWND) {
    slider::ACTIVE.store(false, Relaxed);
    KillTimer(h, 5);
    KillTimer(h, 2);
    KillTimer(h, 4);
    ShowWindow(TIP.load(Relaxed), SW_HIDE);
}
pub unsafe fn down(h: HWND) {
    if LOCK.load(Relaxed) {
        refresh(h);
        return;
    }
    let p = cursor();
    let b = bounds(h);
    DRAG.set(Some((p.x, p.y, p.x - b.left, p.y - b.top, false)));
    SetCapture(h);
}
pub unsafe fn motion(h: HWND, tip: HWND) {
    if let Some((x, y, dx, dy, moved)) = DRAG.get() {
        let p = cursor();
        if !moved && (x - p.x).abs() + (y - p.y).abs() < 5 {
            return;
        }
        DRAG.set(Some((x, y, dx, dy, true)));
        hide_tip(h);
        SetWindowPos(
            h,
            HWND_TOPMOST,
            p.x - dx,
            p.y - dy,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOSIZE,
        );
    } else if IsWindowVisible(tip) == 0 {
        SetTimer(h, 4, 130, None);
    }
}
pub unsafe fn up(h: HWND) {
    if let Some((_, _, _, _, moved)) = DRAG.take() {
        ReleaseCapture();
        if !moved {
            refresh(h);
            return;
        }
        let p = cursor();
        let b = bounds(h);
        let a = work(p);
        LEFT.store(p.x < (a.left + a.right) / 2, Relaxed);
        X.store((a.left + a.right) / 2, Relaxed);
        Y.store(
            (((b.top + b.bottom) / 2 - a.top) * 1000 / (a.bottom - a.top).max(1)).clamp(0, 1000),
            Relaxed,
        );
        position(h, false);
        save();
    }
}
pub unsafe fn cancel(h: HWND) {
    if DRAG.take().is_some() {
        position(h, false)
    }
}
pub unsafe fn hover(h: HWND, tip: HWND) {
    KillTimer(h, 4);
    if IsWindowVisible(h) != 0 && PtInRect(&bounds(h), cursor()) != 0 && DRAG.get().is_none() {
        reveal(h, tip);
    }
}
pub unsafe fn tray(h: HWND, op: u32) -> bool {
    let mut n: NOTIFYICONDATAW = zeroed();
    n.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    n.hWnd = h;
    n.uID = 1;
    if op == NIM_DELETE {
        return Shell_NotifyIconW(op, &n) != 0;
    }
    n.uCallbackMessage = TRAY;
    n.uFlags = NIF_TIP | NIF_MESSAGE | NIF_ICON;
    let valid = !FAILED.load(Relaxed);
    let data = DATA.lock().unwrap();
    let u = data
        .as_ref()
        .filter(|a| valid && now() - a.updated <= 600 && a.reset > now());
    let pct = u.map(|a| a.pct as i32);
    let label = if let Some(a) = u {
        format!(
            "Quota Edge · 周额度剩余 {}%\n{} 重置",
            a.pct,
            local(a.reset)
        )
    } else {
        "Quota Edge · 等待刷新".into()
    };
    drop(data);
    for (d, s) in n.szTip.iter_mut().zip(label.encode_utf16()) {
        *d = s
    }
    n.hIcon = badge::icon(pct);
    let ok = Shell_NotifyIconW(op, &n) != 0;
    DestroyIcon(n.hIcon);
    ok
}
unsafe fn startup(toggle: bool) -> bool {
    let mut key = zeroed();
    if RegOpenKeyExW(
        HKEY_CURRENT_USER,
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
        0,
        KEY_QUERY_VALUE | KEY_SET_VALUE,
        &mut key,
    ) != 0
    {
        return false;
    }
    let name = w!("Quota Edge");
    let enabled = RegQueryValueExW(key, name, null(), null_mut(), null_mut(), null_mut()) == 0;
    if toggle {
        let result = if enabled {
            RegDeleteValueW(key, name)
        } else {
            let cmd: Vec<u16> = format!("\"{}\"\0", std::env::current_exe().unwrap().display())
                .encode_utf16()
                .collect();
            RegSetValueExW(
                key,
                name,
                0,
                REG_SZ,
                cmd.as_ptr() as _,
                (cmd.len() * 2) as u32,
            )
        };
        if result != 0 {
            MessageBoxW(
                null_mut(),
                w!("无法更新登录启动项"),
                w!("Quota Edge"),
                MB_OK,
            );
        }
    }
    RegCloseKey(key);
    enabled
}
pub unsafe fn toggle(h: HWND) {
    hide_tip(h);
    if IsWindowVisible(h) != 0 {
        ShowWindow(h, SW_HIDE);
    } else {
        position(h, false);
        ShowWindow(h, SW_SHOWNOACTIVATE);
    }
}
pub unsafe fn menu(h: HWND) {
    hide_tip(h);
    let m = CreatePopupMenu();
    let flag = |b| if b { MF_CHECKED } else { MF_STRING };
    AppendMenuW(m, MF_STRING, 1, w!("立即刷新"));
    AppendMenuW(m, MF_STRING, 2, w!("打开官方用量页"));
    AppendMenuW(m, MF_SEPARATOR, 0, null());
    let ring = RING.load(Relaxed);
    AppendMenuW(m, flag(ring), 9, w!("空心圆环"));
    AppendMenuW(m, flag(!ring), 10, w!("竖向进度条"));
    AppendMenuW(m, MF_STRING, 8, w!("悬浮窗大小…"));
    AppendMenuW(m, flag(LOCK.load(Relaxed)), 4, w!("锁定位置"));
    AppendMenuW(m, MF_STRING, 5, w!("回到右侧中间"));
    AppendMenuW(m, flag(startup(false)), 6, w!("开机自启"));
    AppendMenuW(m, MF_SEPARATOR, 0, null());
    AppendMenuW(
        m,
        MF_STRING,
        7,
        if IsWindowVisible(h) != 0 {
            w!("隐藏到托盘")
        } else {
            w!("显示悬浮窗")
        },
    );
    AppendMenuW(m, MF_STRING, 3, w!("退出 Quota Edge"));
    let pt = cursor();
    SetForegroundWindow(h);
    let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, h, null());
    DestroyMenu(m);
    PostMessageW(h, WM_NULL, 0, 0);
    match id {
        1 => refresh(h),
        2 => usage_page(),
        3 => {
            DestroyWindow(h);
        }
        4 => {
            LOCK.fetch_xor(true, Relaxed);
            save();
        }
        5 => {
            LEFT.store(false, Relaxed);
            X.store(0, Relaxed);
            Y.store(500, Relaxed);
            position(h, false);
            ShowWindow(h, SW_SHOWNOACTIVATE);
            save();
        }
        6 => {
            startup(true);
        }
        7 => toggle(h),
        8 => slider::show(h),
        9 | 10 => {
            RING.store(id == 9, Relaxed);
            position(h, false);
            ShowWindow(h, SW_SHOWNOACTIVATE);
            let _ = std::fs::create_dir_all(path());
            let _ = std::fs::write(path().join("shape"), if id == 9 { "ring" } else { "bar" });
        }
        _ => {}
    }
}
