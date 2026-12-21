use super::*;
use std::{
    fs,
    io::{Read, Write},
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::PathBuf,
    process::Command,
};
use windows_sys::Win32::{
    Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE},
    System::SystemInformation::GetSystemDirectoryW,
};
pub const NOTIFY: u32 = WM_APP + 42;
const API: &str = "https://api.github.com/repos/zaixsen/QuotaEdge/releases/latest";
const ROOT: &str = "https://github.com/zaixsen/QuotaEdge/releases/download";
const VERSION: &str = env!("CARGO_PKG_VERSION");
static ACTIVE: AtomicBool = AtomicBool::new(false);
static RESULT: Mutex<Option<Event>> = Mutex::new(None);
#[derive(Clone, Debug)]
struct Release {
    v: String,
    size: usize,
    hash: String,
}
impl Release {
    fn filename(&self) -> String {
        format!("QuotaEdge-{}-x64-Setup.exe", self.v)
    }
    fn url(&self) -> String {
        format!("{ROOT}/v{}/{}", self.v, self.filename())
    }
}
enum Event {
    Check(bool, Result<Option<Release>, String>),
    Downloaded(Release, Result<PathBuf, String>),
}
fn version(s: &str) -> Option<[u32; 3]> {
    let mut fields = s.split('.');
    let mut nums = [0; 3];
    for v in &mut nums {
        let text = fields.next()?;
        *v = text.parse().ok()?;
        if v.to_string() != text {
            return None;
        }
    }
    fields.next().is_none().then_some(nums)
}
fn parse(raw: &[u8], current: &str) -> Result<Option<Release>, String> {
    let j: serde_json::Value =
        serde_json::from_slice(raw).map_err(|_| "无法读取 GitHub 发布信息。")?;
    if j["prerelease"] != false || j["draft"] != false {
        return Ok(None);
    }
    let v = j["tag_name"]
        .as_str()
        .and_then(|s| s.strip_prefix('v'))
        .ok_or("发布标签格式异常。")?;
    let Some(latest) = version(v) else {
        return Ok(None);
    };
    if latest <= version(current.split('+').next().unwrap()).ok_or("当前版本号无效。")? {
        return Ok(None);
    }
    let mut r = Release {
        v: v.into(),
        size: 0,
        hash: String::new(),
    };
    let assets = j["assets"].as_array().ok_or("发布信息缺少安装包列表。")?;
    let Some(a) = assets
        .iter()
        .find(|a| a["name"] == r.filename() && a["state"] == "uploaded")
    else {
        return Ok(None);
    };
    if a["browser_download_url"] != r.url() {
        return Err("安装包来源不符合预期。".into());
    }
    r.size = a["size"]
        .as_u64()
        .filter(|n| (1..=64 * 1024 * 1024).contains(n))
        .ok_or("安装包大小异常。")? as usize;
    r.hash = a["digest"]
        .as_str()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or("未找到安装包 SHA-256，已暂停更新。")?
        .to_ascii_lowercase();
    Ok(Some(r))
}
pub(super) fn get(url: &str, max: usize) -> Result<Vec<u8>, String> {
    let mut dir = [0u16; 1024];
    let n = unsafe { GetSystemDirectoryW(dir.as_mut_ptr(), 1024) } as usize;
    if n == 0 || n >= dir.len() {
        return Err("无法定位 Windows 系统目录。".into());
    }
    let curl = PathBuf::from(String::from_utf16_lossy(&dir[..n])).join("curl.exe");
    let mut child = Command::new(curl)
        .args([
            "-q",
            "--fail",
            "--silent",
            "--location",
            "--max-redirs",
            "5",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--connect-timeout",
            "12",
            "--max-time",
            if url.starts_with(ROOT) { "120" } else { "25" },
            "--max-filesize",
            &max.to_string(),
            "-A",
            "QuotaEdge-Windows",
            url,
        ])
        .creation_flags(0x08000000)
        .stdout(std::process::Stdio::piped())
        .stdin(std::process::Stdio::null())
        .spawn()
        .map_err(|_| "无法启动 Windows 自带的 curl。")?;
    let mut buf = Vec::new();
    let result = child
        .stdout
        .take()
        .unwrap()
        .take(max as u64 + 1)
        .read_to_end(&mut buf);
    if !child.wait().is_ok_and(|s| s.success()) || result.is_err() || buf.len() > max {
        return Err("连接 GitHub 失败或请求受限，请稍后重试。".into());
    }
    Ok(buf)
}
fn valid(bytes: &[u8], r: &Release) -> bool {
    if bytes.len() != r.size || !bytes.starts_with(b"MZ") {
        return false;
    }
    digest(bytes)
        .is_some_and(|hash| hash.iter().map(|v| format!("{v:02x}")).collect::<String>() == r.hash)
}
pub(crate) fn digest(bytes: &[u8]) -> Option<[u8; 32]> {
    let mut hash = [0u8; 32];
    unsafe {
        if BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            null(),
            0,
            bytes.as_ptr(),
            bytes.len() as u32,
            hash.as_mut_ptr(),
            32,
        ) != 0
        {
            return None;
        }
    }
    Some(hash)
}
fn download(r: &Release, root: PathBuf) -> Result<PathBuf, String> {
    let bytes = get(&r.url(), r.size)?;
    if !valid(&bytes, r) {
        return Err("安装包大小或 SHA-256 校验失败，未运行安装包。".into());
    }
    fs::create_dir_all(&root).map_err(|_| "无法创建更新目录。")?;
    let dir = root.join(format!("{}-{}", now(), std::process::id()));
    fs::create_dir(&dir).map_err(|_| "无法创建更新暂存目录。")?;
    let file = dir.join(r.filename());
    fs::File::create_new(&file)
        .and_then(|mut f| f.write_all(&bytes))
        .map_err(|_| "无法保存安装包。")?;
    Ok(file)
}
fn enabled() -> bool {
    !path().join("no-autoupdate").exists()
}
pub fn toggle() {
    let f = path().join("no-autoupdate");
    let _ = fs::create_dir_all(path());
    if enabled() {
        let _ = fs::write(f, b"off");
    } else {
        let _ = fs::remove_file(f);
    }
}
pub unsafe fn menu(m: HMENU) {
    AppendMenuW(
        m,
        if ACTIVE.load(Relaxed) {
            MF_GRAYED
        } else {
            MF_STRING
        },
        20,
        if ACTIVE.load(Relaxed) {
            w!("正在检查或下载更新…")
        } else {
            w!("检查更新…")
        },
    );
    AppendMenuW(
        m,
        if enabled() { MF_CHECKED } else { MF_STRING },
        21,
        w!("自动检查更新"),
    );
}
fn run(h: HWND, job: impl FnOnce() -> Event + Send + 'static) {
    let hwnd = h as usize;
    thread::spawn(move || {
        *RESULT.lock().unwrap() = Some(job());
        unsafe {
            PostMessageW(hwnd as HWND, NOTIFY, 0, 0);
        }
    });
}
pub fn check(h: HWND, manual: bool) {
    if (!manual && !enabled()) || ACTIVE.swap(true, Relaxed) {
        return;
    }
    run(h, move || {
        Event::Check(
            manual,
            get(API, 1024 * 1024).and_then(|data| parse(&data, VERSION)),
        )
    });
}
unsafe fn message(h: HWND, s: &str, flags: u32) -> i32 {
    let text: Vec<_> = s.encode_utf16().chain(Some(0)).collect();
    MessageBoxW(
        h,
        text.as_ptr(),
        w!("Quota Edge · 软件更新"),
        flags | MB_TOPMOST,
    )
}
fn launch(r: &Release, file: &PathBuf) -> Result<(), String> {
    // Keep the verified installer locked against replacement until Windows creates the process.
    let mut f = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(file)
        .map_err(|_| "无法打开下载文件。")?;
    let mut bytes = Vec::new();
    (&mut f)
        .take(r.size as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "无法读取安装包。")?;
    if !valid(&bytes, r) {
        return Err("磁盘文件校验不一致，已取消更新。".into());
    }
    let me = std::env::current_exe().map_err(|_| "无法定位当前程序。")?;
    let backup = path().join("backup").join(VERSION);
    fs::create_dir_all(&backup)
        .and_then(|_| fs::copy(&me, backup.join("quota-edge.exe")))
        .map_err(|_| "无法备份当前程序，已停止安装。")?;
    for key in ["shape", "position", "portrait", "tone"] {
        let src = path().join(key);
        if src.exists() {
            fs::copy(src, backup.join(key)).map_err(|_| "无法保存设置备份。")?;
        }
    }
    Command::new(file)
        .current_dir(file.parent().unwrap())
        .spawn()
        .map_err(|_| "启动安装程序失败。")?;
    Ok(())
}
pub unsafe fn finish(h: HWND) {
    let event = RESULT.lock().unwrap().take();
    let Some(ev) = event else { return };
    match ev {
        Event::Check(manual, res) => {
            let status = match &res {
                Ok(Some(_)) => "available",
                Ok(None) => "current",
                Err(_) => "retry",
            };
            let _ = fs::create_dir_all(path());
            let _ = fs::write(
                path().join("update-status.txt"),
                format!("{} {} {}", now(), VERSION, status),
            );
            if manual || enabled() {
                match res {
                    Ok(Some(r)) => {
                        let dismissed = path().join("update-reminder");
                        let marker = format!("{}:{}", r.v, now() / 86400);
                        if manual || fs::read_to_string(&dismissed).ok().as_deref() != Some(&marker)
                        {
                            let note=format!("发现 Windows 正式版 v{}（{} KB）\n当前为 v{}，是否下载并启动安装？\n\n程序会先备份当前版本，校验通过后退出并打开安装向导。",r.v,r.size.div_ceil(1024),VERSION);
                            if message(h, &note, MB_YESNO | MB_ICONINFORMATION | MB_DEFBUTTON2)
                                == IDYES
                            {
                                run(h, move || {
                                    let res = download(&r, path().join("updates"));
                                    Event::Downloaded(r, res)
                                });
                                return;
                            }
                            let _ = fs::write(dismissed, marker);
                        }
                    }
                    Ok(None) if manual => {
                        message(
                            h,
                            &format!("当前版本 v{}\n未发现更新的 Windows 正式版。", VERSION),
                            MB_OK | MB_ICONINFORMATION,
                        );
                    }
                    Err(e) if manual => {
                        message(h, &e, MB_OK | MB_ICONWARNING);
                    }
                    _ => {}
                }
            }
        }
        Event::Downloaded(r, res) => match res {
            Err(e) => {
                message(h, &e, MB_OK | MB_ICONWARNING);
            }
            Ok(file) => {
                // Release the single-instance window before the installer checks for it.
                DestroyWindow(h);
                if let Err(e) = launch(&r, &file) {
                    message(null_mut(), &e, MB_OK | MB_ICONERROR);
                    if let Ok(me) = std::env::current_exe() {
                        let _ = Command::new(me).spawn();
                    }
                }
            }
        },
    }
    ACTIVE.store(false, Relaxed);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions() {
        assert!(version("1.10.0") > version("1.9.99"));
        for s in ["../1.2", "1.2.3-beta", "1.02.1", "1.2", "1.2.3.4"] {
            assert_eq!(version(s), None)
        }
    }
    #[test]
    fn release_rules() {
        let mut j = serde_json::json!({"tag_name":"v2.0.0","draft":false,"prerelease":false,"assets":[{"state":"uploaded","size":99,"name":"QuotaEdge-2.0.0-x64-Setup.exe","browser_download_url":format!("{ROOT}/v2.0.0/QuotaEdge-2.0.0-x64-Setup.exe"),"digest":format!("sha256:{}","0".repeat(64))}]});
        let test = |j: &serde_json::Value, v: &str| parse(&serde_json::to_vec(j).unwrap(), v);
        assert!(test(&j, "1.1.1+local").unwrap().is_some());
        assert!(test(&j, "2.0.0+local").unwrap().is_none());
        j["prerelease"] = true.into();
        assert!(test(&j, "1.1.0").unwrap().is_none());
        j["prerelease"] = false.into();
        j["assets"][0]["browser_download_url"] = "https://example.org".into();
        assert!(test(&j, "1.1.0").is_err());
        j["assets"][0]["name"] = "QuotaEdge-macOS-Universal.zip".into();
        assert!(test(&j, "1.1.0").unwrap().is_none());
    }
    #[test]
    #[ignore]
    fn live_download() {
        let data = get(API, 1048576).unwrap();
        let r = parse(&data, "0.0.0").unwrap().unwrap();
        let file = download(&r, std::env::current_dir().unwrap().join("test-download")).unwrap();
        let mut b = fs::read(file).unwrap();
        assert!(valid(&b, &r));
        b[42] ^= 1;
        assert!(!valid(&b, &r));
        println!("verified {} {}", r.v, r.hash);
    }
}
#[test]
fn update_toggle() {
    assert!(enabled());
    toggle();
    assert!(!enabled());
    toggle();
    assert!(enabled());
}
