fn main() {
    tauri_build::build();

    // 防呆：release 构建如果 tauri 判定为 dev 模式，窗口会去加载 devUrl
    // （tauri.conf.json 里的 http://localhost:5173，开发服务器地址），
    // 而不是内嵌的前端资源 —— 编出来的二进制双击只会得到
    // ERR_CONNECTION_REFUSED。这种情况没有任何编译错误，很容易被当成
    // 「已经打好了」，所以在这里直接报错中断。
    //
    // 用 `tauri_build::is_dev()` 而不是检查 CARGO_FEATURE_*：
    // 它读的是 tauri crate 自己 build.rs 输出的 DEP_TAURI_DEV，
    // 也就是运行时真正生效的那个判定。`npm run tauri:build` 会正确关掉它。
    let profile = std::env::var("PROFILE").unwrap_or_default();
    if profile == "release" && tauri_build::is_dev() {
        panic!(
            "\n\n\
             ============================================================\n\
             发布构建必须启用 custom-protocol feature\n\
             ============================================================\n\
             否则 tauri 会加载 devUrl 而不是内嵌前端，双击运行只会\n\
             得到 ERR_CONNECTION_REFUSED（连接被拒）。\n\n\
             正确做法：\n\
               npm run tauri:build\n\
             或者：\n\
               cargo build --release --features custom-protocol\n\
             ============================================================\n\n"
        );
    }
}
