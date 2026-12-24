# 《艾尔登法环：黑夜君临》模组管理器

面向 Windows 的非官方桌面工具，开发代号为 **夜渡（Nightferry）**。通过 me3 加载整合包并指定独立存档，生成的配置固定使用 `start_online = false`。

> **开发预览，暂不建议使用真实存档。** 多 Steam 账号下的存档还原、游戏进程检测失败时的写入保护、分享码安装后的清单保存仍需修复。请用隔离的测试环境验证。

## 当前功能

- 读取已有的 `pack.toml`，启用或停用 Mod，调整加载顺序。
- 创建和绑定存档副本，添加标签，备份与还原。
- 生成分享码，解析安装计划，按 SHA-256 核对手动下载的文件。
- 检查游戏与 me3 版本，生成 `profile.me3`，记录启动结果。

整合包新建、整包导入导出和 Nexus Mods 自动下载仍在开发中。仓库不包含游戏、第三方 Mod 或 me3。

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
