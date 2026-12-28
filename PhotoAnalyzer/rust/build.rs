// 让 cargo 知道「前端资源变了要重编本 crate」。
//
// 前端产物是**编译期内嵌**进二进制的（rust-embed 的 `#[folder]`）。
// 但 rust-embed 自己没有 build.rs，也就不会发出 `cargo:rerun-if-changed` ——
// 于是只改前端时，cargo 认为这个库是最新的、跳过重编，
// 打出来的 exe 里还带着**旧界面**。
//
// 这个坑很隐蔽：改完前端跑一遍打包，程序跑起来却还是老样子，
// 很容易误判成「改动没生效」或者「缓存问题」。
//
// 目录形式的 `rerun-if-changed` 会被 cargo 递归扫描（文件增删改都能发现）。

use std::path::Path;

fn main() {
    let dist = Path::new("../web/frontend/dist");
    if dist.is_dir() {
        println!("cargo:rerun-if-changed={}", dist.display());
    }
    // 目录已经在了，但内容可能是空的（前端还没构建过）——
    // 再盯住 index.html，确保它出现时能触发一次重编。
    let index = dist.join("index.html");
    if index.exists() {
        println!("cargo:rerun-if-changed={}", index.display());
    }
}
