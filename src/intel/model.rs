//! All quota measurements come from the account's remaining percentage.
//! Token history only nudges relative day weights, never measured spending.
use super::*;

const CONTINUOUS: i64 = 20 * 60;
const HOUR: i64 = 3600;
#[derive(Debug, Default, Clone)]
struct Day {
    used: i64,
    recovered: i64,
    covered: i64,
    hours: [i64; 24],
}
#[derive(Debug, Default, Clone)]
pub(super) struct Observations {
    days: BTreeMap<i64, Day>,
    unplaced: i64,
}
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum Confidence {
    #[default]
    Low,
    Medium,
    High,
}
impl Confidence {
    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "低",
            Self::Medium => "中",
            Self::High => "高",
        }
    }
}
fn weekday(day: i64) -> usize {
    (day + 4).rem_euclid(7) as usize
}
fn weekend(day: i64) -> bool {
    matches!(weekday(day), 0 | 6)
}

// Compare like weekdays over four completed weeks. Downweight single-day
// outliers and sparse weekdays. Today's partial bucket must not bias its budget.
#[derive(Debug, Clone)]
pub struct Pattern {
    pub count: usize,
    pub today: f64,
    factors: [f64; 7],
}
impl Pattern {
    fn read(t: &Tokens, at: i64) -> Option<Self> {
        let current = wall(at);
        let today = current / DAY;
        let noon = at - current % DAY + 12 * HOUR;
        let mut values = Vec::new();
        for ago in 1..=28 {
            let date = iso(noon - ago * DAY);
            if let Some(&n) = t.daily.get(&date) {
                values.push((weekday(today - ago), n as f64));
            }
        }
        let count = values.len();
        if count < 14 || values.iter().filter(|(_, v)| *v > 0.).count() < 7 {
            return None;
        }
        let mut positive = values
            .iter()
            .map(|v| v.1)
            .filter(|n| *n > 0.)
            .collect::<Vec<_>>();
        positive.sort_by(f64::total_cmp);
        let cap = positive[(positive.len() - 1) / 2] * 3.;
        let mut sum = [0.; 7];
        let mut counts = [0; 7];
        for (i, n) in values {
            sum[i] += n.min(cap);
            counts[i] += 1;
        }
        let mean = sum.iter().sum::<f64>() / count as f64;
        let mut factors = [1.; 7];
        for i in 0..7 {
            if counts[i] >= 2 {
                // Shrink the weekday's activity towards average. No absolute
                // token-to-quota exchange rate is inferred.
                let rel = sum[i] / (mean * counts[i] as f64);
                factors[i] = 1. + ((rel - 1.) * 0.35).clamp(-0.20, 0.20);
            }
        }
        Some(Self {
            count,
            today: factors[weekday(today)],
            factors,
        })
    }
    pub fn activity(&self) -> &'static str {
        if self.today > 1.05 {
            "通常较忙"
        } else if self.today < 0.95 {
            "通常较闲"
        } else {
            "接近平常"
        }
    }
}

pub(super) fn analyze(samples: &[Sample], last: Sample, tokens: Option<Tokens>) -> Report {
    let mut r = Report {
        tokens,
        ..Report::default()
    };
    let today = wall(last.at) / DAY;
    // Rebuild from ordered, adjacent observations only. Remember the lowest
    // remaining value in a cycle so a stale upward correction cannot be
    // counted as a second spend. Official remaining is never overwritten.
    let mut prev: Option<Sample> = None;
    let mut floor = 100;
    for &b in samples {
        if b.at > last.at || b.reset <= b.at || prev.is_some_and(|a| a.at >= b.at) {
            continue;
        }
        let Some(a) = prev.replace(b) else {
            floor = b.pct;
            continue;
        };
        let dt = b.at - a.at;
        let at = wall(b.at);
        let day = at / DAY;
        let recent = day >= today - 6;
        let gap = dt > CONTINUOUS || b.boundary == Boundary::Gap;
        if b.boundary == Boundary::Pause || a.reset != b.reset || b.at >= a.reset {
            if b.boundary != Boundary::Pause && recent && gap {
                r.skipped += 1;
            }
            floor = b.pct;
            continue;
        }
        let delta = floor - b.pct;
        if delta < 0 {
            continue;
        }
        floor = b.pct;
        if day != wall(a.at) / DAY {
            // The interval straddles calendar dates. Preserve the difference
            // separately without inventing a day, hour, device or price.
            r.observed.unplaced += delta;
            if recent {
                r.unassigned += delta;
            }
            continue;
        }
        let d = r.observed.days.entry(day).or_default();
        if gap {
            d.recovered += delta;
            if recent {
                r.recovered += delta;
            }
        } else {
            d.covered += dt;
            d.hours[(at % DAY / HOUR) as usize] += delta;
            if a.at >= last.at - HOUR {
                *r.hour.get_or_insert(0) += delta;
            }
        }
        d.used += delta;
    }
    for i in 0..7 {
        if let Some(d) = r.observed.days.get(&(today - 6 + i as i64)) {
            r.daily[i] = Some(d.used);
            r.backfill[i] = d.recovered;
        }
    }
    r.minutes = r.observed.days.get(&today).map_or(0, |d| d.covered / 60);
    forecast(&mut r, last);
    r
}

// Reapply the forecast when the asynchronous Token reply arrives. It never
// appends a sample, changes an observed total or queues another notification.
pub fn attach_tokens(u: &mut Usage, tokens: Tokens) {
    u.report.tokens = Some(tokens);
    if !u.has_week || u.reset <= u.updated {
        return;
    }
    forecast(
        &mut u.report,
        Sample {
            at: u.updated,
            pct: u.pct,
            reset: u.reset,
            boundary: Boundary::Normal,
        },
    );
}
fn forecast(r: &mut Report, last: Sample) {
    r.confidence = Confidence::Low;
    r.peak_hour = None;
    r.demand = None;
    r.exhaust = None;
    r.warning = false;
    let current = wall(last.at);
    let today = current / DAY;
    let horizon = (last.reset - last.at).clamp(0, 7 * DAY);
    let end_day = wall(last.at + (horizon - 1).max(0)) / DAY;
    r.pattern = r.tokens.as_ref().and_then(|t| Pattern::read(t, last.at));
    let factor = |d| r.pattern.as_ref().map_or(1., |p| p.factors[weekday(d)]);
    let total_weight = (today..=end_day.max(today)).map(factor).sum::<f64>();
    r.budget = if end_day <= today {
        last.pct
    } else {
        (last.pct as f64 * factor(today) / total_weight).floor() as i64
    };
    let train = r
        .observed
        .days
        .iter()
        .filter(|(d, v)| **d < today && v.covered >= 6 * HOUR)
        .collect::<Vec<_>>();
    r.days = train.len();
    if r.days < 3 || horizon == 0 {
        return;
    }
    let mut sum = [0.; 24];
    let mut weight = 0.;
    let mut group = [[0.; 24]; 2];
    let mut weights = [0.; 2];
    let (mut covered, mut known, mut imprecise, mut recent) = (0, 0, r.observed.unplaced, 0);
    for (&day, d) in train {
        let w = 0.5f64.powf((today - day) as f64 / 14.);
        let g = weekend(day) as usize;
        if today - day <= 7 {
            recent += 1;
        }
        covered += d.covered;
        known += d.used;
        imprecise += d.recovered;
        weight += w;
        weights[g] += w;
        for i in 0..24 {
            // Recovered usage informs the day's total, never a specific hour.
            let v = w * (d.hours[i] as f64 + d.recovered as f64 / 24.);
            sum[i] += v;
            group[g][i] += v;
        }
    }
    let avg = sum.iter().sum::<f64>() / weight;
    if avg < 0.5 || recent == 0 {
        return;
    }
    let uncertain = imprecise as f64 / (known + r.observed.unplaced).max(1) as f64;
    let hours = covered / (r.days as i64 * HOUR);
    // One overnight reset or a small midnight delta lowers confidence
    // without discarding a full week of otherwise good observations.
    let recent_use = r.daily.iter().flatten().sum::<i64>() + r.unassigned;
    let missing_share = (r.unassigned + r.recovered) as f64 / recent_use.max(1) as f64;
    r.confidence =
        if recent < 2 || uncertain > 0.4 || missing_share > 0.4 || r.skipped > 1 || hours < 8 {
            Confidence::Low
        } else if r.days >= 7
            && recent >= 5
            && hours >= 16
            && uncertain <= 0.1
            && r.recovered == 0
            && r.skipped == 0
            && r.unassigned == 0
        {
            Confidence::High
        } else {
            Confidence::Medium
        };
    if r.confidence != Confidence::Low {
        r.peak_hour = (0..24)
            .max_by(|&a, &b| sum[a].total_cmp(&sum[b]))
            .map(|v| v as i64);
    }
    let mut projected = 0.;
    let mut rest_today = 0.;
    let mut t = last.at;
    // Normalize over the week to change the timing, not the learned volume.
    let normal = (0..7).map(factor).sum::<f64>() / 7.;
    while t < last.at + horizon {
        let w = wall(t);
        let day = w / DAY;
        let bucket = (w % DAY / HOUR) as usize;
        let dt = (HOUR - w % HOUR).min(last.at + horizon - t);
        let g = weekend(day) as usize;
        let rate = (group[g][bucket] + 3. * sum[bucket] / weight) / (weights[g] + 3.);
        let step =
            (rate * 0.85 + avg * 0.15 / 24.) * factor(day) / normal * dt as f64 / HOUR as f64;
        if r.exhaust.is_none() && projected + step >= last.pct as f64 {
            r.exhaust = Some(t + ((last.pct as f64 - projected) / step * dt as f64).round() as i64);
        }
        projected += step;
        if day == today {
            rest_today += step;
        }
        t += dt;
    }
    r.demand = Some(projected);
    r.warning = projected > last.pct as f64 + 2.;
    if projected > 0. {
        r.budget = (last.pct as f64 * rest_today / projected).round() as i64;
    }
}
