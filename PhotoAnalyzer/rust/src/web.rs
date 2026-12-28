//! Web 模式：让浏览器（不只是桌面窗口）也能用 PhotoAnalyzer。
//!
//! 思路抄自 `F:\PythonCodes\OCodeController`：
//! - **单二进制三件事**：`/api/*` 自有 API、`/` 托管前端、`/__web` 运行时信息。
//! - **桌面壳只是宿主**：它只负责开窗口，页面本体由前端负责。
//! - **同源**：页面和 API 同源，所以浏览器那套限制（CORS / 混合内容）都不适用。
//!
//! 但 PhotoAnalyzer 比 OCodeController 多一条命脉：它的 API 里**有删照片的接口**
//! （`DELETE /api/files`）。所以暴露到局域网时必须有人把关。
//!
//! ## 鉴权模型
//!
//! - **回环豁免**：`127.0.0.1` / `::1` 来的请求永远放行 —— 本机的浏览器、
//!   桌面窗口自己都不需要令牌。
//! - **非回环要令牌**：同一局域网里的其它设备（手机、平板）必须带令牌。
//!   令牌在启动时打印在终端上，局域网设备用 `http://<局域网IP>:<端口>/#token=xxx`
//!   打开 —— 网址里的 `#` 片段浏览器不会发到服务器，等于邀请码只出现在用户
//!   亲手点开的那个链接里。
//! - 令牌**只有本机读得到**：`GET /__web` 会检查来源 IP，非回环一律 403。
//!   这样「自己电脑上的桌面端能显示局域网地址和令牌，局域网设备拿不到」。

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use parking_lot::RwLock;

use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

/// 请求头名（也支持 `?token=` 查询参数 —— `<img src>` 没法带自定义头）。
pub const TOKEN_HEADER: &str = "x-photo-token";

/// Web 模式的运行时状态。
///
/// 放在 `RwLock` 里是因为桌面端要能在**运行期**开关 Web 模式 ——
/// 端口和令牌那时候才知道。
#[derive(Clone, Debug)]
pub struct WebState {
    /// 非回环请求要求的令牌。`None` = 不鉴权（显式 `--no-token`）。
    pub token: Option<String>,
    /// 实际监听端口（打印局域网地址用）。
    pub port: u16,
}

impl WebState {
    pub fn new(token: Option<String>, port: u16) -> Self {
        Self { token, port }
    }

    /// 是否要求令牌。
    pub fn requires_token(&self) -> bool {
        self.token.is_some()
    }
}

/// 共享的 Web 状态（鉴权中间件和 `/__web` 都读它）。
pub type SharedWebState = Arc<RwLock<WebState>>;

/// 造一个共享状态。
pub fn shared_state(token: Option<String>, port: u16) -> SharedWebState {
    Arc::new(RwLock::new(WebState::new(token, port)))
}

/// `/__web` 的返回体（**只有回环来源能拿到完整信息**）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebInfo {
    /// 实际监听端口
    pub port: u16,
    /// 是否要求访问令牌
    pub requires_token: bool,
    /// 访问令牌（仅回环可见）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// 局域网地址（带 `#token=` 片段，可直接复制到手机）
    pub lan_urls: Vec<String>,
    /// 本机地址
    pub local_url: String,
}

/// 生成 32 位十六进制随机串（系统随机源）。
///
/// 令牌强度不用太夸张 —— 它防的是「同一 WiFi 下的陌生人随手打开」，
/// 不是有备而来的攻击者。但也不能用时间戳这种能猜出来的。
pub fn random_token() -> String {
    let mut bytes = [0u8; 16];
    if getrandom::getrandom(&mut bytes).is_err() {
        // 极端情况下退化为时间+pid 派生
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        bytes[..8].copy_from_slice(&nanos.to_le_bytes());
        bytes[8..].copy_from_slice(&(std::process::id() as u64).to_le_bytes());
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 本机在局域网里的 IPv4。
///
/// 用一次 UDP `connect` 取本机源地址 —— 不发任何数据包（UDP 的 connect
/// 只是本地路由查询），也不会被防火墙拦。
pub fn lan_ips() -> Vec<Ipv4Addr> {
    let mut out = Vec::new();
    if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("8.8.8.8:80").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                if let IpAddr::V4(v4) = addr.ip() {
                    out.push(v4);
                }
            }
        }
    }
    out
}

/// 局域网访问地址（带令牌片段，可直接复制）。
pub fn lan_urls(port: u16, token: Option<&str>) -> Vec<String> {
    let suffix = token
        .map(|t| format!("#token={t}"))
        .unwrap_or_default();
    lan_ips()
        .iter()
        .map(|ip| format!("http://{ip}:{port}{suffix}"))
        .collect()
}

/// 本机访问地址。
pub fn local_url(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

/// 判断请求是否来自回环。
///
/// 拿不到 `ConnectInfo` 时按「非回环」处理 —— 宁可多要一次令牌，
/// 也不要在判断不出来的时候放行。
///
/// 进程内调用（桌面窗口走的那条路）没有真实的 socket，所以
/// `InProcessApi::request` 会**手动塞一个回环的 ConnectInfo 扩展**进去 ——
/// 它是本进程自己发起的，当然算本机。
fn is_loopback_peer(req: &Request<axum::body::Body>) -> bool {
    req.extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(peer)| peer.ip().is_loopback())
        .unwrap_or(false)
}

/// 从查询串里取 `token`。
fn query_token(query: Option<&str>) -> Option<String> {
    let query = query?;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == "token" {
                return Some(percent_decode(v));
            }
        }
    }
    None
}

/// 极简 percent-decode（只处理 `%XX` 和 `+`）。
///
/// 不用引入额外的 crate —— 令牌是十六进制串，其实根本不需要解码，
/// 但万一用户手抄了个带 `%` 的也就不会崩。
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
                match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    Some(b) => {
                        out.push(b);
                        i += 3;
                    }
                    None => {
                        out.push(bytes[i]);
                        i += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

/// 从请求里取令牌（先看头，再看查询参数）。
///
/// `<img src="...">` 没法带自定义头，所以图片这类子资源只能走查询参数。
fn extract_token(req: &Request<axum::body::Body>) -> Option<String> {
    req.headers()
        .get(TOKEN_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| query_token(req.uri().query()))
}

/// 鉴权中间件。
///
/// - 回环 → 放行
/// - 令牌正确 → 放行
/// - 否则 → 401，并把「怎么拿到令牌」写进响应体，前端直接显示给用户。
///
/// `WebState` 由调用方用闭包捕获传进来 —— 不用 axum 的 `State` 提取器，
/// 因为那个类型得跟路由的 `State`（`Arc<AppState>`）一致，类型对不上。
pub async fn guard(
    req: Request<axum::body::Body>,
    next: Next,
    web: SharedWebState,
) -> Response {
    let web = web.read().clone();
    let Some(expected) = web.token.as_ref() else {
        // 显式关闭了鉴权
        return next.run(req).await;
    };

    if is_loopback_peer(&req) {
        return next.run(req).await;
    }

    match extract_token(&req) {
        Some(provided) if provided == *expected => next.run(req).await,
        _ => (
            StatusCode::UNAUTHORIZED,
            axum::Json(serde_json::json!({
                "detail": "需要访问令牌：请在网址末尾加上 #token=<令牌>（令牌见启动服务的终端窗口）"
            })),
        )
            .into_response(),
    }
}

/// `GET /__web`：运行时信息。
///
/// **只有回环来源能拿到完整信息（含令牌）** —— 局域网设备只能知道
/// 「这台机器开着服务」，拿不到邀请码。
///
/// `WebState` 由调用方用闭包传进来（不用 axum 的 `State` 提取器：
/// 那个类型得跟路由的 `State`（`Arc<AppState>`）一致，类型对不上）。
pub async fn web_info(web: SharedWebState, req: Request<axum::body::Body>) -> Response {
    if !is_loopback_peer(&req) {
        return (
            StatusCode::FORBIDDEN,
            axum::Json(serde_json::json!({ "detail": "仅本机可访问" })),
        )
            .into_response();
    }

    let web = web.read().clone();
    let token = web.token.clone();
    let urls = lan_urls(web.port, token.as_deref());
    let info = WebInfo {
        port: web.port,
        requires_token: web.requires_token(),
        token,
        lan_urls: urls,
        local_url: local_url(web.port),
    };
    axum::Json(info).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_token_is_extracted() {
        assert_eq!(query_token(Some("token=abc")), Some("abc".to_string()));
        assert_eq!(query_token(Some("path=x&token=abc&y=1")), Some("abc".to_string()));
        assert_eq!(query_token(Some("path=x")), None);
        assert_eq!(query_token(None), None);
    }

    #[test]
    fn percent_decoding_works() {
        assert_eq!(percent_decode("abc"), "abc");
        assert_eq!(percent_decode("a%20b"), "a b");
        assert_eq!(percent_decode("100%"), "100%");
    }

    #[test]
    fn random_token_is_hex_and_unique() {
        let a = random_token();
        let b = random_token();
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn lan_urls_carry_the_token() {
        let urls = lan_urls(8001, Some("tok"));
        // 本机可能没有局域网地址（容器/虚拟机），有的话必须带 token
        for u in urls {
            assert!(u.ends_with("#token=tok"), "url={u}");
            assert!(u.starts_with("http://"));
            assert!(u.contains(":8001"));
        }
    }

    #[test]
    fn web_state_reports_whether_token_is_required() {
        assert!(WebState::new(Some("t".into()), 8001).requires_token());
        assert!(!WebState::new(None, 8001).requires_token());
    }

    #[test]
    fn shared_state_can_be_updated_at_runtime() {
        // 桌面端在运行期开关 Web 模式时，端口和令牌是那时候才定的
        let shared = shared_state(None, 0);
        assert_eq!(shared.read().port, 0);
        {
            let mut guard = shared.write();
            guard.port = 8001;
            guard.token = Some("tok".into());
        }
        assert_eq!(shared.read().port, 8001);
        assert!(shared.read().requires_token());
    }
}
