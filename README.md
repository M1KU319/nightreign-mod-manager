# 《艾尔登法环：黑夜君临》模组管理器

面向 Windows 的非官方桌面工具，开发代号为 **夜渡（Nightferry）**。通过 me3 加载整合包并指定独立存档，生成的配置固定使用 `start_online = false`。

> **开发预览，暂不建议使用真实存档。** Steam 多账号和结算流程已用模拟环境验证，仍需在 Windows 实机测试。分享安装的清单保存和部分 Mod 文件校验仍需完善。请用隔离的测试环境验证。

## 当前功能

- 读取已有的 `pack.toml`，启用或停用 Mod，调整加载顺序。
- 自动识别 Steam 存档目录，按账号管理整合包绑定、副本、标签和备份。
- 记录每局胜负、队员输出与承伤，用环形图对比全队占比，查看历史战绩、胜率和个人伤害统计。
- 生成分享码，解析安装计划，按 SHA-256 核对手动下载的文件。
- 检查游戏与 me3 版本，生成 `profile.me3`，记录启动结果。

整合包新建、整包导入导出和 Nexus Mods 自动下载仍在开发中。仓库不包含游戏、第三方 Mod 或 me3。

## Steam 存档

Windows 启动时扫描 `%APPDATA%\Nightreign\<SteamID64>\`，在「存档」显示实际路径。点击「复制路径」即可粘贴到文件资源管理器。程序在运行时也会检查账号变化，可以点「重新扫描」立即更新。

1. 优先匹配 Steam 当前登录账号。如果这个账号没有目录，用它启动原版游戏并创建存档，退出后重新扫描。
2. 没有登录信息且只找到一个目录时自动选中。多个目录时，请从下拉菜单选择本次管理的账号。通过 me3 出发前需登录对应账号，让程序确认目录。
3. 原版 `NR0000.sl2` 只读。旧版未标明归属的备份继续保存在数据目录，管理器不会自动把它们还原到新账号。多账号下不能确认归属的旧记录保存在 `state.json` 的 `unassigned` 中。

## 本地战绩

打开「战绩 → 记录一局」，选择人数，填写夜王、结果、输出和承伤。第一行是自己，其余为队友。可补录以前的对局、修改或删除记录，也可搜索夜王、角色和队友。结果和伤害明细保存在本机，按 Steam 账号隔离。

结算面板的两张环形图分别显示输出和承伤占比。同一个人在两张图里颜色相同。点击队员或扇区，两张图会一起显示该成员的占比。点历史战绩也能查看这局的图表。总览按胜利、失败和中途退出显示场次分布。

- 有兼容的本地结算文件时，每局结束后在管理器内显示结算面板。详情见[战绩接入与示例](docs/settlements.md)。
- 没有数据源时可手动记录。从夜渡启动、确实检测到游戏运行并退出后，若本次没有记录，管理器会提示补录。关闭提示不会生成战绩。
- 当前版本没有读取游戏进程内的伤害数值，也不直接解析原版存档中的历史对局。仅安装管理器不能自动采集玩家的输出和承伤。

## 本地开发

根工作区包含领域逻辑、平台层、数据契约、Nexus 客户端和宿主。`desktop/` 是独立的 Cargo 工作区，包含 Leptos 前端和 Tauri 2 桌面壳。

使用 Rust stable 和对应平台的 [Tauri 开发依赖](https://v2.tauri.app/start/prerequisites/)。以下命令从仓库根目录执行，使用 Bash 或兼容的 shell。Windows 可用 Git Bash。

```sh
cargo test --workspace --locked
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
WASM_BINDGEN=wasm-bindgen sh desktop/build-ui.sh
```

macOS 开发机可运行以下命令打开演示宿主。Windows 默认访问本机数据目录和实际游戏环境，建议先在独立测试账号下验证。

```sh
cargo run --locked --manifest-path desktop/Cargo.toml -p nightferry-shell
```

前端构建会复制 `design/` 下的样式与字体。三套字体的许可文件分别保存在各自的 `OFL.txt` 中。

## Windows 构建

[Windows 工作流](.github/workflows/windows.yml) 在推送到 `main`、提交拉取请求或手动触发时运行。打包成功后，在对应运行记录的 **Artifacts** 区域查找 `nightferry-windows-installers`。其中包含供测试用的未签名安装包，工作流不会自动创建 Release。
