#!/bin/sh
# 构建界面：Leptos → WebAssembly → desktop/ui/dist，壳会把它嵌进应用。
#
# 用法：source .scratch/env.sh && sh desktop/build-ui.sh
# 环境变量：CARGO_TARGET_DIR、WASM_BINDGEN、NIGHTFERRY_DIST 可以覆盖默认值。
# 并行开发时给每条线一个自己的 NIGHTFERRY_DIST，免得后构建的覆盖先构建的。
# wasm-bindgen CLI 的版本必须与 desktop/ui/Cargo.toml 里 wasm-bindgen 的版本一致。
set -eu

root="$(cd "$(dirname "$0")/.." && pwd)"
target="${CARGO_TARGET_DIR:-$root/.scratch/target-desktop}"
wasm_bindgen="${WASM_BINDGEN:-$root/.scratch/tools/bin/wasm-bindgen}"
dist="${NIGHTFERRY_DIST:-$root/desktop/ui/dist}"

CARGO_TARGET_DIR="$target" cargo build --locked \
  -p nightferry-ui \
  --target wasm32-unknown-unknown \
  --release \
  --manifest-path "$root/desktop/Cargo.toml"

rm -rf "$dist"
mkdir -p "$dist"
"$wasm_bindgen" --target web --out-dir "$dist" --out-name nightferry_ui \
  "$target/wasm32-unknown-unknown/release/nightferry-ui.wasm"
cp "$root/desktop/ui/index.html" "$dist/"

# 样式和字体直接用原型的设计文件，仓库里不存第二份。
cp "$root/design/tokens.css" "$root/design/app.css" "$dist/"
cp -R "$root/design/fonts" "$dist/fonts"
# 只共用预览的样式和图片。所有页面和数据都由 Leptos 与宿主提供。
mkdir -p "$dist/preview/assets"
cp "$root/design/preview/preview.css" "$dist/preview/"
cp "$root/design/preview/assets/cover.png" "$root/design/preview/assets/nightferry.jpg" "$dist/preview/assets/"
cp "$root/desktop/ui/client.css" "$root/desktop/ui/icons.svg" "$dist/"

echo "界面已构建到 $dist"
