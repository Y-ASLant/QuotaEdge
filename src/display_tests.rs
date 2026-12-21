use super::*;

#[test]
#[ignore] // Needs a Windows desktop. Use the separate test class and synthetic usage.
fn layered_surface_recovery() {
    unsafe {
        let pet = PET.swap(true, Relaxed);
        let ring = RING.swap(true, Relaxed);
        let scale = SIZE.swap(121, Relaxed);
        let previous = DATA.lock().unwrap().replace(data::parse(serde_json::json!({
            "rateLimits":{"primary":{"windowDurationMins":10080,"usedPercent":51,"resetsAt":now()+86400}}
        })).unwrap());
        let (bar, tip) = create_pair().unwrap();
        let pos = || {
            let r = bounds(bar);
            (r.left, r.top, r.right, r.bottom)
        };
        let initial = pos();
        let style = || GetWindowLongW(bar, GWL_EXSTYLE) as u32;
        let flags = style();
        let obscure = || {
            // A global alpha override leaves the HWND alive but blocks per-pixel updates.
            assert_ne!(SetLayeredWindowAttributes(bar, 0, 1, LWA_ALPHA), 0);
            let mut alpha = 0;
            assert_ne!(
                GetLayeredWindowAttributes(bar, null_mut(), &mut alpha, null_mut()),
                0
            );
            assert_eq!(alpha, 1);
            assert_ne!(IsWindowVisible(bar), 0);
        };
        let check = || {
            let mut alpha = 0;
            assert_eq!(
                GetLayeredWindowAttributes(bar, null_mut(), &mut alpha, null_mut()),
                0
            );
            assert_eq!(style(), flags);
            assert_eq!(pos(), initial);
            assert_ne!(IsWindowVisible(bar), 0);
        };
        let restore = || {
            // Require the event to really arm a timer, then dispatch it without a fixed sleep.
            assert_ne!(KillTimer(bar, RESTORE_TIMER), 0);
            SendMessageW(bar, WM_TIMER, RESTORE_TIMER, 0);
        };
        assert!(smooth::draw(bar, false));
        obscure();
        assert!(
            smooth::draw(bar, false),
            "visible widget rejected its next frame"
        );
        check();

        SetWindowPos(
            bar,
            HWND_NOTOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        );
        assert_eq!(style() & WS_EX_TOPMOST, 0);
        restore();
        check();
        for (msg, reason) in [
            (WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK),
            (WM_POWERBROADCAST, PBT_APMRESUMESUSPEND),
            (WM_DWMCOMPOSITIONCHANGED, 0),
            (WM_DPICHANGED, 0),
        ] {
            obscure();
            SendMessageW(bar, msg, reason as usize, 0);
            restore();
            check();
        }
        obscure();
        reveal(bar, tip);
        check();
        assert_ne!(IsWindowVisible(tip), 0);
        obscure();
        SendMessageW(bar, WM_LBUTTONDBLCLK, 1, 0);
        assert!(overview::visible());
        overview::close();
        check();
        SendMessageW(bar, WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK as usize, 0);
        toggle(bar);
        restore();
        assert_eq!(IsWindowVisible(bar), 0);
        toggle(bar);
        check();
        DestroyWindow(bar);
        *DATA.lock().unwrap() = previous;
        SIZE.store(scale, Relaxed);
        PET.store(pet, Relaxed);
        RING.store(ring, Relaxed);
    }
}
