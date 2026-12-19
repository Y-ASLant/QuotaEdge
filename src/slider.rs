use super::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
pub static ACTIVE: AtomicBool = AtomicBool::new(false);
static DRAGGING: AtomicBool = AtomicBool::new(false);
pub fn active() -> bool {
    ACTIVE.load(Relaxed)
}
pub unsafe fn show(bar: HWND) {
    let tip = TIP.load(Relaxed);
    if IsWindowVisible(bar) == 0 {
        toggle(bar)
    }
    ACTIVE.store(true, Relaxed);
    KillTimer(bar, 2);
    KillTimer(bar, 4);
    position(tip, true);
    ShowWindow(tip, SW_SHOWNOACTIVATE);
    SetTimer(bar, 5, 4000, None);
}
pub unsafe fn paint(c: &Canvas) {
    let value = SIZE.load(Relaxed);
    let x = 18 + (value - 70) * 198 / 110;
    let p = palette();
    c.rect(0, 0, 234, 40, 0, p.border);
    c.rect(1, 1, 232, 38, 20, p.bg);
    c.rect(18, 18, 198, 4, 4, p.track);
    c.rect(18, 18, x - 18, 4, 4, p.link);
    c.rect(x - 8, 12, 16, 16, 16, p.link);
    c.rect(x - 5, 15, 10, 10, 10, p.bg);
}
pub unsafe fn dismiss(bar: HWND, tip: HWND) {
    let mut pt = zeroed();
    GetCursorPos(&mut pt);
    if !active() {
        KillTimer(bar, 5);
        return;
    }
    if DRAGGING.load(Relaxed) || PtInRect(&bounds(tip), pt) != 0 {
        SetTimer(bar, 5, 420, None);
    } else {
        hide_tip(bar);
    }
}
fn percent(x: i32) -> i32 {
    70 + ((x - 18).clamp(0, 198) * 110 + 99) / 198
}
unsafe fn update(bar: HWND, tip: HWND, value: i32) {
    if SIZE.swap(value, Relaxed) != value {
        position(bar, false);
        smooth::draw(tip, true);
    }
}
pub unsafe fn handle(bar: HWND, tip: HWND, msg: u32, lp: isize) {
    let dpi = GetDpiForWindow(tip).max(1) as i32;
    let x = (lp as i16 as i32) * 96 / dpi;
    SetTimer(bar, 5, 420, None);
    match msg {
        WM_LBUTTONDOWN => {
            SetCapture(tip);
            DRAGGING.store(true, Relaxed);
            update(bar, tip, percent(x));
        }
        WM_MOUSEMOVE if DRAGGING.load(Relaxed) => update(bar, tip, percent(x)),
        WM_LBUTTONUP if DRAGGING.swap(false, Relaxed) => {
            update(bar, tip, percent(x));
            ReleaseCapture();
            desktop::save();
        }
        WM_CAPTURECHANGED if DRAGGING.swap(false, Relaxed) => desktop::save(),

        _ => {}
    }
}
#[test]
fn continuous_scale() {
    assert_eq!(percent(-120), 70);
    assert_eq!(percent(500), 180);
    for n in 70..=180 {
        assert!((18..=216).any(|x| percent(x) == n));
    }
}
