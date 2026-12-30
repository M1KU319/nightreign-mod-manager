# NIGHTFERRY v0.4.0 Windows 实机交接

请用 Steam 版《艾尔登法环 黑夜君临》和一个测试存档副本，从 NIGHTFERRY 首页启动一次，连续打两局。**每局应只弹一次结算，重开管理器还能查到两局的输出和承伤。** 第一轮先只开内置统计，方便定位问题。

## 交给 Windows 上的 Codex

在 Windows 上用 Codex 打开仓库根目录，粘贴下面这段话。

> 请按 `docs/windows-handoff.md` 检查 NIGHTFERRY v0.4.0。先核对版本、安装文件和存档账号，执行不依赖游戏的检查。需要我操作游戏时，告诉我现在要做哪一步、什么时候结束。每局结束后检查新记录、历史和弹窗，分开报告实测、模拟和未测项。先定位问题，保留工作区已有改动。不要改原存档、上传日志或推送代码。

第一次拿源码时，在准备放项目的目录打开 PowerShell。已有仓库就跳过前两行，从仓库根目录开始检查。

```powershell
git clone https://github.com/M1KU319/nightreign-mod-manager.git
Set-Location nightreign-mod-manager
git status --short --branch
git rev-parse --verify 'v0.4.0^{commit}'
git diff --stat v0.4.0 HEAD -- crates desktop Cargo.toml Cargo.lock .github/workflows
```

`v0.4.0` 应指向 [b00e9e0df2ade8a9c34e16b696d6214528815326](https://github.com/M1KU319/nightreign-mod-manager/commit/b00e9e0df2ade8a9c34e16b696d6214528815326)。交接文档在发布后加到了 `main`。如果最后一条命令列出了代码改动，可执行 `git worktree add --detach ../nightferry-v040 v0.4.0`，另开目录复现发布版。

## 接手时已经查过什么

[Windows 构建记录](https://github.com/M1KU319/nightreign-mod-manager/actions/runs/52713384594) 显示测试、打包和发布均通过。已从发布页下载并解开 EXE 和 MSI，两者都带有 me3 0.14.0 和 DamageMeter。Windows 上的 me3 能读客户端生成的配置。模拟两局时，历史和两张占比图都能更新，重复写入没有再弹窗。

**仍待实测**　Steam 账号识别和副本隔离、游戏内 DLL 加载、真实输出与承伤、全屏时弹窗能否看见、队友数据同步。没有游戏或队友时，先跑[源码检查](#不进游戏也能跑的回归检查)，把缺条件的项目列为未测。

## 安装和存档准备

诊断已安装的 v0.4.0 时，保留当前环境，先别重装。只试用安装包时，无需 Rust 和 Python。

1. 确认游戏已退出，Steam 云同步已结束。用测试账号，把 `%APPDATA%\Nightreign\<SteamID64>\` 和已有的 `%LOCALAPPDATA%\Nightferry\` 备份到游戏和仓库之外。备份含隐私信息，仅保存在本机。
2. 从 [v0.4.0 发布页](https://github.com/M1KU319/nightreign-mod-manager/releases/tag/v0.4.0) 下载 [Windows x64 EXE](https://github.com/M1KU319/nightreign-mod-manager/releases/download/v0.4.0/Nightferry-0.4.0-windows-x64-setup.exe) 或 MSI，任选一个。这是未签名的预览版。在下载目录运行 `Get-FileHash -Algorithm SHA256 -LiteralPath '.\Nightferry-0.4.0-windows-x64-setup.exe'`，使用 MSI 时换成对应文件名。把结果与 [SHA256SUMS.txt](https://github.com/M1KU319/nightreign-mod-manager/releases/download/v0.4.0/SHA256SUMS.txt) 对照。文件名和哈希都吻合再安装。
3. 打开 NIGHTFERRY，点右上角「启动记录与环境」。应显示「内置 me3 0.14.0 · 已就绪」。无需另装 me3、下载统计 DLL 或填写 Nexus API key。
4. 到「存档」核对当前 Steam 账号。看不到 `NR0000.sl2` 时，先确认登录账号。新账号需要先在原版游戏中存一次档，退出并等同步结束，再点「重新扫描」。在该账号的存档目录执行 `Get-FileHash -Algorithm SHA256 -LiteralPath '.\NR0000.sl2'`，保留结果，测试结束后再比一次。

## 连续两局怎么验

| 操作 | 通过条件 |
| --- | --- |
| 游戏关闭时，在「战绩」点「开启内置统计」 | 该账号显示「已开启」。没有整合包时自动新建「独立出征」。若包里已有 DamageMeter，以「模组」页的开关为准，避免重复加载。 |
| 在「存档」新建副本，绑定到当前整合包 | 以原档为底本时，首次启动前可以显示「待创建」。记下副本文件名。 |
| 从管理器首页离线启动，保持管理器运行 | 本次生成的 `profile.me3` 中 `start_online = false`，`savefile` 指向绑定的副本。启用统计时，`NightreignDamageMeter.dll` 只出现一次。确认游戏已创建对应的 `NRP*.sl2`。 |
| 正常结束第一局，记下结束时间，先别退出游戏 | 新的整局记录写入后，「战绩」增加一条，弹出一次结算。对照原始记录核实本人输出和承伤。点「完成」关掉面板。 |
| 保持同一次游戏进程，再正常结束一局 | 第二局有独立编号，再弹一次。退出游戏并重开管理器，历史共增加两条，旧局不重复弹出。统计开关仍保留。 |
| 游戏退出并同步完成后复查存档 | 副本保留本次进度，原档哈希与启动前一致。如果原档变化，停止后续写入，保留备份并核查账号、云同步和存档重定向。 |

有兼容的模组联机环境时，再找一名同样启用 DamageMeter 的队友验证。用各自看到的本人数据互相核对。未同步时显示「未记录」，不能把缺失计成 0。数据补齐后，原来那一局的输出图和承伤图应更新，历史条数和弹窗次数不变。

## 没弹窗，从哪里查

以下相对路径都从 `%LOCALAPPDATA%\Nightferry\` 开始。按顺序查，记录第一处没有出现预期结果的地方。

| 现象 | 在本机核对 | 查代码 |
| --- | --- | --- |
| 启动失败或用错存档 | `packs\<包ID>\profile.me3` 的生成时间、存档名和 DLL 路径。Steam 报告的当前用户优先于离线手选账号。 | [账号](../crates/app/src/host/accounts.rs) · [启动](../crates/app/src/host/launch.rs) · [me3](../crates/platform/src/bundled_me3.rs) |
| 没有新记录 | 内置统计写入 `matches\<SteamID64>\meter\Records\run-*.json`。整合包自带统计时查对应 DLL 旁的 `Records\`。确认从管理器启动，核对包内开关。 | [加载统计模组](../crates/app/src/host/meter.rs) |
| 有记录，历史没增加 | 对照 `matches\<SteamID64>\history.json`。原始格式为 `EldenNR.DamageMeter.Run.v1`，需 `finished=true`、本人账号匹配且已同步，结果为 `victory`、`defeat` 或 `left`。如果是 `unknown`，等模组补写结果。 | [解析整局记录](../crates/app/src/host/matches/meter_format.rs) |
| 有历史，没看到面板 | 先按 Alt+Tab 看管理器，独占全屏时可能只闪任务栏。管理器每秒检查一次。结束时间为 `startedAt × 1000 + durationMs` 毫秒。结束时间早于监视开始时间超过 1 秒，或距检查时已超过 180 秒的记录，只补入历史。 | [去重与时间判断](../crates/app/src/host/matches/meter_watch.rs) · [主窗口](../desktop/shell/src/main.rs) |
| 数值或占比不对 | 用 `local=true` 找本人。对照整局 `players[].damage` 和 `players[].taken`，不要再加分场 `fights`。输出占比用全队输出作分母，承伤占比用全队承伤。 | [战绩计算](../crates/domain/src/matches.rs) · [结算面板](../desktop/ui/src/view/matches/report.rs) |

同一账号按 `meter-<startedAt>-<serial>` 识别一局。模组补写同一文件时，先查原有记录有没有更新。手动补录或按[示例步骤](settlements.md)往 `inbox` 放文件只能检验界面和导入，无法证明游戏采集成功。实测账号里不要混入示例战绩。

## 再检查本地导入与分享

- 单独建一个测试整合包。用可信模组试拖入、选择文件夹和切包，重开后检查当前选择。ZIP、7z、DLL、`regulation.bin` 可以直接导入，`.dcx` 要保留 `parts`、`chr` 等原目录。RAR 和分卷先解压。
- 两个模组覆盖同一路径时，预览应列出冲突。取消导入后核对清单不变。不要把测试占位文件带进游戏。
- 退出游戏后，用同名新版测试「模组 → 更新整合包」。原位置可重新扫描，换位置则重选。重复内容应跳过，更新后保留开关、顺序和存档绑定。旧清单可在 `packs\<包ID>\local\<批次>\previous.toml` 查到。
- 在「分享与安装」生成 `NF1.` 分享码，再解析安装计划。分享码带清单，不带模组文件或存档。缺文件时应能看出要补什么。详见[导入与分享说明](../README.md#导入和更新本地模组)。

## 不进游戏也能跑的回归检查

桌面界面在 `desktop/ui`（Leptos 和 WASM），Tauri 2 窗口在 `desktop/shell`，业务逻辑在 `crates/app`。`design/preview` 是界面原型。

从仓库根目录执行。需要 Rust stable、MSVC C++ 工具链和 Windows SDK。前两条分别测试主工作区和界面。后两条用于单独复现统计和导入问题。

```powershell
cargo test --workspace --locked
cargo test --locked --manifest-path desktop/Cargo.toml -p nightferry-ui
cargo test --locked -p nightferry-app meter
cargo test --locked -p nightferry-app host::local::tests
```

要检查 v0.4.0 随包的加载器和统计 DLL，先打开安装版 NIGHTFERRY，关闭其他开发实例。在对应版本的仓库根目录用 PowerShell 执行下列命令，需要 Python 3。DLL 的校验值只适用于本次发布的两个安装包。最后一项测试会让 me3 读取临时配置，不启动游戏。

```powershell
$clients = @(Get-Process -Name 'nightferry-shell' -ErrorAction SilentlyContinue)
if ($clients.Count -ne 1 -or [string]::IsNullOrEmpty($clients[0].Path)) { throw 'Open one installed NIGHTFERRY client first.' }
$appDir = Split-Path -Parent $clients[0].Path
$dll = Join-Path $appDir 'meter\NightreignDamageMeter.dll'
$expected = '6479754414f2f57057d7060fbe2e4a447b4c4258c53ae2f8e9143e19546d41ea'
if ((Get-FileHash -Algorithm SHA256 -LiteralPath $dll -ErrorAction Stop).Hash -ne $expected) {
    throw 'DamageMeter DLL differs from the v0.4.0 release.'
}
$loader = Join-Path $appDir 'me3'
python desktop/prepare-me3.py --verify $loader
if (-not $?) { throw 'Check Python and bundled me3 files before continuing.' }
$previous = $env:NIGHTFERRY_TEST_ME3
try {
    $env:NIGHTFERRY_TEST_ME3 = $loader
    cargo test --locked -p nightferry-platform --lib bundled_me3::tests::staged_me3 -- --ignored
} finally {
    $env:NIGHTFERRY_TEST_ME3 = $previous
}
```

确认测试输出里有 `staged_me3_accepts_a_nightferry_profile_without_launching_the_game ... ok`。如果显示 0 项测试，先检查源码版本和筛选词。

需要重建客户端或复查界面时，参照[构建说明](../DESIGN.md)和 [Windows 工作流](../.github/workflows/windows.yml)。Windows 上直接 `cargo run` 也会接触真实存档，开发目录还可能缺少统计资源或改用外部 me3。先用发布版复现，再对照开发版。

## 检查报告

每项写明「实机通过」「模拟通过」「失败」或「未测」。附 Windows 版本、游戏 Build ID、客户端版本、使用的整合包、是否全屏。失败项给出最短复现步骤、预期、实际结果和下一步建议。把原始资料留在本机。截图或摘录先遮住 Steam ID、昵称、房间号、用户目录和密钥。

| 检查项 | 结果 | 证据或未测原因 |
| --- | --- | --- |
| Steam 账号与原档隔离 | 待检查 | 原档哈希是否相同，副本是否更新 |
| me3 与 DamageMeter 加载 | 待检查 | 版本、配置、真实记录是否生成 |
| 连续两局与重启 | 待检查 | 每局的结束时间、弹窗次数、历史增量 |
| 队友同步与承伤 | 待检查 | 已同步人数、两项数值、图表占比 |
| 导入、更新和分享 | 待检查 | 冲突提示、保留的设置、缺失文件提示 |
