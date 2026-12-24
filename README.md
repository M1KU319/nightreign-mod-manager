# NIGHTFERRY

NIGHTFERRY 是《艾尔登法环 黑夜君临》的 Windows 模组管理器。你可以给每个整合包绑定独立存档，用分享码和朋友核对模组，打完一局再看自己和队友的输出与承伤。

## 下载 Windows 版

**第一次用，直接下 [v0.2.0 的 EXE 安装包](https://github.com/M1KU319/nightreign-mod-manager/releases/download/v0.2.0/Nightferry-0.2.0-windows-x64-setup.exe)。** 双击安装即可。习惯用 MSI 的话，同一行选 MSI 就行。GitHub 上的 `Source code` 是源码，里面没有安装程序。

| 版本和发布说明 | 适合谁 | EXE | MSI |
| --- | --- | --- | --- |
| [v0.2.0 新版界面](https://github.com/M1KU319/nightreign-mod-manager/releases/tag/v0.2.0) | 想在首页换包、分享模组、查看最近一局 | [下载 EXE](https://github.com/M1KU319/nightreign-mod-manager/releases/download/v0.2.0/Nightferry-0.2.0-windows-x64-setup.exe) | [下载 MSI](https://github.com/M1KU319/nightreign-mod-manager/releases/download/v0.2.0/Nightferry-0.2.0-windows-x64.msi) |
| [v0.1.0 经典界面](https://github.com/M1KU319/nightreign-mod-manager/releases/tag/v0.1.0) | 想继续用原来的侧栏和「出发」页 | [下载 EXE](https://github.com/M1KU319/nightreign-mod-manager/releases/download/v0.1.0/Nightferry-0.1.0-windows-x64-setup.exe) | [下载 MSI](https://github.com/M1KU319/nightreign-mod-manager/releases/download/v0.1.0/Nightferry-0.1.0-windows-x64.msi) |

两个版本都面向 Windows x64，共用安装标识和本地数据目录。**选一版安装，换版前先备份。** 经典版导入模组后可能不会保存新清单，请保留原始 `pack.toml`。

> 这是非官方开发预览版，安装包未签名。真实游戏里的存档切换、云同步和联机模组兼容性仍需实测。请先用测试账号和存档副本试用。安装包不含游戏、me3 或第三方模组。

<details>
<summary>看 10 秒动效预览（界面原型，使用示例数据）</summary>

![首页、结算面板和队员伤害占比的操作演示](docs/images/preview.gif)

也可以[在浏览器中打开原型](design/preview/README.md)，自己试试分享和安装。

</details>

## 第一次打开

下文按新版界面说明。经典版请看 [v0.1.0 使用说明](https://github.com/M1KU319/nightreign-mod-manager/blob/v0.1.0/README.md)。

1. **核对 Steam 账号。** 在「存档」看管理器找到的目录。点「复制路径」，粘贴到文件资源管理器的地址栏，就能看到这个账号的文件。找不到 `NR0000.sl2` 时，先用这个账号启动一次原版游戏并存档，退出后点「重新扫描」。
2. **选一个整合包。** 首页显示「尚未安装整合包」时，有分享码就点「安装模组」。手头已有完整目录，就把它放到 `%LOCALAPPDATA%\Nightferry\packs\` 下，让清单位于 `packs\<id>\pack.toml`，再重启管理器。目录名要与清单里的 `id` 一致。[查看清单示例](REQUIREMENTS.md#整合包清单示例)
3. **给整合包绑一份副本。** 在「存档」点「新建存档副本」，选好要用的整合包。以原版为底本时，首次启动由 me3 创建副本。管理器只读取原版 `NR0000.sl2`，不会把模组存档写回原版。
4. **回首页启动。** 先装好 me3。在「模组」调整开关和加载顺序。启动按钮不可用时，点上方的状态查看缺少的文件或版本冲突。管理器生成的 me3 配置固定使用 `start_online = false`。

管理器会扫描 `%APPDATA%\Nightreign\<SteamID64>\`。同一台电脑有多个账号时，手动选择只对本次运行有效。启动前请登录对应的 Steam 账号并重新扫描。

要回到之前的进度，先退出游戏，在「存档」找到对应的备份再还原。还原前管理器会先备份当前副本。无法确认归属的旧备份会保留，不能跨账号还原。

## 和朋友装同一套模组

**发给朋友**　在「分享与安装」选好整合包，点「生成分享码」再复制。以 `NF1.` 开头的文本包含清单、开关和加载顺序。模组文件、配置文件的内容、存档和 API key 都不会随码传过去。

**收到分享码**　粘贴后点「解析安装计划」。文件已齐就点「安装整合包」。缺文件时，点「全部打开文件页」，从来源页下载原文件，直接拖进窗口或点「选择文件…」。手动导入无需 Nexus Mods 账号授权。管理器按 SHA-256 核对文件，全部通过后保存新清单。看到「整合包已保存」就可以点「在首页使用」。

| 安装时遇到的问题 | 怎么处理 |
| --- | --- |
| 提示「缺随包文件」 | 向分享方索取有权分发的完整目录，按上面的目录结构放好。 |
| 缺少 SHA-256，或原文件校验失败 | 核对下载的文件版本，别先解压。清单缺值时，请分享方补全后重新生成分享码。 |
| 本地已有相同 ID 的不同清单 | 管理器会保留本地设置。请分享方换一个 ID 再生成分享码。 |

目前还不能在客户端新建整合包或导入导出整包 ZIP。Nexus Mods 的 API key 仅用于浏览榜单，无法开启自动下载。只安装来自可信来源的模组，尤其是 DLL。

## 打完一局怎么看伤害

打开「战绩」点「记录一局」。第一行是自己，后面填队友。没记下承伤就留空，填 `0` 表示确实没受伤。保存后点一个队员，两张环形图会一起切到他的输出和承伤占比。首页可以重看最近一局，历史战绩按 Steam 账号分开保存。

**想让结算自动弹出，需要有工具把每局数据写到本机收件目录。** 只启动游戏不会自动采集伤害，管理器也不会从旧存档里还原战绩。可以用[三人对局示例](docs/settlements.md)试一次，检查弹窗和统计结果。

## 开发与文档

- [从源码运行、构建和测试](DESIGN.md)
- [功能进度与整合包格式](REQUIREMENTS.md)
- [本地结算文件与统计口径](docs/settlements.md)
- [在浏览器里试用界面原型](design/preview/README.md)

字体授权见 [Cinzel](design/fonts/cinzel/OFL.txt)、[Inter](design/fonts/inter/OFL.txt) 和 [Noto Serif SC](design/fonts/noto-serif-sc/OFL.txt)。
