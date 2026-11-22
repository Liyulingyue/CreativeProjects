#!/usr/bin/env bash
# ============================================================
# Tauri Android 一键编译脚本（配合 tauri-android-builder 镜像）
#
# 用法: ./build-apk.sh <Tauri项目路径> [cargo tauri 额外参数]
# 示例:
#   ./build-apk.sh ~/Codes/CreativeProjects/TauriAndroidBuilder/projects/PocketLLM
#       → 默认出 debug APK（免签名，可直接安装到手机）
#   ./build-apk.sh <项目> --apk
#       → release APK（分发用，需先配置签名才能安装）
#
# 产物位置: <项目>/src-tauri/gen/android/app/build/outputs/apk/
# ============================================================
set -euo pipefail

PROJECT_DIR="$(realpath "${1:?缺少参数: 请传入 Tauri 项目路径}")"
shift || true

IMAGE="tauri-android-builder:latest"
GEN_DIR="$PROJECT_DIR/src-tauri/gen/android"

# 命名卷缓存 —— 删容器/换项目都不会丢，二次编译不重复下载
CACHE_VOLS=(
  -v "tauri-android_gradle:/home/builder/.gradle"
  -v "tauri-android_cargo:/home/builder/.cargo"
  -v "tauri-android_npm:/home/builder/.npm"
)

# 挂载策略：支持项目内的 path 依赖（如 PocketLLM 引用 ../../../../references）
# 项目位于本机 CreativeProjects 工作区 → 挂载整个工作区；否则只挂项目目录
# 注意：cargo 的 config.toml 发现是从调用目录向上查找的，不会误读 references 内部
# 的 target-cpu=native 配置
WS_ROOT="$HOME/Codes/CreativeProjects"
if [[ "$PROJECT_DIR" == "$WS_ROOT"/* ]]; then
  REL="${PROJECT_DIR#"$WS_ROOT"/}"
  SRC_MOUNT=(-v "$WS_ROOT:/workspace")
  WORKDIR="/workspace/$REL"
else
  SRC_MOUNT=(-v "$PROJECT_DIR:/project")
  WORKDIR="/project"
fi
RUN_ARGS=(--rm -t "${CACHE_VOLS[@]}" "${SRC_MOUNT[@]}" -w "$WORKDIR" "$IMAGE")

# 前端依赖：package.json 存在但 node_modules 缺失 → 容器内 npm install
if [ -f "$PROJECT_DIR/package.json" ] && [ ! -d "$PROJECT_DIR/node_modules" ]; then
  echo ">>> 安装前端依赖 (npm install)"
  docker run "${RUN_ARGS[@]}" npm install
fi

# 项目还没有 android 工程时先 init（只需一次）
if [ ! -d "$GEN_DIR" ]; then
  echo ">>> 首次编译: 先执行 cargo tauri android init"
  docker run "${RUN_ARGS[@]}" cargo tauri android init
fi

# 国内网络: gradle 发行版下载地址换成腾讯镜像（幂等替换，版本无关）
WRAPPER_PROPS="$GEN_DIR/gradle/wrapper/gradle-wrapper.properties"
if [ -f "$WRAPPER_PROPS" ] && grep -q "services.gradle.org" "$WRAPPER_PROPS"; then
  echo ">>> gradle wrapper 切换到腾讯镜像源"
  sed -i 's|services.gradle.org/distributions|mirrors.cloud.tencent.com/gradle|' "$WRAPPER_PROPS"
fi

# 默认参数: 只出 APK（跳过 aab）；--debug 免签名可直接安装
ARGS=("$@")
if [ "${#ARGS[@]}" -eq 0 ]; then
  ARGS=(--apk --debug)
fi

echo ">>> 开始编译: $PROJECT_DIR (参数: ${ARGS[*]})"
exec docker run "${RUN_ARGS[@]}" cargo tauri android build "${ARGS[@]}"
