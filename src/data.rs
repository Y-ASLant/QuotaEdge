use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
#[derive(Debug)]
pub struct Usage {
    pub pct: i64,
    pub reset: i64,
    pub credits: String,
    pub cards: String,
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
    let cards = r["rateLimitResetCredits"]["availableCount"]
        .as_u64()
        .map(|n| format!("{n} 张"))
        .unwrap_or("—".into());
    Some(Usage {
        pct: left(w)?,
        reset: w["resetsAt"].as_i64()?,
        credits,
        cards,
        short: window(300).and_then(left),
        updated: now(),
    })
}
fn protocol(mut input: impl Write, output: impl std::io::Read) -> Option<Usage> {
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
    input.write_all(br#"{"id":1,"method":"initialize","params":{"clientInfo":{"name":"quota-edge","version":"1.1.0"}}}
"#).ok()?;
    receive(1)?;
    input
        .write_all(
            br#"{"method":"initialized","params":{}}
{"id":2,"method":"account/rateLimits/read","params":{}}
"#,
        )
        .ok()?;
    parse(receive(2)?)
}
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
pub fn read() -> Option<Usage> {
    let exe = executable()?;
    let mut child = Command::new(exe)
        .args(["app-server", "--stdio"])
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let (tx, rx) = mpsc::channel();
    let (i, o) = (child.stdin.take()?, child.stdout.take()?);
    thread::spawn(move || {
        let _ = tx.send(protocol(i, o));
    });
    let result = rx.recv_timeout(Duration::from_secs(18)).ok().flatten();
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
        assert_eq!(u.cards, "—");
    }
    assert!(parse(Value::Null).is_none());
}
