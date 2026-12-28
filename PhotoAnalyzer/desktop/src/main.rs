//! Tauri 桌面壳。
//!
//! 这是一个「一个文件两种用法」的入口：
//! - 双击运行 → 图形界面（自动释放自建的控制台，不留黑窗）
//! - 命令行带子命令 → 走 `photo_analyzer::cli`，输出可见、Ctrl+C 可停
//!
//! 注意：本 crate 没有加 `windows_subsystem = "windows"`。
//! GUI subsystem 会让进程收不到控制台控制事件（Ctrl+C 无效），
//! 那样 `--serve` 起的服务就停不掉了。改用 console subsystem +
//! GUI 模式下主动 `FreeConsole()`，两个诉求同时满足。

use base64::Engine;
use photo_analyzer::cli::{self, Cli, Command};
use photo_analyzer::console::{self, Terminal};
use std::sync::Mutex;
use tauri::Manager;

mod web_mode;

struct ApiBaseState(Mutex<String>);
pub struct InProcessApiState(pub Mutex<Option<photo_analyzer::InProcessApi>>);

#[tauri::command]
fn get_api_base(state: tauri::State<ApiBaseState>) -> Result<String, String> {
    state
        .0
        .lock()
        .map(|api_base| api_base.clone())
        .map_err(|_| "读取 API 基址失败".to_string())
}

#[tauri::command]
fn api_request(
    state: tauri::State<InProcessApiState>,
    method: String,
    path: String,
    query: Option<String>,
    body: Option<String>,
) -> Result<(u16, String, Option<String>), String> {
    let guard = state
        .0
        .lock()
        .map_err(|_| "读取 API 运行态失败".to_string())?;
    let api = guard
        .as_ref()
        .ok_or_else(|| "当前运行模式不支持 in-process 请求".to_string())?;

    let uri = match query {
        Some(q) if !q.is_empty() => format!("{}?{}", path, q),
        _ => path,
    };
    let (status, bytes, content_type) = api.request(
        &method,
        &uri,
        body.map(|s| s.into_bytes()),
        Some("application/json"),
    )?;
    let body_text = String::from_utf8(bytes).unwrap_or_default();

    Ok((status, body_text, content_type))
}

#[tauri::command]
fn get_thumbnail_data_url(
    state: tauri::State<InProcessApiState>,
    path: String,
    full: bool,
    size: Option<u32>,
) -> Result<String, String> {
    let guard = state
        .0
        .lock()
        .map_err(|_| "读取 API 运行态失败".to_string())?;
    let api = guard
        .as_ref()
        .ok_or_else(|| "当前运行模式不支持 in-process 缩略图".to_string())?;

    let mut query = format!("path={}", encode_uri_component(&path));
    if full {
        query.push_str("&full=1");
    }
    if let Some(size) = size {
        query.push_str(&format!("&size={size}"));
    }
    let (status, bytes, content_type) = api.request(
        "GET",
        &format!("/api/thumbnails?{}", query),
        None,
        None,
    )?;
    // 204 = 还没生成过（前端会先显示占位符，等批量任务跑完再刷新）。
    // 别把它当成正常响应 —— 空 body 会变成一个坏掉的 data URL，
    // 界面上表现为「图片裂了」而不是干净的占位符。
    if status == 204 {
        return Err("缩略图尚未生成".to_string());
    }
    if !(200..300).contains(&status) {
        return Err(format!("读取缩略图失败: HTTP {status}"));
    }

    let mime = content_type.unwrap_or_else(|| "image/jpeg".to_string());
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(format!("data:{};base64,{}", mime, data))
}

fn env_truthy(name: &str) -> bool {
    std::env::var(name)
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
        .unwrap_or(false)
}

fn encode_uri_component(input: &str) -> String {
    let mut result = String::new();
    for c in input.chars() {
        match c {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '_' | '.' | '~' => result.push(c),
            _ => {
                for byte in c.to_string().as_bytes() {
                    result.push_str(&format!("%{:02X}", byte));
                }
            }
        }
    }
    result
}

/// 把命令行传入的路径登记到目录列表，GUI 打开后就能看到它。
///
/// 资源管理器的「打开方式」会这样调用：
/// `photoanalyzer.exe "D:\photos\a.jpg"`
/// 这时不该报错，而应该把照片所在目录加进去。
fn register_initial_path(path: &std::path::Path) {
    // 文件 -> 取它所在的目录；目录 -> 用它自己
    let dir = if path.is_dir() {
        path.to_path_buf()
    } else {
        match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => return,
        }
    };

    let absolute = photo_analyzer::analysis::canonical_path(&dir.to_string_lossy());
    let state = photo_analyzer::services::AppState::new();
    state.add_dir(&absolute, None);
}

fn main() {
    let cli = Cli::parse();
    let terminal = console::detect();

    // 是不是 GUI 形态？CLI 子命令一律走 CLI 形态。
    let is_gui = matches!(&cli.command, Some(Command::Gui) | None);

    if is_gui {
        // 初始路径：命令行参数优先，后台进程则从环境变量继承。
        let initial_path = cli
            .path
            .as_ref()
            .map(|p| p.to_string_lossy().to_string())
            .or_else(console::initial_path);

        // 资源管理器「打开方式」传进来的路径：登记成目录，GUI 打开后就能看到。
        if let Some(path) = &initial_path {
            register_initial_path(std::path::Path::new(path));
        }

        match terminal {
            Terminal::Interactive => {
                // 用户在 cmd / PowerShell 里敲的命令启动 GUI。
                // 改成后台拉起 GUI，终端立刻返回提示符，
                // 否则终端会被 GUI 进程一直占住。
                if !console::is_detached_gui()
                    && console::spawn_detached_gui(initial_path.as_deref())
                {
                    return;
                }
                // 拉起失败就退回前台跑，至少 GUI 能用。
                run_gui();
            }
            Terminal::Owned | Terminal::None => {
                // 双击运行：自己新建的控制台，释放掉，GUI 启动不留黑窗。
                // 继承自用户终端的控制台绝不能释放 —— 那会把用户的窗口关掉。
                if terminal == Terminal::Owned {
                    console::release();
                }
                run_gui();
            }
        }
        return;
    }

    // CLI 形态。
    // 注意：这里不建 tokio 运行时 —— analyze/dedup 用的是阻塞式 HTTP 客户端，
    // 在 async 运行时里跑会累积线程并让进程 100% CPU 空转。
    // serve 子命令自己会在内部建运行时。
    match terminal {
        Terminal::Interactive => {
            // 有交互式终端：前台运行，输出可见，Ctrl+C 有效。
            if let Err(error) = cli::run(cli) {
                eprintln!("[photo_analyzer] {}", error);
                std::process::exit(1);
            }
        }
        Terminal::Owned | Terminal::None => {
            // 没有交互式终端：释放控制台避免留黑窗，输出转日志文件。
            if terminal == Terminal::Owned {
                console::release();
            }
            if let Err(error) = cli::run(cli) {
                // 这时 stdout 可能已不可见，把错误也写进日志
                let mut out = photo_analyzer::console::Output::detect();
                out.write_line(&format!("[photo_analyzer] {}", error));
                std::process::exit(1);
            }
        }
    }
}

fn run_gui() {
    tauri::Builder::default()
        .manage(ApiBaseState(Mutex::new("inproc".to_string())))
        .manage(InProcessApiState(Mutex::new(None)))
        .manage(web_mode::WebServer::new())
        .invoke_handler(tauri::generate_handler![
            get_api_base,
            api_request,
            get_thumbnail_data_url,
            web_mode::get_web_server_info,
            web_mode::set_web_mode
        ])
        .setup(|app| {
            if env_truthy("PHOTO_ANALYZER_EXPOSE_HTTP") {
                let ready = photo_analyzer::spawn_server(None, false);

                match ready.recv_timeout(std::time::Duration::from_secs(10)) {
                    Ok(Ok(port)) => {
                        let state = app.state::<ApiBaseState>();
                        let lock_result = state.0.lock();
                        match lock_result {
                            Ok(mut guard) => {
                                *guard = format!("http://127.0.0.1:{port}/api");
                                Ok(())
                            }
                            Err(_) => Err(std::io::Error::other("写入 API 基址失败").into()),
                        }
                    }
                    Ok(Err(message)) => Err(std::io::Error::other(message).into()),
                    Err(_) => Err(std::io::Error::other("后端启动超时").into()),
                }
            } else {
                let inprocess_state = app.state::<InProcessApiState>();
                let mut guard = inprocess_state
                    .0
                    .lock()
                    .map_err(|_| std::io::Error::other("初始化 in-process 状态失败"))?;
                *guard = Some(
                    photo_analyzer::InProcessApi::new()
                        .map_err(std::io::Error::other)?,
                );
                Ok(())
            }
        })
        .build(tauri::generate_context!())
        .expect("Tauri app build failed")
        .run(|_, _| {});
}
