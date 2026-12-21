//! Fixtures use isolated test data only. No account calls, timers or changes to the installed profile.
use super::*;
const H: i64 = 3600;
fn noon() -> i64 {
    let t = now();
    t - wall(t) % DAY + 12 * H
}
fn point(at: i64, pct: i64, reset: i64) -> Sample {
    Sample {
        at,
        pct,
        reset,
        boundary: Boundary::Normal,
    }
}
fn run(s: &[Sample]) -> Report {
    analyze(s, *s.last().unwrap(), None)
}
fn usage(s: Sample, r: Report) -> Usage {
    Usage {
        pct: s.pct,
        reset: s.reset,
        updated: s.at,
        credits: String::new(),
        has_week: true,
        short: None,
        profile: Some(100001),
        cards: Default::default(),
        report: r,
    }
}
#[test]
fn multiple_machines_one_account_spends_each_point_once() {
    let t = noon();
    let end = t + 4 * DAY;
    let mut series = vec![
        point(t, 90, end),
        point(t + 2 * H, 75, end),
        point(t + 2 * H, 75, end),
        point(t + H, 83, end), // delayed stale sample
        point(t + 2 * H + 300, 75, end),
        point(t + 2 * H + 600, 77, end), // correction
        point(t + 2 * H + 900, 75, end),
        point(t + 2 * H + 1200, 72, end),
    ];
    let r = run(&series);
    assert_eq!((r.daily[6], r.recovered, r.hour), (Some(18), 15, Some(3)));
    assert_eq!(r.backfill[6], 15);
    series.push(point(t + 4 * H, 64, end));
    let r = run(&series);
    assert_eq!((r.daily[6], r.recovered, r.hour), (Some(26), 23, None));
    assert!(alert(&usage(*series.last().unwrap(), r)).is_none());
}
#[test]
fn short_restart_and_pause_have_distinct_boundaries() {
    let t = noon();
    let end = t + DAY;
    let mut s = [
        point(t, 90, end),
        point(t + 300, 77, end),
        point(t + 600, 55, end),
        point(t + 900, 51, end),
    ];
    s[1].boundary = Boundary::Gap;
    s[2].boundary = Boundary::Pause;
    let r = run(&s);
    assert_eq!(
        (r.daily[6], r.hour, r.recovered, r.minutes),
        (Some(17), Some(4), 13, 5)
    );
    let f = path().join("gap-fixture.csv");
    fs::create_dir_all(path()).unwrap();
    assert!(save_samples(&f, &s));
    let loaded = fs::read_to_string(f)
        .unwrap()
        .lines()
        .filter_map(Sample::read)
        .collect::<Vec<_>>();
    assert_eq!(loaded.len(), 4);
    assert_eq!(run(&loaded).daily, r.daily);
    assert_eq!(run(&loaded).recovered, r.recovered);
}
#[test]
fn cross_midnight_reset_and_old_gap_are_not_today() {
    let t = noon();
    let end = t + DAY;
    let s = [
        point(t - 10 * DAY, 80, t - 6 * DAY),
        point(t - 9 * DAY, 60, t - 6 * DAY),
        point(t - 2 * DAY, 97, end),
        point(t - 2 * DAY + 3600, 95, end),
        point(t, 82, end),
        point(t + 300, 81, end),
        point(t + H, 53, t + 7 * DAY),
        point(t + H + 300, 51, t + 7 * DAY),
    ];
    let r = run(&s);
    assert_eq!(r.unassigned, 13);
    assert_eq!(r.skipped, 2);
    assert_eq!(r.recovered, 2);
    assert_eq!(r.daily, [None, None, None, None, Some(2), None, Some(3)]);
    assert_eq!(r.hour, Some(2));
}
fn tokens(at: i64, days: i64, multiplier: u64) -> Tokens {
    let mut t = Tokens {
        at,
        ..Default::default()
    };
    for i in 1..=days {
        t.daily.insert(
            iso(at - i * DAY),
            multiplier * if i % 7 == 0 { 3000 } else { 1000 },
        );
    }
    t
}
#[test]
fn delayed_tokens_only_reweight_budget_without_replaying_spend() {
    let t = noon();
    let end = t + 3 * DAY;
    let s = [point(t - 2 * H, 90, end), point(t, 80, end)];
    let mut u = usage(s[1], run(&s));
    u.report.event = Some(Pending::default());
    let base = u.report.budget;
    assert_eq!(base, 20);
    attach_tokens(&mut u, tokens(t, 13, 1));
    assert!(u.report.pattern.is_none());
    assert_eq!(u.report.budget, base);
    attach_tokens(&mut u, tokens(t, 28, 1));
    let higher = u.report.budget;
    assert!(higher > base && higher <= 25);
    let mut scaled = tokens(t, 28, 1000);
    scaled.daily.insert(iso(t), u64::MAX);
    attach_tokens(&mut u, scaled);
    assert_eq!(u.report.pattern.as_ref().unwrap().count, 28);
    assert_eq!(u.report.budget, higher);
    assert_eq!(
        (u.pct, u.report.daily[6], u.report.recovered, u.report.hour),
        (80, Some(10), 10, None)
    );
    assert!(u.report.event.is_some());
    assert_eq!(u.report.confidence, Confidence::Low);
    assert!(u.report.demand.is_none());
    assert_eq!(
        analyze(&[], point(t, 21, t + H), Some(tokens(t, 28, 42))).budget,
        21
    );
}
fn training(days: i64, hours: i64) -> Vec<Sample> {
    let mut rows = vec![];
    let noon = noon();
    let mut reset = noon - 5 * DAY;
    let mut pct = 100;
    for age in (1..=days).rev() {
        let start = noon - age * DAY - 10 * H;
        for step in 0..=hours * 4 {
            let at = start + step * 900;
            if at >= reset {
                reset += 7 * DAY;
                pct = 100;
            }
            if step != 0 && step % 8 == 0 {
                pct -= 1;
            }
            rows.push(point(at, pct, reset));
        }
    }
    rows
}
#[test]
fn trustworthy_history_and_ambiguous_gaps_change_confidence_and_alerts() {
    let t = noon();
    let last = point(t, 10, t + 2 * DAY);
    let history = training(8, 17);
    let mut u = usage(last, analyze(&history, last, None));
    assert_eq!(u.report.confidence, Confidence::High);
    assert!(u.report.warning);
    assert!(alert(&u).is_some());
    let baseline = u.report.demand.unwrap();
    attach_tokens(&mut u, tokens(t, 28, 1));
    assert!((baseline - u.report.demand.unwrap()).abs() > 0.01);
    assert_eq!(u.report.confidence, Confidence::High);
    let mid = analyze(&training(4, 10), last, None);
    assert_eq!(mid.confidence, Confidence::Medium);
    let mut interrupted = history;
    interrupted.push(point(t - 13 * H, 45, last.reset));
    interrupted.push(last);
    let low = usage(last, run(&interrupted));
    assert_eq!(low.report.unassigned, 35);
    assert_eq!(low.report.confidence, Confidence::Low);
    assert!(low.report.warning);
    assert!(low.report.peak_hour.is_none());
    assert!(alert(&low).is_none());
}
#[test]
fn today_does_not_inherit_last_weeks_hourly_habits_from_a_long_gap() {
    let t = noon();
    let mut rows = training(5, 12);
    for s in &mut rows {
        s.at -= 12 * DAY;
        s.reset -= 12 * DAY;
    }
    let r = analyze(&rows, point(t, 40, t + 2 * DAY), None);
    assert!(r.demand.is_none());
    assert_eq!(r.confidence, Confidence::Low);
}
