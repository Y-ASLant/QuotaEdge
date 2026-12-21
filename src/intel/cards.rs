//! Plan weekly work independently of optional expiry redemption.
use super::*;
pub const GUARD: i64 = 6 * 3600;
const READY: i64 = 10;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Plan {
    // Daily pace is measured in percentage points of the weekly allowance.
    Pace {
        expires: i64,
        goal: i64,
        next_day: i64,
    },
    Prepare(i64),
    Redeem(i64),
    Hold {
        expires_first: bool,
    },
    Verify,
}
pub fn plan(u: &Usage, at: i64) -> Option<Plan> {
    let cards = u.cards.view(at);
    if !u.has_week || u.reset <= at || cards.count.unwrap_or(0) == 0 {
        return None;
    }
    let deadline = match cards.next {
        Some(data::Expiry::Timed(t)) if t <= u.reset => Some(t),
        _ => None,
    };
    if u.reset - at <= GUARD {
        return Some(Plan::Hold {
            expires_first: deadline.is_some(),
        });
    }
    if watch::check_before_card(at) {
        return Some(Plan::Verify);
    }
    let expires = deadline?;
    if u.pct == 0 {
        return Some(Plan::Redeem(expires));
    }
    if u.pct <= READY {
        return Some(Plan::Prepare(expires));
    }
    // Derive a fixed target from account timestamps, never from poll time.
    // A late grant shortens the window. Never plan into the last six hours.
    let start = (u.reset - 7 * DAY).max(u.cards.grant_for(expires));
    let goal = (start + ((expires - start) / 2).min(3 * DAY)).min(u.reset - GUARD);
    // A rolling 24h target avoids counting a partial calendar day as a full day.
    let duration = (goal - at).max(DAY);
    let next_day = (u.pct * DAY + duration / 2) / duration;
    Some(Plan::Pace {
        expires,
        goal,
        next_day,
    })
}
impl Plan {
    pub fn inline(self) -> String {
        match self {
            Self::Pace { next_day, .. } => format!("24h 目标 {next_day}%"),
            Self::Prepare(_) => "用完后手动用卡".into(),
            Self::Redeem(_) => "可手动用卡".into(),
            Self::Hold { .. } => "临近重置 · 先等".into(),
            Self::Verify => "先核对重置".into(),
        }
    }
    pub fn guide(self, at: i64) -> (&'static str, String, String) {
        match self {
            Self::Pace { expires, goal, .. } => (
                "用卡计划",
                if goal > at {
                    format!("建议 {} 前用完", local(goal))
                } else {
                    "建议优先安排大任务".into()
                },
                format!("卡 {} 到期，额度用完就手动用卡。", local(expires)),
            ),
            Self::Prepare(t) => (
                "准备用卡",
                format!("卡 {} 到期", local(t)),
                "剩余额度不多了，用完就去用量页手动用卡。".into(),
            ),
            Self::Redeem(t) => (
                "额度用完",
                format!("卡 {} 到期", local(t)),
                "请打开用量页，优先使用最早到期的卡。".into(),
            ),
            Self::Hold { expires_first } => (
                "等待重置",
                "6 小时内将自然重置".into(),
                if expires_first {
                    "重置卡即将到期，但临近周重置，建议不用卡。".into()
                } else {
                    "先等周额度自然恢复，保留重置卡。".into()
                },
            ),
            Self::Verify => (
                "核对重置",
                "临近额外重置预告".into(),
                "先查看官方用量页，确认额度是否已恢复。".into(),
            ),
        }
    }
    pub fn notice(self, u: &Usage) -> Option<(String, &'static str, String)> {
        let at = u.updated;
        if let Some(t) = redeem::ticket(u, at) {
            if t.due() <= at + 600 {
                return None;
            }
            if let Self::Prepare(exp) | Self::Redeem(exp) | Self::Pace { expires: exp, .. } = self {
                if exp - at <= DAY || !matches!(self, Self::Pace { .. }) {
                    return Some((
                        format!("auto-card-{exp}"),
                        "重置卡已安排",
                        format!("预计 {} 自动使用，使用前会提醒。", local(t.due())),
                    ));
                }
            }
        }
        let (expires, stage, title, body) = match self {
            Self::Pace {
                expires,
                goal,
                next_day,
            } => {
                let remaining = expires - at;
                if remaining <= DAY {
                    let stage = if remaining <= 3 * 3600 { "3h" } else { "24h" };
                    (
                        expires,
                        stage,
                        "重置卡即将到期",
                        format!("{} 到期 · 用完额度后手动用卡", local(expires)),
                    )
                } else if goal <= at {
                    (
                        expires,
                        "due",
                        "优先安排大任务",
                        format!("卡 {} 到期 · 剩余 {}%", local(expires), u.pct),
                    )
                } else {
                    (
                        expires,
                        "pace",
                        "有卡将到期，提前安排任务",
                        format!("{} 前用完 · 24h 目标 {next_day}%", local(goal)),
                    )
                }
            }
            Self::Prepare(t) => {
                let stage = if t - at <= 3 * 3600 {
                    "near3"
                } else if t - at <= DAY {
                    "near24"
                } else {
                    "near"
                };
                (
                    t,
                    stage,
                    "额度快用完了",
                    format!("还剩 {}% · 卡 {} 到期", u.pct, local(t)),
                )
            }
            Self::Redeem(t) => {
                let stage = if t - at <= 3 * 3600 {
                    "use3"
                } else if t - at <= DAY {
                    "use24"
                } else {
                    "use"
                };
                (
                    t,
                    stage,
                    "周额度已用完",
                    format!("卡 {} 到期 · 可手动用卡", local(t)),
                )
            }
            Self::Hold { .. } | Self::Verify => return None,
        };
        Some((format!("card-{stage}-{}-{expires}", u.reset), title, body))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const H: i64 = 3600;
    fn fixture(t: i64, pct: i64) -> Usage {
        Usage {
            updated: t,
            profile: Some(1044),
            pct,
            reset: t + 7 * DAY,
            has_week: true,
            short: None,
            credits: String::new(),
            report: Default::default(),
            cards: data::Cards::read(
                &json!({"availableCount":1,"credits":[{"status":"available","expiresAt":t+5*DAY,"grantedAt":t-17*DAY}]}),
                t,
            ),
        }
    }
    #[test]
    fn five_day_card_has_a_fixed_sixty_hour_goal() {
        let t = now();
        let mut u = fixture(t, 100);
        let expires = t + 5 * DAY;
        let goal = t + 60 * H;
        assert_eq!(
            plan(&u, t),
            Some(Plan::Pace {
                expires,
                goal,
                next_day: 40
            })
        );
        u.pct = 60;
        u.updated = t + DAY;
        assert_eq!(
            plan(&u, t + DAY),
            Some(Plan::Pace {
                expires,
                goal,
                next_day: 40
            })
        );
        u.pct = 75;
        assert_eq!(
            plan(&u, t + DAY),
            Some(Plan::Pace {
                expires,
                goal,
                next_day: 50
            })
        );
        assert_eq!(
            plan(&u, goal + H),
            Some(Plan::Pace {
                expires,
                goal,
                next_day: 75
            })
        );
        assert!(plan(&u, expires).is_none());
        assert_eq!(u.report.daily, [None; 7]);
    }
    #[test]
    fn grant_time_earliest_card_and_expiry_rollover() {
        let t = now();
        let mut u = fixture(t, 80);
        u.reset = t + 4 * DAY;
        u.cards = data::Cards::read(
            &json!({"availableCount":3,"credits":[
                {"status":"available","expiresAt":t+3*DAY,"grantedAt":t},
                {"status":"redeemed","expiresAt":t+H},
                {"status":"available","expiresAt":t+DAY,"grantedAt":t},
                {"status":"available","expiresAt":null}
            ]}),
            t,
        );
        assert_eq!(
            plan(&u, t),
            Some(Plan::Pace {
                expires: t + DAY,
                goal: t + 12 * H,
                next_day: 80
            })
        );
        assert_eq!(
            plan(&u, t + DAY),
            Some(Plan::Pace {
                expires: t + 3 * DAY,
                goal: t + 36 * H,
                next_day: 80
            })
        );
        assert_eq!(plan(&u, t + 3 * DAY), None);
    }
    #[test]
    fn unknown_permanent_and_later_cards_do_not_create_deadlines() {
        let t = now();
        let mut u = fixture(t, 65);
        for v in [
            json!({}),
            json!({"availableCount":0}),
            json!({"availableCount":2}),
            json!({"availableCount":1,"credits":[{"status":"available","expiresAt":null}]}),
            json!({"availableCount":1,"credits":[{"status":"available","expiresAt":t+8*DAY}]}),
        ] {
            u.cards = data::Cards::read(&v, t);
            assert_eq!(plan(&u, t), None);
        }
    }
    #[test]
    fn only_empty_quota_prompts_redemption_and_never_in_guard() {
        let t = now();
        let mut u = fixture(t, 10);
        assert_eq!(plan(&u, t), Some(Plan::Prepare(t + 5 * DAY)));
        assert!(alert(&u).unwrap().0.starts_with("card-near"));
        u.pct = 0;
        assert_eq!(plan(&u, t), Some(Plan::Redeem(t + 5 * DAY)));
        assert!(alert(&u).unwrap().0.starts_with("card-use"));
        for remaining in [0, 5, 30, 98] {
            u.pct = remaining;
            u.reset = t + GUARD;
            assert_eq!(
                plan(&u, t),
                Some(Plan::Hold {
                    expires_first: false
                })
            );
            u.cards = data::Cards::read(
                &json!({"availableCount":1,"credits":[{"status":"available","expiresAt":t+H}]}),
                t,
            );
            assert_eq!(
                plan(&u, t),
                Some(Plan::Hold {
                    expires_first: true
                })
            );
            assert!(alert(&u).is_none_or(|(id, _, _)| id.starts_with("reset-")));
            u.cards = fixture(t, 0).cards;
        }
        u.reset = t;
        assert_eq!(plan(&u, t), None);
    }
    #[test]
    fn plan_supersedes_conflicting_usage_alerts() {
        let t = now();
        let mut u = fixture(t, 70);
        u.report.hour = Some(30);
        u.report.budget = 5;
        u.report.warning = true;
        u.report.confidence = Confidence::High;
        u.report.demand = Some(98.);
        assert!(alert(&u).unwrap().0.starts_with("card-pace"));
        assert_eq!(mood(&u), 0);
        for (delta, stage) in [(4 * DAY, "24h"), (5 * DAY - H, "3h")] {
            u.updated = t + delta;
            assert!(alert(&u).unwrap().0.starts_with(&format!("card-{stage}")));
        }
        u.updated = t + 5 * DAY;
        assert!(alert(&u).unwrap().0.starts_with("risk-"));
    }
    #[test]
    fn full_reset_announcement_requires_check() {
        let t = now();
        let u = fixture(t, 0);
        watch::demo(true);
        assert_eq!(plan(&u, t), Some(Plan::Verify));
        assert!(alert(&u).is_none());
        watch::demo(false);
        assert_eq!(plan(&u, t), Some(Plan::Redeem(t + 5 * DAY)));
    }
}
