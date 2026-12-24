#!/bin/sh
# 生成一份界面桩件：在浏览器里用真实宿主的数据和一份假的 Tauri 桥接跑 Leptos 界面。
# 用途：没有窗口服务的环境里验证界面；并行开发时各条线各生成一份，互不干扰。
#
# 用法：source .scratch/env.sh && sh desktop/make-harness.sh <名字> [dist 目录]
#   名字      桩件放在 .scratch/harness-<名字>/，里面的脚本可以随便改
#   dist 目录 界面产物，默认 desktop/ui/dist；并行时用 NIGHTFERRY_DIST 构建出来的目录
#
# 打开方式：在仓库根目录跑 `python3 -m http.server 8765 --bind 127.0.0.1`，
#           再打开 http://127.0.0.1:8765/.scratch/harness-<名字>/index.html
set -eu

name="$1"
root="$(cd "$(dirname "$0")/.." && pwd)"
dist="${2:-$root/desktop/ui/dist}"
out="$root/.scratch/harness-$name"
mkdir -p "$out"

(cd "$root" && cargo run -q -p nightferry-app --example harness_data) > "$out/data.js"
rel="$(python3 -c 'import os, sys; print(os.path.relpath(sys.argv[1], sys.argv[2]))' "$dist" "$out")"
sed "s|__DIST__|$rel|g" "$root/desktop/harness/index.html" > "$out/index.html"
cp "$root/desktop/harness/stub.js" "$out/stub.js"
mkdir -p "$out/preview/assets"
cp "$dist/preview/assets/cover.png" "$dist/preview/assets/nightferry.jpg" "$out/preview/assets/"
cp "$dist/icons.svg" "$out/"

echo "桩件在 $out"
echo "打开 http://127.0.0.1:8765/.scratch/harness-$name/index.html（先在仓库根目录起本机服务）"
