# ============================================================
# Tauri 2 Android 构建环境
# 内置: JDK 17 + Android SDK/NDK + Rust(android targets) + Node 22 + tauri-cli
# 理念: 工具链一次烧进镜像; 编译时只挂载项目目录, 缓存走命名卷持久化
# 构建: docker build -t tauri-android-builder --build-arg UID=$(id -u) .
# ============================================================
FROM ubuntu:24.04

ARG UID=1000

ENV DEBIAN_FRONTEND=noninteractive \
    ANDROID_HOME=/opt/android-sdk \
    RUSTUP_HOME=/usr/local/rustup \
    CARGO_HOME=/usr/local/cargo
ENV PATH=/usr/local/cargo/bin:/opt/android-sdk/cmdline-tools/latest/bin:/opt/android-sdk/platform-tools:${PATH}

# ---------- 基础工具 + JDK 17 + Node 22 ----------
RUN apt-get update && apt-get install -y --no-install-recommends \
        openjdk-17-jdk-headless curl ca-certificates unzip git \
    && curl -fsSL https://deb.nodesource.com/setup_22.x | bash - \
    && apt-get install -y --no-install-recommends nodejs \
    && rm -rf /var/lib/apt/lists/*

ENV JAVA_HOME=/usr/lib/jvm/java-17-openjdk-amd64

# ---------- Android SDK 命令行工具 + 平台 + NDK ----------
# license 先全部接受, 避免 gradle 构建中途卡询问
RUN curl -fsSL -o /tmp/clt.zip \
        https://dl.google.com/android/repository/commandlinetools-linux-11076708_latest.zip \
    && mkdir -p "$ANDROID_HOME/cmdline-tools" \
    && unzip -q /tmp/clt.zip -d "$ANDROID_HOME/cmdline-tools" \
    && mv "$ANDROID_HOME/cmdline-tools/cmdline-tools" "$ANDROID_HOME/cmdline-tools/latest" \
    && rm /tmp/clt.zip \
    && yes | sdkmanager --licenses >/dev/null \
    && sdkmanager --install \
        "platform-tools" "platforms;android-34" "build-tools;34.0.0" "ndk;26.3.11579264"

ENV NDK_HOME=/opt/android-sdk/ndk/26.3.11579264

# ---------- 宿主编译工具链 ----------
# build.rs / tauri-cli 需要宿主 gcc; 特意放在 SDK 层之后单独一层, 保住上面几层的构建缓存
RUN apt-get update && apt-get install -y --no-install-recommends \
        build-essential pkg-config libssl-dev \
    && rm -rf /var/lib/apt/lists/*

# ---------- Rust + 4 个 Android target + Tauri CLI ----------
# 国内网络优化: rustup / crates.io 走字节 rsproxy 镜像源 (海外网络可删掉两行 ENV 和 config.toml)
ENV RUSTUP_DIST_SERVER=https://rsproxy.cn \
    RUSTUP_UPDATE_ROOT=https://rsproxy.cn/rustup
RUN curl -fsSL https://rsproxy.cn/rustup-init.sh | sh -s -- -y --profile minimal --default-toolchain stable \
    && rustup target add aarch64-linux-android armv7-linux-androideabi \
                          i686-linux-android x86_64-linux-android \
    && printf '[source.crates-io]\nreplace-with = "rsproxy-sparse"\n[source.rsproxy-sparse]\nregistry = "sparse+https://rsproxy.cn/index/"\n' \
        > /usr/local/cargo/config.toml \
    && cargo install tauri-cli --version "^2" --locked

# ---------- AGP 实际要求的 SDK 组件 (2026 模板: platform 37 + build-tools 36) ----------
# 追加在 tauri-cli 层之后, 复用前面全部缓存; 日后整理镜像时可合并回上面的 sdkmanager 行
RUN sdkmanager --install "platforms;android-37.0" "platforms;android-36" "build-tools;36.0.0"

# ---------- 运行用户 ----------
# uid 与宿主机对齐: 挂载目录里产生的文件归属宿主用户, 不会变成 root 所有
# (ubuntu:24.04 基础镜像自带 uid 1000 的 ubuntu 用户, 先删掉避免冲突)
RUN userdel -r ubuntu 2>/dev/null || true \
    && useradd -m -u "${UID}" -s /bin/bash builder
USER builder
ENV HOME=/home/builder \
    CARGO_HOME=/home/builder/.cargo \
    NPM_CONFIG_REGISTRY=https://registry.npmmirror.com

# 运行时 cargo 也走镜像源; 缓存目录必须预创建——命名卷首次挂载会按镜像内目录的归属(builder)播种,
# 否则 Docker 运行时生成的挂载点是 root 属主, gradle/npm 会因无法写入而报错
RUN mkdir -p /home/builder/.cargo /home/builder/.gradle /home/builder/.npm \
    && cp /usr/local/cargo/config.toml /home/builder/.cargo/config.toml

WORKDIR /project
CMD ["bash"]
