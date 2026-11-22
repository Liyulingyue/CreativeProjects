# TauriAndroidBuilder

**一句话定位**：一个把「Tauri 2 + Rust + Vite/React → Android APK」整套工具链烧进 Docker 镜像的本地构建环境——**本机零 SDK 依赖，一次构建镜像，之后任何 Tauri 项目一条命令出 APK**。

## 为什么需要它

把 Rust + Vite + React 的应用打包成安卓 APK，走 Tauri 2 路线需要一整条工具链：

```
JDK 17 + Android SDK + Android NDK + Rust(android target×4) + Node + tauri-cli
```

直接装在开发机上有三个问题：

1. **污染宿主机**：SDK/NDK 合计 4~6GB，版本一旦装错清理麻烦
2. **版本漂移**：Tauri 模板对 platform/build-tools 的要求随版本变化（详见「踩坑记录」），装少了 AGP 构建期报错
3. **国内网络**：Docker Hub / rust-lang.org / services.gradle.org / npm 四个环节全被墙或限速，裸装几乎必卡

本镜像把上述问题**一次性解决并固化**：工具链进镜像、版本锁死、镜像源全部内建。

## 核心设计：一次构建，多次使用

```
┌─────────────── 镜像（只构建一次, ~5.6GB）──────────────┐
│  JDK 17 · Android SDK(platform 36/37 + bt 36)         │
│  NDK r26d · Rust 1.100 + 4×android target             │
│  Node 22 · tauri-cli v2                               │
└────────────────────┬──────────────────────────────────┘
                     │ docker run -v 挂载
   项目目录 ←──────→ /project     ← APK 产物直接落回项目目录
   缓存命名卷 ←───→ ~/.gradle ~/.cargo ~/.npm  ← 二次编译免下载
```

- **镜像** = 工具链，全项目共用，改项目代码不用重建
- **项目目录挂载** = 容器只负责编译，源码和产物都在宿主机
- **命名卷缓存** = gradle 发行版、cargo crate、npm 包只下载一次
- **uid 对齐** = 镜像内运行用户的 uid 与宿主一致（`--build-arg UID`），产物文件不会变 root 所有

## 快速开始

### 0. 前置：docker 组权限（一次性）

```bash
sudo usermod -aG docker $USER   # 注销重登生效
```

### 1. 构建镜像（约 15~25 分钟，仅一次）

```bash
cd TauriAndroidBuilder
docker build -t tauri-android-builder --build-arg UID=$(id -u) .
```

> 国内网络下 Docker Hub 可能拉不动 ubuntu 基础镜像，先执行：
> ```bash
> docker pull docker.m.daocloud.io/library/ubuntu:24.04
> docker tag docker.m.daocloud.io/library/ubuntu:24.04 ubuntu:24.04
> ```

### 2. 编译任意 Tauri 项目

```bash
./build-apk.sh ~/path/to/你的tauri项目
```

脚本自动完成：`tauri android init`（仅首次）→ gradle wrapper 换腾讯镜像（幂等）→ 交叉编译 4 架构 Rust → gradle 组装 APK。

### 3. 安装到手机

```bash
adb install <项目>/src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
```

## 构建耗时参考（本机实测）

| 场景 | 耗时 |
|---|---|
| 镜像首次构建 | ~20 分钟（含 SDK/NDK 2.5GB + tauri-cli 编译） |
| 新项目首次编译 | ~12 分钟（init + 4 架构 Rust + gradle 依赖） |
| **同一项目二次编译** | **1~3 分钟**（缓存卷全命中） |

debug APK 含 4 架构 + 调试符号，约几百 MB 属正常；release 版小一个量级。

## Release 签名（正式分发时才需要）

```bash
docker run --rm \
  -v ~/keystore:/keys \
  -e TAURI_ANDROID_KEYSTORE_PATH=/keys/my.jks \
  -e TAURI_ANDROID_KEY_ALIAS=myalias \
  -e TAURI_ANDROID_KEYSTORE_PASSWORD=*** \
  -e TAURI_ANDROID_KEY_PASSWORD=*** \
  -v <项目>:/project -w /project \
  tauri-android-builder cargo tauri android build --apk
```

## 缓存与磁盘管理

```bash
docker volume ls | grep tauri-android_   # gradle / cargo / npm 三个缓存卷
docker volume rm tauri-android_gradle    # 某个缓存损坏时清掉重建
docker system prune                      # 清理悬空镜像层
```

镜像 + 缓存合计约 10~15GB（在 `/` 分区，注意预留）。

## 国内网络镜像源清单（已内建，海外环境可移除）

| 环节 | 症状（实测） | 方案 | 固化位置 |
|---|---|---|---|
| Docker Hub | `registry-1.docker.io` 超时 | DaoCloud 拉取重打标签 | 见「快速开始」 |
| rustup / crates.io | 51 KB/s 龟速 | rsproxy.cn（字节） | Dockerfile `ENV RUSTUP_*` + `config.toml` |
| Gradle 发行版 | `services.gradle.org` 10s 超时 | 腾讯镜像（秒下） | build-apk.sh 幂等 sed |
| npm | 慢 | npmmirror | Dockerfile `NPM_CONFIG_REGISTRY` |
| dl.google.com（SDK 组件） | ✅ 直连正常 | 无需处理 | — |
| maven central | ✅ 直连可用（1.6s） | 无需处理 | — |

## 踩坑记录（最有价值的部分）

以下问题在本次搭建中实际踩到并解决，换环境重建时可直接对照排查：

1. **rustup 龟速假死**：`static.rust-lang.org` 走 CloudFront，国内约 50 KB/s 且日志无进度输出（非 tty 模式），看似卡死实为限速——先 `docker exec` 测 `.partial` 文件增速再决定等待或换源
2. **镜像缺 gcc**：ubuntu 基础镜像无编译器，所有带 `build.rs` 的 crate 报 `linker cc not found`——补 `build-essential`，且**放在 SDK 层之后**避免缓存失效重下 2.5GB
3. **缓存卷 root 属主**：`.gradle`/`.npm` 若不在镜像内预创建，命名卷首次挂载点由 Docker 运行时生成（root 属主），gradle 报 `Could not create parent directory for lock file`
4. **SDK 组件版本**：Tauri 2026 模板要求 `platforms;android-37.0` + `platforms;android-36` + `build-tools;36.0.0`，缺组件时 AGP 报 `SDK directory is not writable`（报错文案有误导性，真实原因是组件没装）——组件烧进镜像，不要依赖 AGP 构建期自动安装
5. **gen 目录位置**：Tauri v2 的 android 工程在 `src-tauri/gen/android`，不是项目根 `gen/android`；wrapper 换源等后处理必须指向正确路径
6. **双容器抢锁**：后台构建任务没收到退出通知时容易误判已失败，残留容器会持有 gen 目录文件锁，新构建卡在 `waiting for file lock on Android`——`docker ps -a` 查完再 `docker rm -f`
7. **wrapper URL hash**：gradle wrapper 按 URL 哈希缓存发行版，换镜像源后 hash 目录变化属正常，旧的部分下载可无视

## 文件说明

| 文件 | 作用 |
|---|---|
| `Dockerfile` | 工具链定义；注释标明了每个国内网络适配点 |
| `build-apk.sh` | 一键编译：init（首次）→ wrapper 换源 → 编译，默认出免签 debug APK |
| `demo-app/` | `npm create tauri-app` 生成的最小验证样本（源码入库，`target/`、`gen/` 已忽略），可随时删除 |

## 更新工具链版本

- Rust/tauri-cli：改 Dockerfile 对应行后重新 `docker build`（rsproxy 缓存层会加速）
- SDK 组件：改「AGP 实际要求」那一行；建议先用 `docker run --rm tauri-android-builder sdkmanager --list | grep <关键词>` 确认包 ID
- Gradle 版本：模板升级后 wrapper 会自动要新版本，腾讯镜像路径是版本无关的，无需改动
