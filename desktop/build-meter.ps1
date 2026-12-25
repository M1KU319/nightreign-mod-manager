#Requires -Version 7.0
# 在 Windows 构建目录中编译上游模组。运行此脚本无需安装游戏，也不启动 DLL。
[CmdletBinding()]
param(
    [string]$SourceDirectory = (Join-Path $PSScriptRoot '../.scratch/meter-source')
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$source = (Resolve-Path -LiteralPath $SourceDirectory).Path
$revision = 'd191fb9f131056ea28b892f8f62c20821ed12426'
$head = git -C $source rev-parse HEAD
if ($LASTEXITCODE -ne 0 -or $head -ne $revision) {
    throw "Expected NightreignModSource at $revision"
}
$changes = git -C $source status --porcelain
if ($LASTEXITCODE -ne 0 -or $changes) { throw 'Use a clean checkout of NightreignModSource' }

$module = Join-Path $source 'native/DamageMeter'
$build = Join-Path $module 'build'
$dest = Join-Path $PSScriptRoot 'shell/meter'
foreach ($dir in $build, $dest) {
    if (Test-Path -LiteralPath $dir) { throw "Expected a new output directory: $dir" }
}

# 该版本不带图集。用上游的生成脚本，避免依赖 Windows 上的 py 启动器。
$atlas = Join-Path $module 'assets/ui/dm_ui.png'
if (-not (Test-Path -LiteralPath $atlas -PathType Leaf)) {
    [IO.Directory]::CreateDirectory((Split-Path $atlas)) | Out-Null
    python (Join-Path $module 'make_atlas.py') $atlas
    if ($LASTEXITCODE -ne 0) { throw 'Could not build the DamageMeter atlas' }
}
& (Join-Path $module 'Build.ps1') -Target Dll
$result = Get-Content -LiteralPath (Join-Path $build 'build-result.json') -Raw | ConvertFrom-Json
$dll = Join-Path $build 'NightreignDamageMeter.dll'
if ((Get-FileHash -LiteralPath $dll -Algorithm SHA256).Hash -ne $result.dll.sha256) {
    throw 'DamageMeter DLL does not match the build result'
}

# 只收集 DLL、配置、图集和字体，保留上游授权文件，不捆绑源码或中间产物。
$licenses = Join-Path $dest 'licenses'
[IO.Directory]::CreateDirectory($licenses) | Out-Null
Copy-Item -LiteralPath $dll -Destination $dest
Copy-Item -LiteralPath (Join-Path $build 'assets') -Destination $dest -Recurse
Copy-Item -LiteralPath (Join-Path $source 'LICENSE') -Destination $licenses
Copy-Item -LiteralPath (Join-Path $source 'THIRD-PARTY-NOTICES.md') -Destination $licenses
foreach ($dependency in 'imgui', 'minhook') {
    Copy-Item -LiteralPath (Join-Path $source "native/common/$dependency/LICENSE.txt") `
        -Destination (Join-Path $licenses "$dependency-LICENSE.txt")
}
"https://github.com/aa903061825/NightreignModSource/tree/$revision/native/DamageMeter" |
    Set-Content -LiteralPath (Join-Path $licenses 'SOURCE.txt') -Encoding utf8NoBOM

# 游戏内仍可手动打开原面板，自动结算只由客户端弹出。
$ini = Get-Content -LiteralPath (Join-Path $module 'DamageMeter.ini') -Raw -Encoding utf8
$ini = $ini -replace '(?m)^Settle=0(?=\r?$)', 'Settle=2' -replace '(?m)^ShowTaken=0(?=\r?$)', 'ShowTaken=1'
if ($ini -notmatch '(?m)^Settle=2\r?$' -or $ini -notmatch '(?m)^ShowTaken=1\r?$') {
    throw 'Unexpected DamageMeter preferences'
}
Set-Content -LiteralPath (Join-Path $dest 'DamageMeter.ini') -Value $ini -Encoding utf8NoBOM -NoNewline
foreach ($asset in @(
    'assets/ui/dm_ui.png',
    'assets/fonts/Cinzel-Bold.ttf', 'assets/fonts/NotoSerifSC-Regular.ttf', 'assets/fonts/NotoSerifSC-Semibold.ttf',
    'assets/fonts/OFL-Cinzel.txt', 'assets/fonts/OFL.txt'
)) {
    if ((Get-Item -LiteralPath (Join-Path $dest $asset)).Length -eq 0) { throw "Empty resource: $asset" }
}
