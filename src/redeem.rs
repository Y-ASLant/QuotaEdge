//! Explicitly opted-in, account-specific expiry redemption. Never let the
//! service choose a card. Only the fresh read in the same session supplies its ID.
use super::*;
use serde_json::{json, Value};
use std::{
    cell::Cell,
    fs,
    io::{BufRead, BufReader, Write},
};
#[cfg(not(test))]
use std::{sync::mpsc, time::Duration};
#[path = "redeem_dialog.rs"]
mod dialog;
pub use dialog::{dismiss_panel, panel_key, panel_open, settings};

pub const TIMER: usize = 15;
pub const FINISHED: u32 = WM_APP + 47;
const WARN: i64 = 60;
const MIN_NOTICE: i64 = 15;
const MAX_MINUTES: u32 = 12 * 60;
pub fn lead_time(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} 分钟"),
        (h, 0) => format!("{h} 小时"),
        (h, m) => format!("{h} 小时 {m} 分钟"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefs {
    pub enabled: bool,
    pub minutes: u32,
    skipped: i64,
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            enabled: false,
            minutes: 10,
            skipped: 0,
        }
    }
}
fn file(owner: u64) -> std::path::PathBuf {
    path().join("auto-reset").join(format!("{owner:016x}.txt"))
}
fn decode(s: &str) -> Option<Prefs> {
    let fields = s.split_whitespace().collect::<Vec<_>>();
    let [flag, minutes, skipped] = fields.as_slice() else {
        return None;
    };
    let enabled = match *flag {
        "on" => true,
        "off" => false,
        _ => return None,
    };
    let minutes = minutes.parse().ok()?;
    let skipped = skipped.parse().ok()?;
    // Keep existing 24-hour settings intact until the user saves the new slider.
    if !(1..=1440).contains(&minutes) || skipped < 0 {
        return None;
    }
    Some(Prefs {
        enabled,
        minutes,
        skipped,
    })
}
pub fn load(owner: u64) -> Prefs {
    fs::read_to_string(file(owner))
        .ok()
        .and_then(|s| decode(&s))
        .unwrap_or_default()
}
fn write(owner: u64, p: Prefs) -> std::io::Result<()> {
    let dest = file(owner);
    fs::create_dir_all(dest.parent().unwrap())?;
    let tmp = dest.with_extension("tmp");
    fs::write(
        &tmp,
        format!(
            "{} {} {}\n",
            if p.enabled { "on" } else { "off" },
            p.minutes,
            p.skipped
        ),
    )?;
    fs::rename(tmp, dest)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Card {
    pub expires: i64,
    key: [u8; 16],
}
impl Card {
    fn uuid(self) -> String {
        let n = u128::from_be_bytes(self.key);
        let s = format!("{n:032x}");
        format!(
            "{}-{}-{}-{}-{}",
            &s[..8],
            &s[8..12],
            &s[12..16],
            &s[16..20],
            &s[20..]
        )
    }
}
// Derive one stable UUIDv8 for this card across devices and restarts. Never
// log a response, opaque ID or key. Resolve equal deadlines in a stable order.
pub fn candidate(s: &Value, at: i64) -> Option<(Card, &str)> {
    if s["availableCount"].as_u64()? == 0 {
        return None;
    }
    let (expires, id) = s["credits"]
        .as_array()?
        .iter()
        .filter_map(|v| {
            if v["status"] != "available" || v["resetType"] != "codexRateLimits" {
                return None;
            }
            let t = v["expiresAt"].as_i64()?;
            let id = v["id"].as_str()?;
            (t > at && t < 253402300800 && !id.trim().is_empty()).then_some((t, id))
        })
        .min()?;
    let digest = update::digest(format!("quota-edge/earned-reset/v1/{id}").as_bytes())?;
    let mut key: [u8; 16] = digest[..16].try_into().ok()?;
    key[6] = (key[6] & 0x0f) | 0x80;
    key[8] = (key[8] & 0x3f) | 0x80;
    Some((Card { expires, key }, id))
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket {
    owner: u64,
    card: Card,
    minutes: u32,
}
impl Ticket {
    pub fn due(self) -> i64 {
        self.card.expires - i64::from(self.minutes) * 60
    }
}
pub fn ticket(u: &Usage, at: i64) -> Option<Ticket> {
    let prefs = u.cards.prefs;
    let card = u.cards.target?;
    if !prefs.enabled
        || prefs.skipped == card.expires
        || card.expires <= at
        || u.cards.view(at).next != Some(data::Expiry::Timed(card.expires))
    {
        return None;
    }
    Some(Ticket {
        owner: u.profile?,
        card,
        minutes: prefs.minutes,
    })
}
fn has_spend(u: &Usage, at: i64) -> bool {
    let m = u.meters(at);
    [m.five, m.week].into_iter().flatten().any(|n| n < 100)
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Outcome {
    Reset,
    Already,
    Full,
    Gone,
    Changed,
    Unknown,
}
impl Outcome {
    fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Reset => ("已自动使用 1 张重置卡", "正在重新查询账号的实际额度。"),
            Self::Already => ("这张重置卡已使用", "本次没有重复扣卡，正在刷新额度。"),
            Self::Full => ("本次未使用重置卡", "当前没有可重置的额度。"),
            Self::Gone => ("重置卡已不可用", "没有使用其他卡，请查看用量页。"),
            Self::Changed => ("已停止本次自动用卡", "账号、设置或可用卡发生变化。"),
            Self::Unknown => ("未能确认用卡结果", "请核对官方用量页，避免重复用卡。"),
        }
    }
}
fn transact(t: Ticket, mut input: impl Write, output: impl std::io::Read) -> Option<Outcome> {
    let mut lines = BufReader::new(output).lines();
    let raw = data::read_limits(&mut input, &mut lines)?;
    let Some(u) = data::parse(raw.clone()) else {
        return Some(Outcome::Changed);
    };
    let at = now();
    if at < t.due() || ticket(&u, at) != Some(t) {
        return Some(Outcome::Changed);
    }
    if !has_spend(&u, at) {
        return Some(Outcome::Full);
    }
    let (card, id) = candidate(&raw["rateLimitResetCredits"], at)?;
    if card != t.card || now() >= card.expires || load(t.owner) != u.cards.prefs {
        return Some(Outcome::Changed);
    }
    let req = json!({"method":"account/rateLimitResetCredit/consume","id":4,
        "params":{"creditId":id,"idempotencyKey":card.uuid()}});
    writeln!(input, "{req}").ok()?;
    input.flush().ok()?;
    Some(match data::receive(&mut lines, 4)?["outcome"].as_str()? {
        "reset" => Outcome::Reset,
        "alreadyRedeemed" => Outcome::Already,
        "nothingToReset" => Outcome::Full,
        "noCredit" => Outcome::Gone,
        _ => Outcome::Unknown,
    })
}
#[cfg(not(test))]
fn execute(t: Ticket) -> Option<Outcome> {
    let mut child = data::connect()?;
    let (tx, rx) = mpsc::channel();
    let (i, o) = (child.stdin.take()?, child.stdout.take()?);
    thread::spawn(move || {
        let _ = tx.send(transact(t, i, o));
    });
    let result = rx.recv_timeout(Duration::from_secs(22)).ok().flatten();
    let _ = child.kill();
    let _ = child.wait();
    result
}
#[cfg(test)]
fn execute(_: Ticket) -> Option<Outcome> {
    panic!("no real redemption in tests")
}

thread_local! {
    static ARMED:Cell<Option<(Ticket,i64)>>=const{Cell::new(None)};
    static ACTIVE:Cell<Option<Ticket>>=const{Cell::new(None)};
    static FINISHED_CARD:Cell<Option<Ticket>>=const{Cell::new(None)};
    static EDITING:Cell<bool>=const{Cell::new(false)};
}
static RESULT: Mutex<Option<Outcome>> = Mutex::new(None);
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Wait(i64),
    Read,
    Warn(i64),
    Commit,
    TooLate,
}
fn step(t: Ticket, at: i64, updated: i64, spend: bool, armed: Option<(Ticket, i64)>) -> Step {
    if at < t.due() - WARN {
        return Step::Wait(t.due() - WARN - at);
    }
    if let Some((ticket, go)) = armed.filter(|(ticket, _)| *ticket == t) {
        if at < go {
            return Step::Wait(go - at);
        }
        if at < ticket.card.expires && at - go < 60 {
            return Step::Commit;
        }
    }
    if t.card.expires - at <= MIN_NOTICE + 2 {
        return Step::TooLate;
    }
    if at - updated > 20 {
        return Step::Read;
    }
    if !spend {
        return Step::Wait(if t.card.expires - at > 600 {
            240
        } else {
            45.min((t.card.expires - at - MIN_NOTICE - 3).max(5))
        });
    }
    Step::Warn(t.due().max(at + MIN_NOTICE))
}
unsafe fn later(bar: HWND, seconds: i64) {
    SetTimer(bar, TIMER, (seconds.clamp(1, 600) * 1000) as u32 + 80, None);
}
// Defer an update if a card is being edited or redeemed, or is about to be used.
pub fn busy_for_update() -> bool {
    if EDITING.get() || ACTIVE.get().is_some() || ARMED.get().is_some() {
        return true;
    }
    let at = now();
    DATA.lock()
        .unwrap()
        .as_ref()
        .and_then(|u| ticket(u, at))
        .is_some_and(|t| FINISHED_CARD.get() != Some(t) && (t.due() - at).abs() <= 180)
}
pub unsafe fn disarm() {
    ARMED.set(None);
    watch::notice::close_warning();
}
pub unsafe fn tick(bar: HWND) {
    KillTimer(bar, TIMER);
    if EDITING.get() || ACTIVE.get().is_some() {
        return;
    }
    let at = now();
    let state = DATA
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|u| Some((ticket(u, at)?, u.updated, has_spend(u, at))));
    let Some((t, updated, spend)) = state else {
        disarm();
        return;
    };
    if FINISHED_CARD.get() == Some(t) {
        disarm();
        return;
    }
    if ARMED.get().is_some_and(|(old, _)| old != t) {
        disarm();
    }
    if FAILED.load(Relaxed) || at - updated > 600 {
        disarm();
        later(bar, 30);
        if t.due() - WARN <= at && !BUSY.load(Relaxed) {
            refresh(bar);
        }
        return;
    }
    match step(t, at, updated, spend, ARMED.get()) {
        Step::Wait(n) => later(bar, n),
        Step::Read => {
            later(bar, 3);
            refresh(bar);
        }
        Step::Warn(go) => {
            disarm();
            if watch::notice::warn(bar, go) {
                ARMED.set(Some((t, go)));
                later(bar, go - at);
            } else {
                later(bar, 5);
            }
        }
        Step::TooLate => {
            disarm();
            FINISHED_CARD.set(Some(t));
            if spend {
                watch::notice::coach(
                    bar,
                    "重置卡即将到期",
                    "预留提醒时间不足，请及时手动核对。".into(),
                );
            }
        }
        Step::Commit => {
            if BUSY.swap(true, Relaxed) {
                later(bar, 1);
                return;
            }
            disarm();
            ACTIVE.set(Some(t));
            let hwnd = bar as usize;
            thread::spawn(move || {
                let result = execute(t).unwrap_or(Outcome::Unknown);
                *RESULT.lock().unwrap() = Some(result);
                PostMessageW(hwnd as HWND, FINISHED, 0, 0);
            });
        }
    }
}
pub unsafe fn finish(bar: HWND) {
    let Some(t) = ACTIVE.take() else { return };
    let outcome = RESULT.lock().unwrap().take().unwrap_or(Outcome::Unknown);
    FINISHED_CARD.set(Some(t));
    let (title, body) = outcome.label();
    watch::notice::result(bar, title, body);
    BUSY.store(false, Relaxed);
    // Always fetch again, even on a timeout. Never infer a new balance.
    refresh(bar);
}
pub unsafe fn skip(bar: HWND) {
    let Some((t, _)) = ARMED.take() else { return };
    KillTimer(bar, TIMER);
    FINISHED_CARD.set(Some(t));
    // Skip the full group sharing this expiry so a refresh cannot use a sibling.
    let mut p = load(t.owner);
    p.skipped = t.card.expires;
    let saved = write(t.owner, p).is_ok();
    if let Some(u) = DATA
        .lock()
        .unwrap()
        .as_mut()
        .filter(|u| u.profile == Some(t.owner))
    {
        u.cards.prefs = p;
    }
    watch::notice::result(
        bar,
        "本次已跳过",
        if saved {
            "本机不会自动使用这批同一时刻到期的卡。"
        } else {
            "保存失败，重启后请重新确认设置。"
        },
    );
    overview::redraw();
    PostMessageW(bar, WM_TIMER, 3, 0);
}
pub fn status(u: &Usage, at: i64) -> Option<String> {
    let p = u.cards.prefs;
    if !p.enabled {
        return None;
    }
    if let Some(t) = ticket(u, at) {
        return Some(if ACTIVE.get() == Some(t) {
            "正在核对额度".into()
        } else if FINISHED_CARD.get() == Some(t) {
            "请核对用量页".into()
        } else if let Some((_, go)) = ARMED.get().filter(|(v, _)| *v == t) {
            format!("{} 使用", local(go))
        } else if t.due() <= at {
            if has_spend(u, at) {
                "等待核对".into()
            } else {
                "额度已满".into()
            }
        } else {
            local(t.due())
        });
    }
    match u.cards.view(at).next {
        Some(data::Expiry::Timed(t)) if p.skipped == t => Some("本次已跳过".into()),
        Some(data::Expiry::Timed(_)) => Some("缺少可用卡信息".into()),
        _ => None,
    }
}
#[cfg(test)]
#[path = "redeem_tests.rs"]
mod tests;
