//! Native modal editor. Windows supplies keyboard navigation and DPI scaling.
use super::*;
const ENABLE: i32 = 101;
const MINUTES: i32 = 102;
const PREVIEW: i32 = 103;
const ON: isize = 1 << 16;

fn template() -> Vec<u32> {
    // Standard DLGTEMPLATE and DLGITEMTEMPLATE records are word-packed,
    // but each control starts on a DWORD boundary.
    let style =
        WS_POPUP | WS_CAPTION | WS_SYSMENU | (DS_CENTER | DS_SETFONT | DS_MODALFRAME) as u32;
    let mut d = vec![
        style as u16,
        (style >> 16) as u16,
        0,
        0,
        8,
        0,
        0,
        235,
        161,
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
    let mut item =
        |id: i32, class: u16, flags: u32, x: u16, y: u16, w: u16, h: u16, title: &str| {
            if d.len() % 2 != 0 {
                d.push(0);
            }
            let style = WS_CHILD | WS_VISIBLE | flags;
            d.extend([
                style as u16,
                (style >> 16) as u16,
                0,
                0,
                x,
                y,
                w,
                h,
                id as u16,
                0xffff,
                class,
            ]);
            text(&mut d, title);
            d.push(0);
        };
    let button = 0x80;
    let label = 0x82;
    item(
        ENABLE,
        button,
        WS_TABSTOP | BS_AUTOCHECKBOX as u32,
        13,
        11,
        210,
        14,
        "为当前账号开启临期自动用卡",
    );
    item(-1, label, 0, 13, 37, 50, 13, "到期前");
    item(
        MINUTES,
        0x81,
        WS_TABSTOP | WS_BORDER | (ES_NUMBER | ES_CENTER | ES_AUTOHSCROLL) as u32,
        55,
        33,
        45,
        18,
        "",
    );
    item(-1, label, 0, 108, 37, 116, 13, "分钟使用（1–1440）");
    item(PREVIEW, label, 0, 13, 59, 214, 16, "");
    item(
        -1,
        label,
        0,
        13,
        79,
        213,
        47,
        concat!(
            "用卡前 1 分钟弹窗提醒，可跳过本次。\r\n",
            "额度有消耗就会尝试用卡，即使临近周重置。\r\n",
            "仅在本机运行时生效，不会购买重置。"
        ),
    );
    item(
        IDOK,
        button,
        WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
        106,
        132,
        55,
        19,
        "保存",
    );
    item(IDCANCEL, button, WS_TABSTOP, 167, 132, 55, 19, "取消");
    if d.len() % 2 != 0 {
        d.push(0)
    }
    d.chunks_exact(2)
        .map(|p| p[0] as u32 | (p[1] as u32) << 16)
        .collect()
}
unsafe fn minutes(h: HWND) -> Option<u32> {
    let mut buf = [0u16; 8];
    let n = GetDlgItemTextW(h, MINUTES, buf.as_mut_ptr(), 8);
    let val = String::from_utf16_lossy(&buf[..n as usize]);
    if !val.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    val.parse::<u32>()
        .ok()
        .filter(|m| (1..=MAX_MINUTES).contains(m))
}
unsafe fn enabled(h: HWND) -> bool {
    SendDlgItemMessageW(h, ENABLE, BM_GETCHECK, 0, 0) == 1
}
unsafe fn preview(h: HWND) {
    let at = now();
    let s = if !enabled(h) {
        "已关闭，重置卡由你手动使用。".into()
    } else if let Some(m) = minutes(h) {
        let d = DATA.lock().unwrap();
        match d
            .as_ref()
            .and_then(|u| u.cards.target.map(|c| (c, u.cards.prefs.skipped)))
        {
            Some((card, skip)) if card.expires == skip => {
                "这张卡已跳过，设置从下一张开始生效。".into()
            }
            Some((card, _)) if card.expires > at => {
                let due = card.expires - i64::from(m) * 60;
                if due <= at {
                    "已到设定时间，保存后会先弹窗提醒。".into()
                } else {
                    format!("下次计划使用时间    {}", local(due))
                }
            }
            _ => "暂无可自动使用的限时重置卡。".into(),
        }
    } else {
        "请输入 1 至 1440 之间的整数。".into()
    };
    let s = s.encode_utf16().chain([0]).collect::<Vec<_>>();
    SetDlgItemTextW(h, PREVIEW, s.as_ptr());
}
unsafe extern "system" fn proc(h: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        WM_INITDIALOG => {
            SendDlgItemMessageW(h, ENABLE, BM_SETCHECK, ((lp & ON) != 0) as usize, 0);
            SendDlgItemMessageW(
                h,
                MINUTES,
                windows_sys::Win32::UI::Controls::EM_SETLIMITTEXT,
                4,
                0,
            );
            SetDlgItemInt(h, MINUTES, (lp & 0xffff) as u32, 0);
            preview(h);
        }
        WM_COMMAND => match wp as u16 as i32 {
            IDOK => {
                let Some(m) = minutes(h) else {
                    MessageBoxW(
                        h,
                        w!("请填写 1 到 1440 之间的整数。"),
                        w!("提前分钟数"),
                        MB_OK | MB_ICONWARNING,
                    );
                    return 1;
                };
                EndDialog(h, m as isize | if enabled(h) { ON } else { 0 });
            }
            IDCANCEL => {
                EndDialog(h, 0);
            }
            ENABLE | MINUTES => preview(h),
            _ => return 0,
        },
        WM_CLOSE => {
            EndDialog(h, 0);
        }
        _ => return 0,
    }
    1
}
pub unsafe fn settings(bar: HWND) {
    if ACTIVE.get().is_some() {
        MessageBoxW(
            bar,
            w!("正在核对用卡结果，请稍后再调整。"),
            w!("临期自动用卡"),
            MB_OK,
        );
        return;
    }
    let owner = DATA.lock().unwrap().as_ref().and_then(|u| u.profile);
    let Some(owner) = owner else {
        MessageBoxW(
            bar,
            w!("请先登录 Codex 并刷新额度，以便为当前账号保存设置。"),
            w!("临期自动用卡"),
            MB_OK,
        );
        refresh(bar);
        return;
    };
    if EDITING.replace(true) {
        return;
    }
    disarm();
    KillTimer(bar, TIMER);
    let p = load(owner);
    let tpl = template();
    let answer = DialogBoxIndirectParamW(
        GetModuleHandleW(null()),
        tpl.as_ptr().cast(),
        bar,
        Some(proc),
        p.minutes as isize | if p.enabled { ON } else { 0 },
    );
    if answer > 0 {
        let mut prefs = p;
        prefs.enabled = answer & ON != 0;
        prefs.minutes = (answer & 0xffff) as u32;
        let mut d = DATA.lock().unwrap();
        let err = if let Some(u) = d
            .as_mut()
            .filter(|u| u.profile == Some(owner) && (!prefs.enabled || !intel::stale(u)))
        {
            if write(owner, prefs).is_ok() {
                u.cards.prefs = prefs;
                None
            } else {
                Some(w!("无法保存设置，请检查配置目录权限。"))
            }
        } else {
            Some(w!("账号已变化或额度已过期，请刷新后重试。"))
        };
        drop(d);
        if let Some(msg) = err {
            MessageBoxW(bar, msg, w!("未保存"), MB_OK | MB_ICONWARNING);
        }
    } else if answer < 0 {
        MessageBoxW(
            bar,
            w!("无法打开设置窗口。"),
            w!("临期自动用卡"),
            MB_OK | MB_ICONWARNING,
        );
    }
    EDITING.set(false);
    tick(bar);
    PostMessageW(bar, WM_TIMER, 3, 0);
}
#[test]
#[ignore]
fn editor_keyboard_and_minutes() {
    unsafe {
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
        assert_eq!(minutes(h), Some(10));
        for n in [1, 5, 25, 89, 1440, 0, 1441] {
            SetDlgItemInt(h, MINUTES, n, 0);
            assert_eq!(minutes(h), (1..=1440).contains(&n).then_some(n));
        }
        SendDlgItemMessageW(h, ENABLE, BM_CLICK, 0, 0);
        assert!(!enabled(h));
        assert!(IsWindow(GetDlgItem(h, IDOK)) != 0);
        assert!(IsWindow(GetDlgItem(h, IDCANCEL)) != 0);
        DestroyWindow(h);
    }
}
