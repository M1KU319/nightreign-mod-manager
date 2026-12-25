# NIGHTFERRY 开发指南

想改首页排版，从 [desktop/ui/client.css](desktop/ui/client.css) 和 [launch.rs](desktop/ui/src/view/launch.rs) 开始。想查为什么某个包不能启动，先看 [packs.rs](crates/app/src/host/packs.rs) 汇总了哪些问题，再看 [verify.rs](crates/domain/src/verify.rs) 的判断条件。

## 从源码运行

仓库有两个 Rust 工作区。根目录负责编排业务、读写文件和调用系统接口。`desktop/` 包含 Leptos 界面和 Tauri 2 桌面程序。只在根目录跑测试，不会编译桌面端。

准备好 Rust stable 和 [Tauri 的系统依赖](https://v2.tauri.app/start/prerequisites/)。以下命令都在仓库根目录运行，Windows 上可以用 Git Bash。

```sh
cargo test --workspace --locked
cargo test --locked --manifest-path desktop/Cargo.toml -p nightferry-ui
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
WASM_BINDGEN=wasm-bindgen sh desktop/build-ui.sh
cargo run --locked --manifest-path desktop/Cargo.toml -p nightferry-shell
```

改了界面以后，重新运行最后两条命令。构建脚本将 WASM、字体、样式和图片放到 `desktop/ui/dist/`，桌面程序从这里加载界面。升级 `wasm-bindgen` 时，界面依赖、命令行工具和 [Windows 构建流程](.github/workflows/windows.yml) 里的版本要一起改。

**Windows 默认访问本机的 Steam 账号和游戏目录。** 请用测试账号和副本验证写入操作。其他平台通过 [sample_host](crates/app/src/sample.rs) 使用演示数据。

## 一个操作从界面到磁盘要经过哪些文件

以收到分享码为例。「解析安装计划」调用 `plan_install`。Tauri 将请求交给宿主，宿主解码清单，查本地模组库，再把需要补齐的文件和不能安装的原因一起返回。解析时不会创建整合包。

用户导入文件后，宿主计算 SHA-256。匹配的文件会进入磁盘库，原文件留在原处。如果所有启用的模组都能核对，且没有安装冲突，宿主才写入新清单。文件本来就齐全时，用户点「安装整合包」也能完成这一步。启动前还要再检查存档、版本和实际入口文件。

下面每列的路径分别相对 `crates/app/src/host/`、`desktop/shell/src/commands/` 和 `desktop/ui/src/view/`。

| 功能 | 宿主 | 桌面命令 | 界面 |
| --- | --- | --- | --- |
| 整合包、模组开关和顺序 | `packs.rs` | `packs.rs` | `launch.rs`、`packs.rs` |
| Steam 账号与存档 | `accounts.rs`、`saves.rs` | `saves.rs` | `saves.rs` |
| 启动与记录 | `launch.rs`、`mod.rs` | `launch.rs` | `launch.rs`、`logs.rs` |
| 分享与安装 | `install.rs` | `install.rs` | `share.rs` |
| Nexus Mods 榜单 | `browse.rs` | `browse.rs` | `browse.rs` |
| 战绩与结算 | `meter.rs`、`matches.rs` 和 `matches/` | `matches.rs` | `matches/`，首页摘要在 `recent.rs` |

- [contract](crates/contract/src/lib.rs) 定义请求、响应和事件。序列化字段使用 camelCase。新增命令后要在 [main.rs](desktop/shell/src/main.rs) 的 `generate_handler!` 里注册。
- [domain](crates/domain/src) 处理清单、分享码、安装计划、存档命名、me3 配置和伤害占比。[platform](crates/platform/src) 负责 Steam 路径、进程、存档目录、协议和 me3。测试用 `FixturePlatform` 模拟这些操作。
- [nexus](crates/nexus/src) 负责 Nexus Mods 请求。[browse.rs](crates/app/src/host/browse.rs) 处理缓存和限流。真实下载器尚未接入，下载测试使用替身。玩家可以手动导入文件。
- [界面入口](desktop/ui/src/view/mod.rs) 读取宿主快照，订阅 `nightferry://event`，并在账号切换时更新视图。[navigation.rs](desktop/ui/src/view/navigation.rs) 定义顶部导航。首页和战绩页共用当前账号的历史数据。

## 数据存在哪里

Windows 管理器数据目录是 `%LOCALAPPDATA%\Nightferry\`。游戏原版存档和副本另放在 `%APPDATA%\Nightreign\<SteamID64>\`。

| 相对路径 | 内容和写入时机 |
| --- | --- |
| `packs/<id>/pack.toml` | 整合包清单。修改开关或顺序时写回，文件夹名须与 ID 相同。 |
| `packs/<id>/profile.me3` | 启动时生成，手动修改会在下次生成时丢失。 |
| `library/sha256/` | [DiskLibrary](crates/app/src/library.rs) 按文件摘要存放对象。`payload` 保留下载内容，`mod/` 放加载文件。ZIP 解压保留顶层目录。 |
| `state.json`、`backups/` | 管理器状态、存档绑定、备注和备份。还原时要核对所属账号。 |
| `matches/<SteamID64>/` | `history.json` 保存历史，`meter/Records/` 保存内置模组的原始记录，`inbox/` 接收[其他工具的结算文件](docs/settlements.md)。 |
| `nexus/api-key`、`cache/nexus/` | 可选的本机密钥文件和榜单缓存。排查问题时不要上传密钥或带凭据的完整下载链接。 |

[Library](crates/app/src/library.rs) 对宿主提供统一接口。`ids` 和 `contains` 用于查库存，`put` 接收文件，`path` 返回实际加载目录。演示宿主使用 `MemoryLibrary`，无需真实模组。

## 复现界面问题

### 用浏览器运行桌面界面

先构建界面。机器上需要 Python 3。下面的命令会生成一份测试用的 Tauri 通信接口和一份来自演示宿主的数据。请只在本机运行，测试结束按 Ctrl+C 关闭服务。

```sh
sh desktop/make-harness.sh local
python3 -m http.server 8765 --bind 127.0.0.1
```

在浏览器打开 `http://127.0.0.1:8765/.scratch/harness-local/index.html`。这里运行编译后的 Leptos 界面，文件操作由 [stub.js](desktop/harness/stub.js) 模拟。需要对照两份界面时，分别设置 `NIGHTFERRY_DIST`，并把产物目录作为 `make-harness.sh` 的第二个参数传入。

### 跑浏览器检查

准备 Node.js 20 或更高版本、npm 和 Chrome。先按上面的步骤构建默认的 `desktop/ui/dist/`，再运行以下命令。

```sh
mkdir -p .scratch
cargo run --locked -p nightferry-app --example harness_data > .scratch/data.js
npm ci --prefix desktop/harness --ignore-scripts --no-fund --no-audit
npm test --prefix desktop/harness
```

[smoke.mjs](desktop/harness/smoke.mjs) 使用编译后的 WASM 和测试数据，在 1280×800 与 960×600 两种窗口尺寸下检查页面布局，并走一遍切换整合包、分享、解析安装计划和打开结算的流程。截图在 `target/ui-checks/`。浏览器检查不启动游戏，无法验证真实 Steam 云同步和 me3 重定向。

只想看动效可以直接打开[独立原型](design/preview/README.md)。客户端复用了它的样式和图片，演示脚本不会进入安装包。

## 构建带自动统计的 Windows 客户端

普通的 `cargo run` 不会自动下载模组。打包流程从[固定版本的 DamageMeter 源码](https://github.com/aa903061825/NightreignModSource/tree/d191fb9f131056ea28b892f8f62c20821ed12426/native/DamageMeter) 编译 DLL，把配置、字体、图集和授权文件放进安装包。客户端只在玩家开启统计后才把内置 DLL 加入 me3 离线配置。

本地复现时，先按上文编译 WASM。准备好 Visual Studio 的 C++ 桌面开发工具、Windows SDK、Python、PowerShell 7 和 Tauri CLI 2。从仓库根目录用 Git Bash 运行以下命令。脚本要求上游源码没有本地改动，构建目录和 `desktop/shell/meter/` 尚未生成。

```sh
git clone --filter=blob:none --no-checkout https://github.com/aa903061825/NightreignModSource.git .scratch/meter-source
git -C .scratch/meter-source sparse-checkout set native/DamageMeter native/common
git -C .scratch/meter-source checkout --detach d191fb9f131056ea28b892f8f62c20821ed12426
python -m pip install --only-binary=:all: 'Pillow>=10.1'
pwsh -File desktop/build-meter.ps1
cd desktop/shell
cargo tauri build --config '{"bundle":{"active":true,"targets":["nsis","msi"],"icon":["icons/icon.ico","icons/icon.png"],"resources":["meter/"]}}'
```

检查安装目录下的 `meter/`。首次开启后，从首页启动游戏，确认 `profile.me3` 里只出现一次 `NightreignDamageMeter.dll`。在同一次启动中连打两局，分别核对原始记录、弹窗与历史。用[三人样本](desktop/harness/run-example.json) 可以单独验证解析，运行 `cargo test --locked -p nightferry-app meter`。样本中本人的输出排第二，按 Steam 账号匹配后应排在面板第一行。

更换版本前请备份 `matches/`。v0.2.0 和更早的客户端无法读取含有新统计来源或删除记录的历史文件。

## Windows 打包和发布

推送到 `main`、提交拉取请求或手动触发 [Windows 工作流](.github/workflows/windows.yml) 都会运行测试和打包。构建成功后，安装包在 `nightferry-windows-installers`，界面截图在 `nightferry-ui-checks`。

要发布新预览版，先同步两个工作区和 `desktop/shell/tauri.conf.json` 的版本，更新两份锁文件，写好 `docs/releases/v<版本>.md`。首行按 [v0.2.0 的格式](docs/releases/v0.2.0.md) 写标题，空一行后写发布正文。

只有推送到 `main` 且提交首行完全匹配 `Release NIGHTFERRY v<版本>` 时，发布步骤才会创建公开预览版。它要等测试和桌面构建成功，检查安装包、生成 `SHA256SUMS.txt`，再把两种安装包和校验文件附到对应标签。已存在的标签不会被替换。

[返回 README](README.md) · [功能需求和验收清单](REQUIREMENTS.md)
