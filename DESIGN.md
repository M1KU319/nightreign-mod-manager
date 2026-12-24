# 夜渡 · 架构与并行开发约定

> 需求见 `REQUIREMENTS.md`。这里只记三件事：东西放在哪、谁改哪、怎么验证。

## 工作区

| 位置 | 内容 |
|---|---|
| `crates/contract` | 宿主与界面之间的数据契约，字段一律 camelCase |
| `crates/domain` | 领域规则：清单、存档、me3 配置、分享码、安装计划、出发前校验 |
| `crates/nexus` | N 网客户端 |
| `crates/platform` | 平台层：Steam、存档目录、me3、进程、协议；另有夹具实现 |
| `crates/app` | 宿主：把契约的请求接到领域规则和平台上 |
| `desktop/ui` | 界面：Leptos，编译到 WebAssembly |
| `desktop/shell` | Tauri 2 壳：把宿主暴露成命令，转发事件 |

`desktop/` 是独立工作区，根工作区的 `cargo test --workspace` 不会碰到 Tauri 和 WASM。

## 板块与文件归属

| 板块 | 宿主 | 壳命令 | 界面页面 |
|---|---|---|---|
| 整合包与 Mod 库 | `crates/app/src/library.rs`、`host/packs.rs` | `commands/packs.rs` | `view/packs.rs` |
| 存档隔离 | `host/accounts.rs`、`host/saves.rs` | `commands/saves.rs` | `view/saves.rs` |
| 启动 | `host/launch.rs` | `commands/launch.rs` | `view/launch.rs` |
| 战绩 | `host/matches.rs`、`crates/domain/src/matches.rs` | `commands/matches.rs` | `view/matches/` |
| 记录 | 宿主的快照里 | — | `view/logs.rs` |
| 分享与安装 | `host/install.rs`（待建） | `commands/install.rs`（待建） | `view/share.rs` |
| 浏览 | `host/browse.rs`（待建） | `commands/browse.rs`（待建） | `view/browse.rs` |

下面是所有板块共用的，一次只进一条线的改动，改完立刻跑测试：

- `crates/contract`：契约层。
- `crates/app/src/host/mod.rs`：`Host` 结构体、快照、状态文件。
- `desktop/ui/src/view/mod.rs`：外壳、导航、状态栏、公共的格式化函数。
- `desktop/shell/src/main.rs`：`generate_handler!` 里的命令清单。

## 库接口

`crates/app/src/library.rs` 里的 `Library` 是宿主对 Mod 库的接口：校验和安装计划用
`ids` / `contains` 判断对象在不在，启动用 `path` 找 Mod 目录，安装用 `put` 收下下载好的文件。
现在只有不落盘的 `MemoryLibrary`；落盘的实现由“整合包与 Mod 库”那条线提供，其它板块只按接口写。

## 并行时的规矩

1. 每条线只改自己板块的文件；要动共用的文件，先在对话里说明。
2. 每条线用自己的产物目录和桩件目录，后构建的不会覆盖先构建的：
   `NIGHTFERRY_DIST=.scratch/dist-<线> sh desktop/build-ui.sh`，
   然后 `sh desktop/make-harness.sh <线> .scratch/dist-<线>`。
3. 集成由一条线做：把各线的产物合到一起，跑全量测试和整套桩件。

## 构建与验证

```bash
source .scratch/env.sh                      # 本机：把 cargo 与 rustup 的家目录指到 .scratch/
cargo test --workspace                       # 根工作区：契约、领域、N 网、平台、宿主
sh desktop/build-ui.sh                       # 界面 → desktop/ui/dist
cd desktop && CARGO_TARGET_DIR=../.scratch/target-desktop cargo run -p nightferry-shell
sh desktop/make-harness.sh <名字>            # 没有窗口服务时，在浏览器里验证界面
```

界面样式直接用原型 `design/` 里的 `tokens.css` 和 `app.css`，构建时复制进产物目录。
