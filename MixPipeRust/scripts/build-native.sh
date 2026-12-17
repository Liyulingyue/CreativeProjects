#!/usr/bin/env bash
# 构建 MixPipeRust 的原生（Linux/macOS/Windows 桌面）产物。
#
# 产物：
#   target/release/libmixpipe.so        （Linux）/ mixpipe.dll（Windows）/ libmixpipe.dylib（macOS）
#   target/release/examples/*           全部示例可执行文件
#
# 用法：
#   bash scripts/build-native.sh              # 库 + 示例，release
#   bash scripts/build-native.sh --lib       # 仅库
#   bash scripts/build-native.sh --examples  # 仅示例
#   bash scripts/build-native.sh --camera    # 启用 camera 特性（xcap，需桌面环境）
#   bash scripts/build-native.sh --debug    # debug 构建（开发用）
set -euo pipefail
cd "$(dirname "$0")/.."

export PATH="$HOME/.cargo/bin:$PATH"

# 默认构建项
BUILD_LIB=1
BUILD_EXAMPLES=1
# release / debug
PROFILE="release"
# 附加特性
FEATURES=""

for arg in "$@"; do
    case "$arg" in
        --lib)        BUILD_LIB=0; BUILD_EXAMPLES=0 ;;
        --examples)   BUILD_LIB=0; BUILD_EXAMPLES=1 ;;
        --camera)     FEATURES="${FEATURES} camera" ;;
        --debug)      PROFILE="debug" ;;
        -h|--help)
            sed -n '2,13p' "$0" | sed 's/^# \{0,1\}//'
            exit 0 ;;
        *)
            echo "未知参数: $arg（使用 --help 查看用法）" >&2
            exit 1 ;;
    esac
done

if [ "$PROFILE" = "release" ]; then
    CARGO_FLAGS=(--release)
else
    CARGO_FLAGS=()
fi

# 组装 --features（去重、去空）
if [ -n "$FEATURES" ]; then
    FEATURE_ARGS=(--features "${FEATURES}")
else
    FEATURE_ARGS=()
fi

if [ "$BUILD_LIB" -eq 1 ]; then
    echo "==> 构建库 (${PROFILE})..."
    cargo build "${CARGO_FLAGS[@]}" "${FEATURE_ARGS[@]}"
fi

if [ "$BUILD_EXAMPLES" -eq 1 ]; then
    echo "==> 构建全部示例 (${PROFILE})..."
    cargo build "${CARGO_FLAGS[@]}" "${FEATURE_ARGS[@]}" --examples
fi

echo ""
echo "原生产物已构建完成。"
echo "库：  target/${PROFILE}/"
echo "示例：target/${PROFILE}/examples/"
echo ""
echo "运行示例（需先下载模型）：cargo run --release --example pipeline -- <图片路径>"
