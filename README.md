# Quota Edge

把 Codex 剩余周额度放到 Windows 屏幕边缘。悬停就能看到周额度重置时间和重置卡到期倒计时。右键可以在龙娘、空心圆环和竖向进度条之间切换。

[下载 Windows x64 安装包](https://github.com/zaixsen/QuotaEdge/releases/latest) · [MIT 许可](LICENSE) · [官方用量页](https://chatgpt.com/codex/settings/usage)

![深浅色圆环与剩余额度，演示数据](docs/rings.png)

![透明进度条与悬停提示框，演示数据](docs/preview.png)

## Windows 1.2.0 新功能

[下载 Windows 1.2.0 安装包](https://github.com/zaixsen/QuotaEdge/releases/download/v1.2.0/QuotaEdge-1.2.0-x64-Setup.exe) · [查看发布说明与校验文件](https://github.com/zaixsen/QuotaEdge/releases/tag/v1.2.0) · [macOS 预览版](https://github.com/zaixsen/QuotaEdge/releases/tag/v1.2.0-beta.1)

### 重置卡到期时间与倒计时

鼠标悬停在悬浮窗上，弹窗上半部分显示周额度何时重置，下半部分显示**重置卡的到期时间和倒计时**。时间按电脑所在时区显示。

![深色和浅色悬停弹窗，模拟 3 张重置卡，最早一张在 12 月 26 日 18:18 到期](docs/card-expiry.png)

有多张可用卡时，弹窗只显示最早到期的那张。到期后，可用数量随之减少，倒计时自动切换到下一张。已使用的卡不参与排序。

- 若 Codex 只返回部分卡片的到期时间，弹窗会标注「已知最早到期」。
- 若只返回数量，弹窗会显示「暂无时间信息」。确认所有可用卡都没有到期限制时，显示「长期有效」。

### 龙娘与换肤

![龙娘挥手、拖动与落地，使用演示数据](docs/actions.gif)

首次运行默认显示龙娘和额度圆环。已有用户会保留原先的形状，可右键打开「换肤与配色」，选择「龙娘 · 随额度变换」。龙娘会跟随鼠标转头，单击挥手，拖动时左右摇摆，松手回弹。剩余额度低于 20% 时会打哈欠、入睡，额度回升时会伸懒腰。

- 右键「预览龙娘的 12 组动作」可以一次看完。整套动作使用 72 个姿势，按约 24 帧/秒编排为 448 个播放帧。关掉「序列帧与圆环动效」即可静态显示。
- 配色可选经典、星云和海盐。支持导入透明 PNG，推荐比例为 7∶5，单张不超过 12 MB 和 4096 × 4096 像素。
- 「自动检查更新」默认开启，启动约 18 秒后检查 GitHub 最新正式版，之后每 6 小时检查一次。也可以右键「检查更新…」。确认后程序下载并校验安装包，备份当前版本，再启动安装向导。仅推送源码不会触发更新提示。

<details>
<summary>制作自己的动画皮肤</summary>

在「换肤与配色」里打开皮肤文件夹。两种方式都只读取本地文件。

**循环动画**　放入首帧 `小猫.png`，在同级新建 `小猫.frames` 文件夹，依次放入 `001.png` 到 `059.png`，连同首帧最多共 60 帧。遇到缺号即停止读取。重新选择小猫皮肤即可播放。

**互动角色**　在皮肤文件夹新建 `actions`，按下表放入 `000.png` 到 `071.png`。建议统一为 288 × 204 像素，底部对齐。重启后选择「龙娘 · 随额度变换」。缺帧或解码失败时会使用内置龙娘。

| 文件编号 | 动作 | 文件编号 | 动作 |
| --- | --- | --- | --- |
| 000–005 | 扇动 | 036–041 | 转头 |
| 006–011 | 挥手 | 042–047 | 拖动 |
| 012–017 | 落地 | 048–053 | 思考 |
| 018–023 | 摆动 | 054–059 | 打哈欠 |
| 024–029 | 呼吸 | 060–065 | 睡眠 |
| 030–035 | 眨眼 | 066–071 | 伸懒腰 |

内置动作图集见 [art](art)。修改 new0.png、new1.png 或 new2.png 后，在 Windows PowerShell 运行 `./atlas.ps1` 重新生成 poses.bin，再编译程序。直接构建无需这一步。
</details>

## 第一次运行

1. 准备 Windows 10/11 x64 和已登录的 Codex。账户需要能返回周额度。可先在官方用量页确认。
2. 在 Releases 下载 `QuotaEdge-1.2.0-x64-Setup.exe`。当前版本未签名，可用 PowerShell 的 `Get-FileHash` 与发布页的 SHA256SUMS.txt 核对。
3. 安装结束保留运行选项。应用启动时自动查询，此后每五分钟刷新。无需在本工具输入 API Key、密码或 Cookie。

安装包只安装 Quota Edge。从 1.1.1 或更早版本升级时，请先从托盘退出旧版，再运行安装包。程序安装在当前用户的 `%LOCALAPPDATA%\Programs\Quota Edge`，在 Windows 已安装的应用里可卸载。右键选择「开机自启」可在登录时启动，首次安装默认关闭。

## 怎么用

| 操作 | 效果 |
| --- | --- |
| 悬停 | 查看周额度、重置时间、积分和重置卡数量。有到期时间时显示最早到期的重置卡及倒计时。账户有 5 小时额度时一并显示 |
| 拖动 | 贴到屏幕左侧或右侧，松手记住位置 |
| 单击 | 立即刷新 |
| 右键 → 空心圆环 / 竖向进度条 | 切换形状，重启后保留选择 |
| 右键 → 悬浮窗大小 | 用滑块在 70% 到 180% 之间调节，松手保存 |
| 单击托盘数字 | 隐藏或显示悬浮窗 |
| 右键托盘 | 刷新、锁定、恢复位置、管理自启或退出 |

从绿色到红色表示剩余额度降低。数字是剩余百分比，不能直接换算成消息条数。要使用重置卡，请点击弹窗右下角的「打开用量页」前往官方页面。

## 如果显示横线

- 检查网络和 Codex 登录状态，然后单击悬浮窗刷新。只有浏览器登录、只有 API 账单或账户不提供周额度时，可能无法显示数据。
- 应用优先使用环境变量 `QUOTA_EDGE_CODEX` 指定的可信 codex.exe 绝对路径，其次寻找 `%LOCALAPPDATA%\OpenAI\Codex\bin\*\codex.exe`，最后查找 PATH 里的 codex.exe。若只安装了 npm 的命令脚本，请指向实际的 exe 再重启。
- 程序依赖 Codex App Server 的 `account/rateLimits/read`。如果客户端版本或返回字段变化，请对照官方用量页。欢迎提 Issue，请不要上传账号凭证、完整额度响应或聊天记录。

## 数据与构建

独立的第三方项目，使用 Rust、Win32 和 GDI。Quota Edge 通过本地子进程的标准输入输出向 Codex 查询，Codex 自身需要联网。应用不保存额度响应，在 `%LOCALAPPDATA%\QuotaEdge` 保存显示偏好、导入的皮肤、最近查询时间及状态。程序还会保存更新状态，检查更新时会连接 GitHub。卸载时保留偏好。

在 Windows x64 上准备 Rust MSVC 工具链、C++ Build Tools 和 Windows SDK。开发使用 Rust 1.88。打包另需 NSIS 3 Unicode。

```powershell
cargo test --locked --release
cargo build --locked --release
makensis /INPUTCHARSET UTF8 setup.nsi
```

可选的 `cargo test --locked --release -- --include-ignored --skip live_download --test-threads=1` 会短暂打开测试窗口，并在当前目录生成模拟数据预览文件。正式程序在 `target\release\quota-edge.exe`。依赖许可见 [第三方声明](THIRD-PARTY-NOTICES.txt)。
