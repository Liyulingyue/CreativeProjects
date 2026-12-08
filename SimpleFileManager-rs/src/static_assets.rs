use axum::body::Body;
use axum::http::{header, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "frontend/dist/"]
struct Assets;

fn serve(path: &str, content: rust_embed::EmbeddedFile) -> Response {
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let cache = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, mime.essence_str().to_string()),
            (header::CACHE_CONTROL, cache.to_string()),
        ],
        Body::from(content.data.into_owned()),
    )
        .into_response()
}

pub async fn handler(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    if path.starts_with("api/") {
        return (
            StatusCode::NOT_FOUND,
            [(header::CONTENT_TYPE, "application/json")],
            Body::from(r#"{"detail":"接口不存在"}"#),
        )
            .into_response();
    }
    let requested = if path.is_empty() { "index.html" } else { path };
    if let Some(content) = Assets::get(requested) {
        return serve(requested, content);
    }
    // SPA fallback: a client-side route is still index.html.
    if let Some(content) = Assets::get("index.html") {
        return serve("index.html", content);
    }
    (
        StatusCode::NOT_FOUND,
        "前端还没有构建：请先运行 npm run build",
    )
        .into_response()
}
