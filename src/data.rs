use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
#[derive(Debug)]
pub struct Usage {
    pub profile: Option<u64>,
    pub report: crate::intel::Report,
    pub pct: i64,
    pub reset: i64,
    pub credits: String,
    pub cards: Cards,
    pub short: Option<i64>,
    pub updated: i64,
}
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
fn left(v: &Value) -> Option<i64> {
    Some((100. - v["usedPercent"].as_f64()?).clamp(0., 100.).round() as i64)
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Expiry {
    Timed(i64),
    Unlimited,
    Unknown,
}
#[derive(Debug, Default)]
pub struct Cards {
    count: Option<u64>,
    // Expiry and optional grant time, ordered by expiry. No redemption IDs.
    deadlines: Vec<(i64, i64)>,
    permanent: u64,
}
#[derive(Debug, PartialEq)]
pub struct CardView {
    pub count: Option<u64>,
    pub next: Option<Expiry>,
    pub partial: bool,
}
impl Cards {
    pub fn read(summary: &Value, at: i64) -> Self {
        let mut cards = Self {
            count: summary["availableCount"].as_u64(),
            ..Self::default()
        };
        if cards.count.unwrap_or(0) == 0 {
            return cards;
        }
        for row in summary["credits"].as_array().into_iter().flatten() {
            if row["status"] != "available" {
                continue;
            }
            match row.get("expiresAt") {
                Some(Value::Null) => cards.permanent += 1,
                Some(v) => {
                    if let Some(t) = v.as_i64().filter(|t| *t > at) {
                        let grant = row["grantedAt"]
                            .as_i64()
                            .filter(|g| (1..=at).contains(g))
                            .unwrap_or(0);
                        cards.deadlines.push((t, grant))
                    }
                }
                None => {}
            }
        }
        cards.deadlines.sort_unstable();
        cards
    }
    pub fn grant_for(&self, expires: i64) -> i64 {
        self.deadlines
            .iter()
            .find(|d| d.0 == expires)
            .map_or(0, |d| d.1)
    }
    // The service can return fewer details than availableCount. Keep only
    // timestamps and counts so an open popup can advance without another query.
    pub fn view(&self, at: i64) -> CardView {
        let elapsed = self.deadlines.partition_point(|&(t, _)| t <= at);
        let count = self.count.map(|n| n.saturating_sub(elapsed as u64));
        let partial = self.count.unwrap_or(0) > self.deadlines.len() as u64 + self.permanent;
        let next = match count {
            None | Some(0) => None,
            _ => Some(match self.deadlines.get(elapsed) {
                Some(&(t, _)) => Expiry::Timed(t),
                None if partial => Expiry::Unknown,
                None => Expiry::Unlimited,
            }),
        };
        CardView {
            count,
            next,
            partial,
        }
    }
}
#[test]
fn card_expiry_rollover() {
    use serde_json::json;
    let cards = Cards::read(
        &json!({"availableCount":4,"credits":[
            {"status":"redeemed","expiresAt":11},
            {"status":"available","expiresAt":5},
            {"status":"available","expiresAt":40},
            {"status":"available","expiresAt":20},
            {"status":"available","expiresAt":20},
            {"status":"available","expiresAt":null}
        ]}),
        10,
    );
    assert_eq!(
        cards.view(10),
        CardView {
            count: Some(4),
            next: Some(Expiry::Timed(20)),
            partial: false
        }
    );
    assert_eq!(
        cards.view(20),
        CardView {
            count: Some(2),
            next: Some(Expiry::Timed(40)),
            partial: false
        }
    );
    assert_eq!(
        cards.view(40),
        CardView {
            count: Some(1),
            next: Some(Expiry::Unlimited),
            partial: false
        }
    );
}
#[test]
fn card_expiry_partial() {
    use serde_json::json;
    let c = Cards::read(
        &json!({"availableCount":2,"credits":[{"status":"available","expiresAt":30}]}),
        10,
    );
    assert!(c.view(10).partial);
    assert_eq!(c.view(10).next, Some(Expiry::Timed(30)));
    assert_eq!(c.view(30).next, Some(Expiry::Unknown));
    assert_eq!(
        Cards::read(&json!({"availableCount":0}), 10).view(10).next,
        None
    );
    assert_eq!(
        Cards::read(&json!({"availableCount":1}), 10).view(10).next,
        Some(Expiry::Unknown)
    );
}
fn parse(r: Value) -> Option<Usage> {
    let b = r
        .pointer("/rateLimitsByLimitId/codex")
        .filter(|v| v.is_object())
        .unwrap_or(&r["rateLimits"]);
    let window = |n| {
        [&b["primary"], &b["secondary"]]
            .into_iter()
            .find(|v| v["windowDurationMins"] == n)
    };
    let w = window(10080)?;
    let c = &b["credits"];
    let credits = if c["unlimited"] == true {
        "不限".into()
    } else {
        c["balance"].as_str().unwrap_or("—").to_string()
    };
    let updated = now();
    let cards = Cards::read(&r["rateLimitResetCredits"], updated);
    let profile = r["accountId"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(|id| {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (id, b["planType"].as_str()).hash(&mut h);
            h.finish()
        });
    Some(Usage {
        profile,
        report: Default::default(),
        pct: left(w)?,
        reset: w["resetsAt"].as_i64()?,
        credits,
        cards,
        short: window(300).and_then(left),
        updated,
    })
}
fn protocol(
    mut input: impl Write,
    output: impl std::io::Read,
    quota: mpsc::Sender<Usage>,
    force_tokens: bool,
) -> Option<crate::intel::Tokens> {
    let mut lines = BufReader::new(output).lines();
    let mut receive = |id: i32| -> Option<Value> {
        for line in lines.by_ref() {
            let v: Value = serde_json::from_str(&line.ok()?).ok()?;
            if v["id"] == id {
                return v.get("result").cloned();
            }
        }
        None
    };
    let init = serde_json::json!({
        "id": 1, "method": "initialize",
        "params": {"clientInfo": {"name": "quota-edge", "version": env!("CARGO_PKG_VERSION")}}
    });
    writeln!(input, "{init}").ok()?;
    receive(1)?;
    input
        .write_all(
            br#"{"method":"initialized","params":{}}
{"id":2,"method":"account/rateLimits/read","params":{}}
"#,
        )
        .ok()?;
    let current = parse(receive(2)?)?;
    let needs_tokens = force_tokens || crate::intel::need_tokens(current.profile);
    quota.send(current).ok()?;
    if !needs_tokens {
        return None;
    }
    input
        .write_all(b"{\"id\":3,\"method\":\"account/usage/read\",\"params\":{}}\n")
        .ok()?;
    crate::intel::Tokens::parse(receive(3)?)
}
#[cfg(windows)]
pub fn executable() -> Option<std::path::PathBuf> {
    std::env::var_os("QUOTA_EDGE_CODEX")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            let root = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
                .join(r"OpenAI\Codex\bin");
            std::fs::read_dir(root)
                .ok()?
                .flatten()
                .map(|x| x.path().join("codex.exe"))
                .filter(|p| p.is_file())
                .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
        })
        .or_else(|| {
            let path = std::env::var_os("PATH")?;
            std::env::split_paths(&path)
                .filter(|dir| dir.is_absolute())
                .map(|dir| dir.join("codex.exe"))
                .find(|exe| exe.is_file())
        })
        .filter(|exe| exe.is_absolute() && exe.is_file())
}
#[cfg(target_os = "macos")]
pub fn executable() -> Option<std::path::PathBuf> {
    use std::{os::unix::fs::PermissionsExt, path::PathBuf};
    let runnable = |p: &PathBuf| {
        p.is_absolute()
            && p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if let Some(path) = std::env::var_os("QUOTA_EDGE_CODEX") {
        return Some(PathBuf::from(path)).filter(runnable);
    }
    let mut candidates = vec![
        PathBuf::from("/Applications/Codex.app/Contents/Resources/codex"),
        PathBuf::from("/Applications/ChatGPT.app/Contents/Resources/codex"),
        PathBuf::from("/opt/homebrew/bin/codex"),
        PathBuf::from("/usr/local/bin/codex"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        candidates.push(home.join("Applications/Codex.app/Contents/Resources/codex"));
        candidates.push(home.join(".local/bin/codex"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|d| d.join("codex")));
    }
    candidates.into_iter().find(runnable)
}
// A valid quota is a success even if the optional statistics fail.
pub fn read(
    force_tokens: bool,
    publish: impl FnOnce(Usage),
) -> Option<Option<crate::intel::Tokens>> {
    let exe = executable()?;
    let mut command = Command::new(exe);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    #[cfg(target_os = "macos")]
    command.current_dir("/").env(
        "PATH",
        format!(
            "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:{}",
            std::env::var("PATH").unwrap_or_default()
        ),
    );
    let mut child = command
        .arg("app-server")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let (tx, rx) = mpsc::channel();
    let (stats, extra) = mpsc::channel();
    let (i, o) = (child.stdin.take()?, child.stdout.take()?);
    thread::spawn(move || {
        let _ = stats.send(protocol(i, o, tx, force_tokens));
    });
    let result = rx
        .recv_timeout(Duration::from_secs(18))
        .ok()
        .map(|current| {
            publish(current);
            extra.recv_timeout(Duration::from_secs(30)).ok().flatten()
        });
    let _ = child.kill();
    let _ = child.wait();
    result
}
#[test]
fn supports_week_in_either_slot() {
    for key in ["primary", "secondary"] {
        let v = serde_json::json!({"rateLimits":{key:{"windowDurationMins":10080,"usedPercent":89,"resetsAt":123}}});
        let u = parse(v).unwrap();
        assert_eq!(u.pct, 11);
        assert!(u.short.is_none());
        assert_eq!(u.cards.view(now()).count, None);
    }
    assert!(parse(Value::Null).is_none());
}
#[test]
fn quota_survives_missing_statistics() {
    let (tx, rx) = mpsc::channel();
    let responses = br#"{"id":1,"result":{}}
{"id":2,"result":{"rateLimits":{"secondary":{"windowDurationMins":10080,"usedPercent":7,"resetsAt":123}}}}
{"id":3,"error":{"code":-32601}}
"#;
    let mut out = Vec::new();
    assert!(protocol(&mut out, &responses[..], tx, true).is_none());
    assert_eq!(rx.recv().unwrap().pct, 93);
    assert!(String::from_utf8(out)
        .unwrap()
        .contains("account/usage/read"));
}
