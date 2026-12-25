#!/usr/bin/env bash
# 网盘客户端包装脚本（Git Bash / MSYS 环境）。
#
# 为什么需要它：MSYS 会把命令行里以 "/" 开头的参数当成 Windows 路径做转换，
# 例如 `python sfm.py browse /` 会变成 "/C:/Program Files/Git"，服务端直接报
# "找不到这个路径"。这里对所有参数关闭转换（MSYS_NO_PATHCONV=1），
# 只在 upload 命令里把本地文件路径用 cygpath 转回 Windows 形式。
#
# 用法： bash sfm.sh <命令> [参数]   （和 sfm.py 完全一致）
#
# 不是 Windows / Git Bash 的环境不需要这个脚本，直接 `python sfm.py ...`。

set -euo pipefail

export MSYS_NO_PATHCONV=1
export MSYS2_ARG_CONV_EXCL='*'

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# 关闭了路径转换，脚本自身路径要自己转成 Windows 形式给原生 python
if command -v cygpath >/dev/null 2>&1; then
  DIR_WIN="$(cygpath -w "$DIR")"
else
  DIR_WIN="$DIR"
fi
PY="${PYTHON:-python}"

cmd="${1:-}"
if [ -z "$cmd" ]; then
  echo "用法： bash sfm.sh <命令> [参数]" >&2
  exit 2
fi
shift

if [ "$cmd" = "upload" ]; then
  # 最后一个「位置参数」是远端目录，前面的是本地文件 → 需要 Windows 路径。
  # 注意选项（--overwrite 及其值）不能算进位置参数里。
  positionals=()
  prev=""
  for a in "$@"; do
    case "$a" in
      --*) prev="$a"; continue ;;
    esac
    if [ "$prev" = "--overwrite" ]; then prev=""; continue; fi
    positionals+=("$a")
    prev=""
  done
  n=${#positionals[@]}
  if [ "$n" -lt 2 ]; then
    echo "用法： sfm.sh upload <本地文件...> <远端目录> [--overwrite never|replace|rename]" >&2
    exit 2
  fi
  remote="${positionals[$((n-1))]}"
  locals=()
  for ((i=0; i<n-1; i++)); do
    a="${positionals[$i]}"
    if command -v cygpath >/dev/null 2>&1 && [ -e "$a" ]; then
      a="$(cygpath -w "$a")"
    fi
    locals+=("$a")
  done
  # 选项原样透传
  opts=()
  prev=""
  for a in "$@"; do
    if [ "$prev" = "--overwrite" ]; then opts+=("$a"); prev=""; continue; fi
    if [ "$a" = "--overwrite" ]; then opts+=("$a"); prev="--overwrite"; fi
  done
  exec "$PY" "$DIR_WIN/sfm.py" upload "${locals[@]}" "$remote" ${opts[@]+"${opts[@]}"}
fi

if [ "$cmd" = "download" ] || [ "$cmd" = "zip" ]; then
  # 最后一个参数是本地落盘路径
  n=$#
  out="${!n}"
  if command -v cygpath >/dev/null 2>&1; then
    out="$(cygpath -w "$out")"
  fi
  set -- "${@:1:n-1}" "$out"
  exec "$PY" "$DIR_WIN/sfm.py" "$cmd" "$@"
fi

# 通用：凡是带 --file 的命令，把它的值转成 Windows 路径（MSYS 关闭了路径转换）
case "$cmd" in
  append|write|patch|set-unit|append-unit)
    newargs=()
    prev=""
    for a in "$@"; do
      if [ "$prev" = "--file" ] && command -v cygpath >/dev/null 2>&1 && [ -e "$a" ]; then
        a="$(cygpath -w "$a")"
      fi
      newargs+=("$a")
      prev="$a"
    done
    exec "$PY" "$DIR_WIN/sfm.py" "$cmd" "${newargs[@]}"
    ;;
esac

exec "$PY" "$DIR_WIN/sfm.py" "$cmd" "$@"
