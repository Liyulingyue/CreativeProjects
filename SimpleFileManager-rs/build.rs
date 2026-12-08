fn main() {
    // `rust-embed` needs frontend/dist at compile time. A fresh clone may
    // not have built the frontend yet, so leave a placeholder that explains
    // what to do instead of failing the build with a missing-folder error.
    let dist = std::path::Path::new("frontend/dist");
    if !dist.join("index.html").exists() {
        std::fs::create_dir_all(dist).expect("create frontend/dist");
        std::fs::write(
            dist.join("index.html"),
            "<!doctype html><meta charset=\"utf-8\"><title>SimpleFileManager-rs</title>\
             <body style=\"font-family:system-ui;padding:2rem\">\
             <h1>SimpleFileManager-rs</h1>\
             <p>前端还没有构建。运行 <code>cd frontend &amp;&amp; npm ci &amp;&amp; npm run build</code>，然后重新编译 Rust。</p>",
        )
        .expect("write placeholder index.html");
    }
    println!("cargo:rerun-if-changed=frontend/dist");
}
