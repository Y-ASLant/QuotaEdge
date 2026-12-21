use super::*;
fn payload(owner: &str, expires: i64) -> Value {
    json!({"accountId":owner,"rateLimits":{"planType":"plus","primary":{
        "windowDurationMins":300,"usedPercent":0,"resetsAt":now()+600
    },"secondary":{"windowDurationMins":10080,"usedPercent":25,"resetsAt":now()+900}},
    "rateLimitResetCredits":{"availableCount":3,"credits":[
        {"status":"available","expiresAt":null,"id":"permanent","resetType":"codexRateLimits"},
        {"status":"available","expiresAt":expires+3600,"id":"later","resetType":"codexRateLimits"},
        {"status":"available","expiresAt":expires,"id":"soon","resetType":"codexRateLimits"}]}})
}
fn enable(v: &Value) -> Usage {
    let owner = data::parse(v.clone()).unwrap().profile.unwrap();
    write(
        owner,
        Prefs {
            enabled: true,
            ..Default::default()
        },
    )
    .unwrap();
    data::parse(v.clone()).unwrap()
}
fn exchange(t: Ticket, v: &Value, reply: &str) -> (Option<Outcome>, Vec<Value>) {
    let answers = format!(
        "{}\n{}\n{}\n",
        json!({"id":1,"result":{}}),
        json!({"id":2,"result":v}),
        json!({"id":4,"result":{"outcome":reply}})
    );
    let mut out = Vec::new();
    let outcome = transact(t, &mut out, answers.as_bytes());
    let calls = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str::<Value>(s).unwrap())
        .filter(|r| r["method"] == "account/rateLimitResetCredit/consume")
        .collect();
    (outcome, calls)
}
#[test]
fn opt_in_and_bounds() {
    assert_eq!(
        Prefs::default(),
        Prefs {
            enabled: false,
            minutes: 10,
            skipped: 0
        }
    );
    for bad in [
        "on 0 0",
        "on 1441 0",
        "enable 5 0",
        "on 1",
        "on 10 -1",
        "on -1 0",
        "on 10 0 ?",
    ] {
        assert!(decode(bad).is_none())
    }
    for n in [1, 5, 10, 37, 1440] {
        assert_eq!(decode(&format!("on {n} 0")).unwrap().minutes, n);
    }
    let u = data::parse(payload("off", now() + 300)).unwrap();
    assert!(ticket(&u, now()).is_none());
}
#[test]
fn warning_always_precedes_use_even_on_resume() {
    let at = now();
    let mut u = enable(&payload("clock", at + 900));
    let t = ticket(&u, at).unwrap();
    assert_eq!(t.due(), at + 300);
    assert_eq!(step(t, at, at, true, None), Step::Wait(240));
    assert_eq!(step(t, at + 240, at, true, None), Step::Read);
    assert_eq!(
        step(t, at + 240, at + 240, true, None),
        Step::Warn(at + 300)
    );
    assert_eq!(
        step(t, at + 299, at + 240, true, Some((t, at + 300))),
        Step::Wait(1)
    );
    assert_eq!(
        step(t, at + 300, at + 240, true, Some((t, at + 300))),
        Step::Commit
    );
    assert_eq!(
        step(t, at + 500, at + 500, true, None),
        Step::Warn(at + 515)
    );
    assert_eq!(
        step(t, at + 500, at + 500, true, Some((t, at + 300))),
        Step::Warn(at + 515)
    );
    assert_eq!(step(t, at + 890, at + 890, true, None), Step::TooLate);
    assert_eq!(step(t, at + 300, at + 300, false, None), Step::Wait(45));
    u.cards.prefs.minutes = 3;
    assert_eq!(ticket(&u, at).unwrap().due(), at + 720);
    u.cards.prefs.skipped = at + 900;
    assert!(ticket(&u, at).is_none());
}
#[test]
fn one_explicit_card_across_devices_including_six_hour_guard() {
    let at = now();
    let mut v = payload("race", at + 500);
    let u = enable(&v);
    assert!(matches!(
        intel::plan(&u, at),
        Some(intel::Plan::Hold { .. })
    ));
    let t = ticket(&u, at).unwrap();
    let (result, calls) = exchange(t, &v, "reset");
    assert_eq!(result, Some(Outcome::Reset));
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["params"]["creditId"], "soon");
    let key = calls[0]["params"]["idempotencyKey"].as_str().unwrap();
    assert_eq!(key.len(), 36);
    assert_eq!(&key[14..15], "8");
    v["rateLimitResetCredits"]["credits"]
        .as_array_mut()
        .unwrap()
        .reverse();
    for (name, expected) in [
        ("alreadyRedeemed", Outcome::Already),
        ("nothingToReset", Outcome::Full),
        ("noCredit", Outcome::Gone),
        ("future", Outcome::Unknown),
    ] {
        let (result, next) = exchange(t, &v, name);
        assert_eq!(result, Some(expected));
        assert_eq!(calls, next);
    }
    v["rateLimitResetCredits"]["credits"][0]["status"] = json!("redeemed");
    assert!(exchange(t, &v, "reset").1.is_empty());
}
#[test]
fn reject_wrong_account_full_expired_disabled_missing_or_early() {
    let at = now();
    let v = payload("reject", at + 500);
    let u = enable(&v);
    let t = ticket(&u, at).unwrap();
    for (path, value) in [
        ("/accountId", json!("changed")),
        ("/accountId", Value::Null),
        ("/rateLimits/secondary/usedPercent", json!(0)),
        ("/rateLimitResetCredits/credits/2/id", json!("another")),
        ("/rateLimitResetCredits/credits/2/id", json!("")),
        (
            "/rateLimitResetCredits/credits/2/resetType",
            json!("unknown"),
        ),
        ("/rateLimitResetCredits/credits/2/expiresAt", json!(at)),
        ("/rateLimitResetCredits/credits/2/expiresAt", Value::Null),
        ("/rateLimitResetCredits/availableCount", json!(0)),
        ("/rateLimitResetCredits/credits", Value::Null),
    ] {
        let mut changed = v.clone();
        *changed.pointer_mut(path).unwrap() = value;
        assert!(exchange(t, &changed, "reset").1.is_empty(), "{path}");
    }
    let later = payload("early", at + 610);
    assert!(
        exchange(ticket(&enable(&later), at).unwrap(), &later, "reset")
            .1
            .is_empty()
    );
    write(t.owner, Prefs::default()).unwrap();
    assert!(exchange(t, &v, "reset").1.is_empty());
}
#[test]
#[ignore]
fn warning_skip_persists_and_does_not_take_focus() {
    unsafe {
        let at = now();
        let v = payload("skip", at + 630);
        let u = enable(&v);
        let t = ticket(&u, at).unwrap();
        *DATA.lock().unwrap() = Some(u);
        let (bar, _) = create_pair().unwrap();
        let fg = GetForegroundWindow();
        tick(bar);
        assert_eq!(ARMED.get(), Some((t, t.due())));
        let h = FindWindowW(w!("QuotaEdgeResetAlert"), w!("Quota Edge · 重置提醒"));
        assert!(!h.is_null() && IsWindowVisible(h) != 0);
        assert_eq!(fg, GetForegroundWindow());
        let dpi = GetDpiForWindow(h) as isize;
        SendMessageW(
            h,
            WM_LBUTTONUP,
            0,
            ((76 * dpi / 96) << 16) | (108 * dpi / 96),
        );
        assert!(ARMED.get().is_none());
        let fresh = data::parse(v).unwrap();
        assert!(ticket(&fresh, now()).is_none());
        assert_eq!(status(&fresh, now()).as_deref(), Some("本次已跳过"));
        watch::notice::close();
        DestroyWindow(bar);
        *DATA.lock().unwrap() = None;
    }
}
