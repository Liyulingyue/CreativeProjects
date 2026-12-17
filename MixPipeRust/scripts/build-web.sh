#!/usr/bin/env bash
# 构建 MixPipeRust 的 Web/WASM 产物。
#
# 产物：
#   web/pkg/        wasm-pack 生成的 wasm 包（mixpipe.wasm + JS glue）
#   web/models/     供浏览器 fetch 的模型文件
#   web/demo.html   最小 demo 页面
#
# 用法：bash scripts/build-web.sh
# 运行：在 web/ 目录起一个 HTTP 服务器，浏览器打开 demo.html
set -euo pipefail
cd "$(dirname "$0")/.."

# 使用 rustup 工具链（含 wasm32 std）；部分环境系统 rustc 无 wasm32，需显式指定。
export PATH="$HOME/.cargo/bin:$PATH"
RUSTC_BIN="$(rustup which --toolchain stable rustc 2>/dev/null || true)"
if [ -n "$RUSTC_BIN" ]; then
    export RUSTC="$RUSTC_BIN"
fi

echo "==> 1. wasm-pack 构建 wasm 包..."
wasm-pack build --target web --out-dir web/pkg --release

echo "==> 2. 拷贝嵌入模型到 web/models/（供浏览器 fetch）..."
mkdir -p web/models
MODEL="${HOME}/.local/share/mixpipe/models/mobilenetv3_embed.onnx"
if [ -f "$MODEL" ]; then
    cp "$MODEL" web/models/
    echo "    已拷贝 mobilenetv3_embed.onnx"
else
    echo "    警告: 未找到 $MODEL"
    echo "    请手动将 mobilenetv3_embed.onnx 放到 web/models/ 后刷新页面"
fi

echo ""
echo "Web 产物已生成到 web/ 目录。"
echo "运行：cd web && python3 -m http.server 8080，浏览器打开 http://localhost:8080/demo.html"
