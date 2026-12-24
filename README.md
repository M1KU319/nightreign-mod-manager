# NIGHTFERRY

在 Windows 上管理《艾尔登法环 黑夜君临》的模组和存档。你可以给不同的整合包分配各自的存档，和朋友核对模组版本，打完一局再看每个人的输出和承伤。

**[下载 Windows x64 安装包 · EXE](https://github.com/M1KU319/nightreign-mod-manager/releases/download/v0.1.0/Nightferry-0.1.0-windows-x64-setup.exe)**　[MSI 安装包](https://github.com/M1KU319/nightreign-mod-manager/releases/download/v0.1.0/Nightferry-0.1.0-windows-x64.msi)　[发布说明和校验值](https://github.com/M1KU319/nightreign-mod-manager/releases/tag/v0.1.0)

大多数玩家下载 EXE，双击安装即可。需要 MSI 时选第二个链接。两份装的是同一版，选一个就够了。GitHub 页面里的 `Source code` 是源码，解压后找不到安装程序。

> 这是非官方开发预览版，安装包尚未签名。多账号切换和结算已在模拟环境里测试，仍需用真实的 Windows 游戏环境验证。请先备份存档，用测试账号和副本试用。

## 第一次打开

**先看「存档」里的 Steam 账号。** 管理器会扫描 `%APPDATA%\Nightreign\<SteamID64>\`。点「复制路径」，把它粘贴到文件资源管理器中，就能看到这个账号的文件。

- 找不到 `NR0000.sl2` 时，用这个账号启动一次原版游戏并存档。退出游戏后点「重新扫描」。
- 电脑上有多个账号时，先核对当前登录的 Steam 账号。手动选择只对本次运行有效，启动游戏前还要登录对应账号。无法确认归属的旧备份会保留，不能直接还原给新账号。

**准备好整合包再出发。** 安装包里没有游戏、me3 或第三方模组。请先装好 me3，把已有的清单放在 `%LOCALAPPDATA%\Nightferry\packs\<id>\pack.toml`，目录名要与清单里的 `id` 一致。重启管理器后到「出发」选包，调整模组开关和顺序。

原版存档只读。在「存档」点「新建存档副本」，选好整合包。用原版做底本时，me3 会在首次启动时复制文件。管理器生成的启动配置固定使用 `start_online = false`。

## 和朋友核对模组

打开「分享与安装」，选中整合包后点「生成分享码」。朋友把收到的文本粘贴进来，点「解析安装计划」，就能看到本地已有的文件和缺的文件。

分享码只带清单。缺少模组时，到来源页下载，再把文件拖入窗口或点「选择文件」导入。管理器会按清单里的 SHA-256 核对文件。整包导入导出、新建整合包和 Nexus Mods 自动下载还在开发。分享安装后的清单保存和部分文件校验仍需完善，请保留原清单。

## 一局结束后

在「战绩」点「记录一局」，第一行填自己，其余行填队友。没记下承伤就把那一格留空，填 `0` 表示这一局确实没受伤。保存后点一个队员，两张环形图会一起切到他的输出和承伤。点历史记录可以再看这局结算。

战绩按 Steam 账号保存在本机。管理器不会读取游戏内存，也不会从原版存档补出以前的战绩。想让结算自动弹出，需要能写入本地结算文件的工具。可以先用[三人对局示例试一次](docs/settlements.md)。

## 从源码运行

根目录是 Rust 工作区，桌面端在独立的 `desktop/` 工作区。准备好 Rust stable 和 [Tauri 的系统依赖](https://v2.tauri.app/start/prerequisites/)，从仓库根目录运行以下命令。Windows 可使用 Git Bash。

```sh
cargo test --workspace --locked
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
WASM_BINDGEN=wasm-bindgen sh desktop/build-ui.sh
cargo run --locked --manifest-path desktop/Cargo.toml -p nightferry-shell
```

macOS 使用演示数据。Windows 默认访问本机的 Steam 账号和游戏目录。字体授权见 [Cinzel](design/fonts/cinzel/OFL.txt)、[Inter](design/fonts/inter/OFL.txt) 和 [Noto Serif SC](design/fonts/noto-serif-sc/OFL.txt)。

[项目结构](DESIGN.md) · [需求记录](REQUIREMENTS.md) · [Windows 构建](.github/workflows/windows.yml)
