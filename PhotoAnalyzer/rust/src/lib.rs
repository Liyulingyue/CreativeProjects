// 注意：这里不要加 `windows_subsystem = "windows"`。
// 那是给最终可执行文件用的 PE 标记，写在 lib crate 上不生效；
// 真正的标记写在 `main.rs`（二进制 crate）里。
//
// 本 crate 产出的可执行文件必须是 console subsystem，
// 否则进程收不到控制台控制事件，Ctrl+C 停不掉正在跑的服务。

pub use clap::Parser;
// 把 axum 再导出一次 —— 桌面壳要挂 HTTP 服务（Web 模式），
// 用同一个 axum 版本才不会类型对不上。
pub use axum;

pub mod analysis;
pub mod cli;
pub mod console;
pub mod dedup;
pub mod handlers;
pub mod models;
pub mod paths;
pub mod services;
pub mod web;

use axum::{
    body::{to_bytes, Body},
    http::Request,
    routing::{delete, get, post},
    Router,
};

use std::net::SocketAddr;
use std::sync::Arc;
use tower::ServiceExt;
use tower_http::cors::CorsLayer;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[cfg(feature = "embed-frontend")]
use axum::{
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
#[cfg(feature = "embed-frontend")]
use rust_embed::RustEmbed;

use services::AppState;

/// 是否自动打开浏览器。CLI 的 `serve` 子命令也复用这个判断。
pub fn should_open_browser() -> bool {
    std::env::var("PHOTO_ANALYZER_OPEN_BROWSER")
        .map(|v| {
            let v = v.trim().to_ascii_lowercase();
            matches!(v.as_str(), "1" | "true" | "yes" | "on")
        })
        .unwrap_or(true)
}

#[cfg(feature = "embed-frontend")]
#[derive(RustEmbed)]
#[folder = "../web/frontend/dist/"]
struct FrontendAssets;

async fn health() -> &'static str {
    "OK"
}

#[cfg(feature = "embed-frontend")]
fn embedded_asset_response(path: &str) -> Response {
    match FrontendAssets::get(path) {
        Some(asset) => {
            let content_type = mime_guess::from_path(path)
                .first_or_octet_stream()
                .to_string();
            let mut resp = asset.data.into_owned().into_response();
            if let Ok(v) = HeaderValue::from_str(&content_type) {
                resp.headers_mut().insert(header::CONTENT_TYPE, v);
            }
            resp
        }
        None => (StatusCode::NOT_FOUND, "Not Found").into_response(),
    }
}

#[cfg(feature = "embed-frontend")]
async fn serve_index() -> impl IntoResponse {
    embedded_asset_response("index.html")
}

#[cfg(not(feature = "embed-frontend"))]
async fn serve_index() -> &'static str {
    "Photo Analyzer API Server - Frontend not embedded. Build the frontend first or run with --features embed-frontend"
}

#[cfg(feature = "embed-frontend")]
async fn serve_embedded_asset(axum::extract::Path(path): axum::extract::Path<String>) -> impl IntoResponse {
    let req_path = path.trim_start_matches('/');
    let file_path = if req_path.is_empty() { "index.html" } else { req_path };

    if FrontendAssets::get(file_path).is_some() {
        return embedded_asset_response(file_path);
    }

    // `/api/` 下面没有的接口 → 404 JSON。
    // 别返回 index.html —— 前端会拿 HTML 当 JSON 解析，报一个莫名其妙的错。
    if file_path.starts_with("api/") {
        return (
            StatusCode::NOT_FOUND,
            axum::Json(serde_json::json!({ "detail": "Not Found" })),
        )
            .into_response();
    }

    // SPA 回退：前端路由（/explorer 之类）都交给 index.html。
    if !file_path.contains('.') {
        return embedded_asset_response("index.html");
    }

    (StatusCode::NOT_FOUND, "Not Found").into_response()
}

pub fn build_app() -> Router {
    build_app_with(Arc::new(AppState::new()), web::shared_state(None, 8001))
}

/// 组装路由，**状态可共享**。
///
/// 桌面端的 in-process API 与对外的 HTTP 服务必须共用同一个 `AppState` ——
/// 否则两边各读一份 `dirs.json` / `settings.json`，内存里对不上
/// （界面上删了一个目录，网页那边还显示着）。
///
/// `web` 也是共享的：桌面端在运行期开/关 Web 模式时，要能改端口和令牌。
pub fn build_app_with(state: Arc<AppState>, web: web::SharedWebState) -> Router {
    let _ = tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new(
            std::env::var("RUST_LOG").unwrap_or_else(|_| "info".into()),
        ))
        .with(tracing_subscriber::fmt::layer())
        .try_init();

    let cors = CorsLayer::new()
        .allow_origin(tower_http::cors::Any)
        .allow_methods(tower_http::cors::Any)
        .allow_headers(tower_http::cors::Any);

    // 鉴权中间件：只拦 `/api/*`。
    //
    // 静态资源（页面、脚本、样式）**不能**拦 —— 拦了的话局域网设备连页面都
    // 打不开，前端就没机会把「需要令牌」的提示显示出来。
    //
    // 中间件用闭包捕获 WebState（而不是 axum 的 State 提取器）：
    // 后者要求状态类型与路由的 `Arc<AppState>` 一致，对不上。
    let guard_web = web.clone();
    let guard = axum::middleware::from_fn(move |req: Request<Body>, next: axum::middleware::Next| {
        let web = guard_web.clone();
        async move { web::guard(req, next, web).await }
    });
    let web_info_state = web.clone();
    let web_info_handler = get(move |req: Request<Body>| {
        let web = web_info_state.clone();
        async move { web::web_info(web, req).await }
    });

    let api = Router::new()
        .route("/api/dirs", get(handlers::list_dirs))
        .route("/api/dirs", post(handlers::add_dir))
        .route("/api/dirs/:id", delete(handlers::remove_dir))
        .route("/api/files", get(handlers::browse_files))
        .route("/api/files", delete(handlers::delete_file))
        .route("/api/files/siblings", get(handlers::get_siblings))
        .route("/api/files/orphaned-raws", get(handlers::get_orphaned_raws))
        .route("/api/files/orphaned-raws", delete(handlers::delete_orphaned_raws))
        .route("/api/fs/browse", get(handlers::browse_fs))
        .route("/api/fs/suggest", get(handlers::suggest_path))
        .route("/api/thumbnails", get(handlers::get_thumbnail))
        .route("/api/thumbnails/batch", post(handlers::start_thumbnail_batch))
        .route("/api/thumbnails/batch/:job_id", get(handlers::get_thumbnail_job))
        .route("/api/thumbnails/batch/:job_id/cancel", post(handlers::cancel_thumbnail_job))
        .route("/api/analysis", post(handlers::start_analysis))
        .route("/api/analysis/folder", post(handlers::start_folder_analysis))
        .route("/api/analysis/:job_id", get(handlers::get_analysis_job))
        .route("/api/analysis/:job_id/cancel", post(handlers::cancel_analysis_job))
        .route("/api/results", get(handlers::list_results))
        .route("/api/results/*file_path", get(handlers::get_result))
        .route("/api/dedup", post(handlers::start_dedup))
        .route("/api/dedup/:job_id", get(handlers::get_dedup_job))
        .route("/api/dedup/:job_id/resolve", post(handlers::resolve_dedup))
        .route("/api/dedup/by-dir/:dir_id", get(handlers::get_dedup_by_dir))
        .route("/api/dedup/cache/stats", get(handlers::get_cache_stats_with_state))
        .route("/api/dedup/cache/entries", get(handlers::get_cache_entries))
        .route("/api/dedup/cache/clear", post(handlers::clear_cache))
        .route("/api/dedup/cache/entries/:cache_key", delete(handlers::delete_cache_entry))
        .route("/api/dedup/cache/export-to-folder", post(handlers::export_cache_to_folder))
        .route("/api/dedup/cache/import-from-folder", post(handlers::import_cache_from_folder))
        .route("/api/similarity/index", post(handlers::start_similarity_index))
        .route("/api/similarity/index/:job_id", get(handlers::get_similarity_job))
        .route("/api/similarity/search", post(handlers::search_similar))
        .route("/api/similarity/models/download", post(handlers::download_model))
        .route("/api/similarity/models/download/:job_id", get(handlers::get_model_job))
        .route("/api/settings", get(handlers::get_settings))
        .route("/api/settings", axum::routing::put(handlers::update_settings))
        .route("/api/stats", get(handlers::get_stats))
        // Web 模式信息。放在 `/api` 下是因为前端的 API 基址本来就是 `/api`，
        // 桌面端的进程内调用也是拼成 `/api/...` —— 两边路径一致。
        .route("/api/__web", web_info_handler);

    let app = Router::new()
        .route("/health", get(health))
        .route("/", get(serve_index))
        .merge(api.layer(guard));

    #[cfg(feature = "embed-frontend")]
    let app = app.route("/*path", get(serve_embedded_asset));

    app.layer(cors).with_state(state)
}

/// 启动 HTTP 服务。
///
/// `token` 为 `None` 表示不鉴权（局域网完全信任）；
/// 为 `Some(...)` 时，**非回环**请求必须带令牌（回环豁免）。
pub async fn run_server(
    host: &str,
    port: u16,
    open_browser: bool,
    token: Option<String>,
) -> Result<(), String> {
    let addr: SocketAddr = format!("{}:{}", host, port)
        .parse()
        .map_err(|e| format!("无效地址 {host}:{port}: {e}"))?;
    tracing::info!("Starting PhotoAnalyzer server on http://{}:{}", host, port);

    // 先绑定端口，成功之后再开浏览器。
    // 反过来的话，端口被占用时浏览器照样会打开一个连不上的页面。
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| format!("绑定端口失败: {e}"))?;

    let actual_port = listener
        .local_addr()
        .map(|a| a.port())
        .unwrap_or(port);

    let app = build_app_with(
        Arc::new(AppState::new()),
        web::shared_state(token.clone(), actual_port),
    );

    print_access_info(host, actual_port, token.as_deref());

    if open_browser {
        let url = format!("http://localhost:{}", actual_port);
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            let _ = webbrowser::open(&url);
        });
    }

    // `into_make_service_with_connect_info` 才会把对端地址塞进扩展，
    // 鉴权中间件靠它判断「是不是回环」。
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    .map_err(|e| format!("服务运行失败: {e}"))
}

/// 打印访问方式。
///
/// 局域网设备要用令牌打开（令牌在 `#` 片段里，浏览器不会把它发给服务器）。
fn print_access_info(host: &str, port: u16, token: Option<&str>) {
    let mut out = console::Output::detect();
    out.write_line("");
    out.write_line("  PhotoAnalyzer 已启动");
    out.write_line(&format!("    本机:    {}", web::local_url(port)));

    let lan = web::lan_urls(port, token);
    if lan.is_empty() {
        out.write_line("    局域网:  （本机没有检测到局域网地址）");
    } else {
        for url in &lan {
            out.write_line(&format!("    局域网:  {url}"));
        }
    }

    match token {
        Some(t) => out.write_line(&format!("    访问令牌: {t}（局域网设备访问时需要）")),
        None => out.write_line("    访问令牌: 未启用（局域网内任何设备都能访问）"),
    }

    if host != "0.0.0.0" && host != "127.0.0.1" && host != "::" && host != "::1" {
        out.write_line(&format!("    注意: 只监听 {host}，其它设备可能连不上"));
    }
    out.write_line("");
}

pub async fn run_server_from_env() -> Result<(), String> {
    let port: u16 = std::env::var("PORT")
        .unwrap_or_else(|_| "8001".to_string())
        .parse()
        .map_err(|_| "PORT must be a valid port".to_string())?;

    let host = std::env::var("HOST").unwrap_or_else(|_| "0.0.0.0".to_string());

    // 令牌可以用环境变量指定（不想每次都自动生成时用）。
    // `PHOTO_ANALYZER_NO_TOKEN=1` 则完全关闭鉴权。
    let token = resolve_token();

    run_server(&host, port, should_open_browser(), token).await
}

/// 解析访问令牌。
///
/// - `PHOTO_ANALYZER_NO_TOKEN=1` → 关闭鉴权
/// - `PHOTO_ANALYZER_TOKEN=xxx` → 用指定的
/// - 都没有 → 自动生成一个
pub fn resolve_token() -> Option<String> {
    if env_truthy("PHOTO_ANALYZER_NO_TOKEN") {
        None
    } else {
        Some(
            std::env::var("PHOTO_ANALYZER_TOKEN")
                .ok()
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(web::random_token),
        )
    }
}

/// 环境变量里的开关值是否为真。
fn env_truthy(name: &str) -> bool {
    std::env::var(name)
        .map(|v| {
            let v = v.trim().to_ascii_lowercase();
            matches!(v.as_str(), "1" | "true" | "yes" | "on")
        })
        .unwrap_or(false)
}

pub struct InProcessApi {
    runtime: tokio::runtime::Runtime,
    app: Router,
    web: web::SharedWebState,
}

impl InProcessApi {
    pub fn new() -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("创建运行时失败: {e}"))?;

        // Web 状态是共享的 —— 桌面端开 Web 模式时要往里写端口和令牌。
        let web = web::shared_state(None, 0);
        let app = build_app_with(Arc::new(AppState::new()), web.clone());
        Ok(Self { runtime, app, web })
    }

    /// 路由的克隆 —— 桌面端要把它挂到 HTTP 服务上开「Web 模式」。
    ///
    /// `Router: Clone` 克隆的是服务栈，`AppState` 藏在 `Arc` 里，
    /// 所以克隆出来的和 in-process 用的是**同一份状态**。
    pub fn router(&self) -> Router {
        self.app.clone()
    }

    /// 共享的 Web 状态（端口 / 令牌）。
    pub fn web_state(&self) -> web::SharedWebState {
        self.web.clone()
    }

    pub fn request(
        &self,
        method: &str,
        uri: &str,
        body: Option<Vec<u8>>,
        content_type: Option<&str>,
    ) -> Result<(u16, Vec<u8>, Option<String>), String> {
        self.runtime.block_on(async {
            let mut req_builder = Request::builder().method(method).uri(uri);
            if let Some(ct) = content_type {
                req_builder = req_builder.header("content-type", ct);
            }
            // 进程内调用没有真实的 socket —— 手动塞一个回环地址进去，
            // 让鉴权中间件把它当本机请求放行（桌面窗口调的是自己的后端）。
            req_builder = req_builder.extension(axum::extract::ConnectInfo(
                SocketAddr::from(([127, 0, 0, 1], 0)),
            ));
            let req = req_builder
                .body(Body::from(body.unwrap_or_default()))
                .map_err(|e| format!("构造请求失败: {e}"))?;

            let response = self
                .app
                .clone()
                .oneshot(req)
                .await
                .map_err(|e| format!("处理请求失败: {e}"))?;

            let status = response.status().as_u16();
            let content_type = response
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .map(|v| v.to_string());
            let bytes = to_bytes(response.into_body(), usize::MAX)
                .await
                .map_err(|e| format!("读取响应失败: {e}"))?;

            Ok((status, bytes.to_vec(), content_type))
        })
    }
}

pub fn spawn_server(preferred_port: Option<u16>, open_browser: bool) -> std::sync::mpsc::Receiver<Result<u16, String>> {
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();

    std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(error) => {
                let _ = ready_tx.send(Err(format!("创建运行时失败: {error}")));
                return;
            }
        };

        runtime.block_on(async move {
            let bind_target = match preferred_port {
                Some(port) => format!("127.0.0.1:{port}"),
                None => "127.0.0.1:0".to_string(),
            };
            let listener = match tokio::net::TcpListener::bind(&bind_target).await {
                Ok(listener) => listener,
                Err(error) => {
                    let _ = ready_tx.send(Err(format!("绑定端口失败: {error}")));
                    return;
                }
            };
            let port = match listener.local_addr() {
                Ok(addr) => addr.port(),
                Err(error) => {
                    let _ = ready_tx.send(Err(format!("获取监听端口失败: {error}")));
                    return;
                }
            };
            tracing::info!("Starting PhotoAnalyzer server on http://127.0.0.1:{}", port);

            // 这个模式只监听回环（桌面端自己用），所以不需要令牌。
            let app = build_app_with(
                Arc::new(AppState::new()),
                web::shared_state(None, port),
            );

            if open_browser {
                let url = format!("http://127.0.0.1:{}", port);
                tokio::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                    let _ = webbrowser::open(&url);
                });
            }

            let _ = ready_tx.send(Ok(port));

            if let Err(error) = axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            {
                eprintln!("[photo_analyzer] server error: {error}");
            }
        });
    });

    ready_rx
}
#[cfg(test)]
mod tests {
    use super::*;
    use tower::ServiceExt;

    /// 路由表不能被 SPA 的 catch-all 吞掉。
    ///
    /// `/api/*` 下的路由必须真的能匹配到 —— 之前出过「后端路由写对了、
    /// 但请求全落到 `/*path` 上」的诡异现象，回归测试盯着这个。
    #[tokio::test]
    async fn api_routes_are_not_shadowed_by_the_spa_catch_all() {
        let app = build_app();

        for path in ["/api/dirs", "/api/stats", "/api/settings", "/api/__web"] {
            let req = Request::builder().uri(path).body(Body::empty()).unwrap();
            let resp = app.clone().oneshot(req).await.unwrap();
            let ct = resp
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            assert!(
                ct.starts_with("application/json"),
                "{path} 应该命中 API 路由（返回 JSON），实际拿到 {ct}"
            );
        }
    }
}
