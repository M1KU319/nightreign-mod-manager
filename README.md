# NIGHTFERRY

NIGHTFERRY 是《艾尔登法环 黑夜君临》的 Windows 模组管理器。你可以给每个整合包绑定独立存档，用分享码和朋友核对模组，打完一局再看自己和队友的输出与承伤。

> **v0.4.0 已内置 me3。** 安装 Steam 版游戏和 NIGHTFERRY 后，把下载的模组拖进窗口，给整合包绑定存档副本，就能从首页启动。无需另装加载器或手写配置。

## 下载 Windows 版

**[下载 v0.4.0 Windows x64 安装包（EXE）](https://github.com/M1KU319/nightreign-mod-manager/releases/download/v0.4.0/Nightferry-0.4.0-windows-x64-setup.exe)**　[查看安装步骤](#第一次打开) · [支持的模组格式](#导入和更新本地模组) · [开启自动统计](#打完一局怎么看伤害)

EXE 和 MSI 选一个就够了。GitHub 上的 `Source code` 是源码，里面没有安装程序。

| 版本和发布说明 | 适合谁 | EXE | MSI |
| --- | --- | --- | --- |
| [v0.4.0 本地导入](https://github.com/M1KU319/nightreign-mod-manager/releases/tag/v0.4.0) | 想直接拖入模组、更新整合包、查看冲突，或省去安装 me3 这一步 | [下载 EXE](https://github.com/M1KU319/nightreign-mod-manager/releases/download/v0.4.0/Nightferry-0.4.0-windows-x64-setup.exe) | [下载 MSI](https://github.com/M1KU319/nightreign-mod-manager/releases/download/v0.4.0/Nightferry-0.4.0-windows-x64.msi) |
| [v0.3.0 自动结算](https://github.com/M1KU319/nightreign-mod-manager/releases/tag/v0.3.0) | 想自动记录输出和承伤，打完一局直接看结算 | [下载 EXE](https://github.com/M1KU319/nightreign-mod-manager/releases/download/v0.3.0/Nightferry-0.3.0-windows-x64-setup.exe) | [下载 MSI](https://github.com/M1KU319/nightreign-mod-manager/releases/download/v0.3.0/Nightferry-0.3.0-windows-x64.msi) |
| [v0.2.0 首页改版](https://github.com/M1KU319/nightreign-mod-manager/releases/tag/v0.2.0) | 想在首页换包、分享模组、查看最近一局 | [下载 EXE](https://github.com/M1KU319/nightreign-mod-manager/releases/download/v0.2.0/Nightferry-0.2.0-windows-x64-setup.exe) | [下载 MSI](https://github.com/M1KU319/nightreign-mod-manager/releases/download/v0.2.0/Nightferry-0.2.0-windows-x64.msi) |
| [v0.1.0 经典界面](https://github.com/M1KU319/nightreign-mod-manager/releases/tag/v0.1.0) | 想继续用原来的侧栏和「出发」页 | [下载 EXE](https://github.com/M1KU319/nightreign-mod-manager/releases/download/v0.1.0/Nightferry-0.1.0-windows-x64-setup.exe) | [下载 MSI](https://github.com/M1KU319/nightreign-mod-manager/releases/download/v0.1.0/Nightferry-0.1.0-windows-x64.msi) |

各版本共用安装标识和本地数据目录。**换版前请备份存档和 `%LOCALAPPDATA%\Nightferry\`。** 旧版无法读取含自动统计记录的新版战绩文件。经典版导入模组后可能不会保存新清单，请保留原始 `pack.toml`。

> 这是非官方开发预览版，安装包未签名。真实游戏里的存档切换、云同步和联机模组兼容性仍需实测。请先用测试账号和存档副本试用。v0.3.0 和更早的版本需要单独安装 me3。

<details>
<summary>看 10 秒动效预览（界面原型，使用示例数据）</summary>

![首页、结算面板和队员伤害占比的操作演示](docs/images/preview.gif)

也可以[在浏览器中打开原型](design/preview/README.md)，自己试试分享和安装。

</details>

## 第一次打开

下文按新版界面说明。经典版请看 [v0.1.0 使用说明](https://github.com/M1KU319/nightreign-mod-manager/blob/v0.1.0/README.md)。

1. **核对 Steam 账号。** 在「存档」看管理器找到的目录。点「复制路径」，粘贴到文件资源管理器的地址栏，就能看到这个账号的文件。找不到 `NR0000.sl2` 时，先用这个账号启动一次原版游戏并存档，退出后点「重新扫描」。
2. **选一个整合包。** 把下载的压缩包拖进窗口，或点「导入本地模组」选文件夹。如果朋友发来以 `NF1.` 开头的分享码，点「分享码安装」。
3. **给整合包绑一份副本。** 在「存档」点「新建存档副本」，选好要用的整合包。以原版为底本时，首次启动由 me3 创建副本。管理器只读取原版 `NR0000.sl2`，不会把模组存档写回原版。
4. **回首页启动。** 在「模组」调整开关和加载顺序。启动按钮不可用时，点上方的状态查看缺少的文件或版本冲突。管理器生成的 me3 配置固定使用 `start_online = false`。

点右上角的「启动记录与环境」，可以看到 **内置 me3 0.14.0 · 已就绪**。安装版只使用随包的 [me3](https://github.com/garyttierney/me3/releases/tag/v0.14.0)，电脑上原有的 me3 可以保留。提示「需要修复」时，请重新安装 NIGHTFERRY。整合包指定了其他版本时，先向作者确认有没有兼容的版本。

管理器会扫描 `%APPDATA%\Nightreign\<SteamID64>\`。同一台电脑有多个账号时，手动选择只对本次运行有效。启动前请登录对应的 Steam 账号并重新扫描。

要回到之前的进度，先退出游戏，在「存档」找到对应的备份再还原。还原前管理器会先备份当前副本。无法确认归属的旧备份会保留，不能跨账号还原。

## 导入和更新本地模组

下载好模组后，在首页点 **「导入本地模组」**，或者直接把文件拖进窗口。不需要分享码和 Nexus Mods 账号。

1. **选文件。** ZIP、7z、DLL 和 `regulation.bin` 都能直接选，也能一次选多个。DLL 旁边还有配置文件时，选整个文件夹。单独选 `.dcx` 文件时，请保留 `parts`、`chr` 等上级目录。RAR 和分卷包请先完整解压。
2. **选整合包。** 想单独试一套玩法，在「导入到」选「新建整合包」并起名。给现有包加模组，就选那个包。看清勾选的条目再确认。DLL 会在启用后随游戏加载，请只选你信任的插件。
3. **看导入结果。** 管理器会选中新包，打开「模组」页。比如两个模组都有 `regulation.bin`，你会看到文件名和冲突对象。管理器不会合并它们。可以先关掉其中一个，再给新包绑定存档副本。

![两件披风都包含 parts/cape.dcx，取消勾选其中一个即可避开冲突](docs/images/local-import.png)

换包时，在首页点「当前整合包」。下次打开还会选中它。

**有了新版文件**，退出游戏，到「模组」点「更新整合包」。新版放在原位置就点「重新扫描上次的文件」，换了路径就重新选。确认前能看到哪些会更新，哪些已安装。本地同名项更新后保留开关和顺序，包里的其他模组与存档绑定也保留。上次选择的路径只记在本机。管理器不会上网寻找新版。

如果下载的是整合包，选带有模组文件的完整目录或压缩包。管理器能读随包模组的 `pack.toml` 和使用包内相对路径的 Nightreign me3 v1 配置。没有清单时，会查找 DLL、`regulation.bin` 和 `parts`、`chr`、`map` 等资源目录。如果手上只有第三方启动器，请先找到它实际下载的模组目录。依赖其他加载器、专用启动器或补丁工具的模组，请按作者说明安装。

## 和朋友装同一套模组

**发给朋友**　在「分享与安装」选好整合包，点「生成分享码」再复制。以 `NF1.` 开头的文本包含清单、开关和加载顺序。模组文件、配置文件的内容、存档和 API key 都不会随码传过去。

**收到分享码**　粘贴后点「解析安装计划」。文件已齐就点「安装整合包」。缺文件时，点「全部打开文件页」，从来源页下载原文件，直接拖进窗口或点「选择文件…」。手动导入无需 Nexus Mods 账号授权。管理器按 SHA-256 核对文件，全部通过后保存新清单。看到「整合包已保存」就可以点「在首页使用」。

| 安装时遇到的问题 | 怎么处理 |
| --- | --- |
| 提示「缺随包文件」 | 向分享方索取有权分发的完整目录，点「导入本地模组」。 |
| 缺少 SHA-256，或原文件校验失败 | 核对下载的文件版本，别先解压。清单缺值时，请分享方补全后重新生成分享码。 |
| 本地已有相同 ID 的不同清单 | 管理器会保留本地设置。请分享方换一个 ID 再生成分享码。 |

分享码不能代替本地模组文件。客户端暂时不能导出完整整合包 ZIP。Nexus Mods 的 API key 仅用于浏览榜单，无法开启自动下载。

## 打完一局怎么看伤害

使用 v0.3.0 或更新版本时，在「战绩」点一次 **「开启内置统计」**。没有整合包时，管理器会新建「独立出征」。到「存档」给它绑定副本，再从首页启动游戏。打完一局，管理器会自动保存战绩，弹出自己和队友的输出与承伤。接着打下一局就行，不用退出游戏，请保持管理器运行。

内置统计默认关闭，按 Steam 账号保存设置。模组联机时，[DamageMeter](https://github.com/aa903061825/NightreignModSource/tree/d191fb9f131056ea28b892f8f62c20821ed12426/native/DamageMeter) 会在队内同步战斗数据、装备和路线。队友也要启用兼容版本，没收到的数据会显示「未记录」。[查看统计口径和弹窗排查方法](docs/settlements.md)

## 开发与文档

- [Windows 实机交接与检查清单](docs/windows-handoff.md)
- [从源码运行、构建和测试](DESIGN.md)
- [功能进度与整合包格式](REQUIREMENTS.md)
- [本地结算文件与统计口径](docs/settlements.md)
- [在浏览器里试用界面原型](design/preview/README.md)

字体授权见 [Cinzel](design/fonts/cinzel/OFL.txt)、[Inter](design/fonts/inter/OFL.txt) 和 [Noto Serif SC](design/fonts/noto-serif-sc/OFL.txt)。
