// 桌面端的「Web 模式」开关。
//
// 打开后，这个 exe 会在本机起一个 HTTP 服务，把整个应用（页面 + API）
// 暴露出去 —— 手机、平板、别的电脑都能用浏览器访问。
//
// 关键点：
// - **共用同一份状态**：HTTP 服务挂的是 in-process API 的那份 Router 克隆，
//   `AppState` 在 `Arc` 里，所以界面里删掉的目录，网页那边立刻就看不到。
// - **令牌**：局域网设备必须带令牌（URL 的 `#token=xxx` 片段），
//   令牌只有本机读得到（`GET /api/__web` 会检查来源 IP）。
// - **同源**：页面和 API 都在同一个服务上，所以浏览器那套限制
//   （CORS / 混合内容）全都不适用。

use std::net::SocketAddr;
use std::sync::Mutex;

use photo_analyzer::web::{self, SharedWebState, WebInfo};
use tauri::{Manager, State};
use tokio::net::TcpListener;

use crate::InProcessApiState;

/// 正在跑的 Web 服务。
pub struct WebServer {
    /// 服务任务句柄 —— 关掉时 abort 它。
    handle: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// 当前对外的信息（端口 / 令牌 / 局域网地址）
    info: Mutex<Option<WebInfo>>,
    /// 共享的 Web 状态（鉴权中间件读它）
    state: Mutex<Option<SharedWebState>>,
}

impl WebServer {
    pub fn new() -> Self {
        Self {
            handle: Mutex::new(None),
            info: Mutex::new(None),
            state: Mutex::new(None),
        }
    }

    fn is_running(&self) -> bool {
        self.handle
            .lock()
            .map(|h| h.is_some())
            .unwrap_or(false)
    }
}

/// 取当前 Web 服务的信息（没开就返回 null）。
#[tauri::command]
pub fn get_web_server_info(server: State<'_, WebServer>) -> Option<WebInfo> {
    server.info.lock().ok().and_then(|g| g.clone())
}

/// 开启 / 关闭 Web 模式。
///
/// `port` = 0 表示随机端口（省得跟别的服务撞）。
#[tauri::command]
pub async fn set_web_mode(
    app: tauri::AppHandle,
    server: State<'_, WebServer>,
    enabled: bool,
    port: u16,
    lan: bool,
) -> Result<Option<WebInfo>, String> {
    if !enabled {
        stop(&server)?;
        return Ok(None);
    }

    // 已经在跑了就只报当前状态（重复点开关不会起两个服务）
    if server.is_running() {
        return Ok(server.info.lock().ok().and_then(|g| g.clone()));
    }

    let api = {
        let state = app.state::<InProcessApiState>();
        let guard = state
            .0
            .lock()
            .map_err(|_| "读取 API 运行态失败".to_string())?;
        guard
            .as_ref()
            .ok_or_else(|| "当前运行模式不支持 Web 服务".to_string())?
            .router()
    };

    let web_state = {
        let state = app.state::<InProcessApiState>();
        let guard = state
            .0
            .lock()
            .map_err(|_| "读取 API 运行态失败".to_string())?;
        guard
            .as_ref()
            .ok_or_else(|| "当前运行模式不支持 Web 服务".to_string())?
            .web_state()
    };

    // 令牌：局域网设备需要它，本机不需要。
    let token = web::random_token();
    {
        let mut guard = web_state.write();
        guard.token = Some(token.clone());
        guard.port = 0; // 端口绑定完才知道，先清掉
    }

    // 绑定：局域网模式监听 0.0.0.0，只本机就监听 127.0.0.1。
    let host = if lan { "0.0.0.0" } else { "127.0.0.1" };
    let listener = TcpListener::bind(format!("{host}:{port}"))
        .await
        .map_err(|e| format!("绑定端口失败: {e}"))?;
    let actual_port = listener
        .local_addr()
        .map_err(|e| format!("获取监听端口失败: {e}"))?
        .port();

    {
        let mut guard = web_state.write();
        guard.port = actual_port;
    }

    let info = WebInfo {
        port: actual_port,
        requires_token: true,
        token: Some(token.clone()),
        lan_urls: web::lan_urls(actual_port, Some(&token)),
        local_url: web::local_url(actual_port),
    };

    let app_for_task = api.clone();
    let handle = tokio::spawn(async move {
        let service = app_for_task.into_make_service_with_connect_info::<SocketAddr>();
        if let Err(e) = photo_analyzer::axum::serve(listener, service).await {
            eprintln!("[photo_analyzer] web server error: {e}");
        }
    });

    {
        let mut guard = server.handle.lock().map_err(|_| "写入服务句柄失败".to_string())?;
        *guard = Some(handle);
    }
    {
        let mut guard = server.state.lock().map_err(|_| "写入服务状态失败".to_string())?;
        *guard = Some(web_state);
    }
    {
        let mut guard = server.info.lock().map_err(|_| "写入服务信息失败".to_string())?;
        *guard = Some(info.clone());
    }

    Ok(Some(info))
}

/// 停掉 Web 服务。
fn stop(server: &State<'_, WebServer>) -> Result<(), String> {
    if let Ok(mut guard) = server.handle.lock() {
        if let Some(handle) = guard.take() {
            handle.abort();
        }
    }
    if let Ok(mut guard) = server.state.lock() {
        if let Some(state) = guard.take() {
            let mut inner = state.write();
            inner.token = None;
            inner.port = 0;
        }
    }
    if let Ok(mut guard) = server.info.lock() {
        *guard = None;
    }
    Ok(())
}
