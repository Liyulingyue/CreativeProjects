//! Tauri 命令层：前端唯一入口。
//!
//! 事件全部走 `tauri::ipc::Channel`（有序、高性能），长任务放 spawn_blocking；
//! 生成中的 token 在 Rust 侧按 50ms / 96 字节节流合并，防止 WebView 渲染过载。

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager};

use crate::downloader::{self, DownloadEvent};
use crate::engine::{self, AppState};
use crate::models_manifest::{self, CuratedModel};
use rust_model_inference::ops::generation_runtime::{Flow, TokenSink};
use rust_model_inference::prompt::jinja::ChatMessage;

// ---------- 数据结构 ----------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalModel {
    pub name: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedInfo {
    pub name: String,
    pub arch: String,
    pub context_length: usize,
    pub threads: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteFile {
    pub name: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct ChatIn {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenParams {
    pub temperature: f32,
    pub max_tokens: usize,
    pub system: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GenSummary {
    pub finish: String,
    pub tokens: usize,
    pub elapsed_ms: u128,
    pub tok_per_s: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "event",
    content = "data"
)]
pub enum GenEvent {
    Delta { text: String },
    Done { finish: String, tokens: usize, elapsed_ms: u128, tok_per_s: f64 },
    Failed { message: String },
}

#[derive(Debug, Clone, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "event",
    content = "data"
)]
pub enum LoadEvent {
    Stage { stage: String },
    Done { info: LoadedInfo },
    Failed { message: String },
}

// ---------- TokenSink 桥（节流 + 取消） ----------

struct TauriSink {
    chan: Channel<GenEvent>,
    buf: String,
    last_flush: Instant,
    cancel: Arc<AtomicBool>,
}

impl TauriSink {
    fn new(chan: Channel<GenEvent>, cancel: Arc<AtomicBool>) -> Self {
        Self { chan, buf: String::new(), last_flush: Instant::now(), cancel }
    }
    fn flush(&mut self) {
        if self.buf.is_empty() {
            return;
        }
        let text = std::mem::take(&mut self.buf);
        self.chan.send(GenEvent::Delta { text }).ok();
        self.last_flush = Instant::now();
    }
}

impl TokenSink for TauriSink {
    fn push_text(&mut self, chunk: &str) -> Flow {
        if self.cancel.load(Ordering::Relaxed) {
            return Flow::Stop; // 引擎侧 Finish::Cancelled
        }
        self.buf.push_str(chunk);
        if self.last_flush.elapsed() >= Duration::from_millis(50) || self.buf.len() >= 96 {
            self.flush();
        }
        Flow::Continue
    }
}

// ---------- 工具 ----------

fn models_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("models");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn safe_join(dir: &std::path::Path, name: &str) -> Result<PathBuf, String> {
    if name.contains('/') || name.contains('\\') || name.contains("..") || name.is_empty() {
        return Err("非法文件名".into());
    }
    Ok(dir.join(name))
}

// ---------- 命令 ----------

#[tauri::command]
pub fn list_curated_models() -> Vec<CuratedModel> {
    models_manifest::curated()
}

#[tauri::command]
pub async fn list_remote_files(repo_id: String) -> Result<Vec<RemoteFile>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        downloader::list_gguf_files(&repo_id)
            .map(|files| files.into_iter().map(|f| RemoteFile { name: f.name, size_bytes: f.size_bytes }).collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn download_model(
    app: AppHandle,
    repo_id: String,
    file: String,
    on_event: Channel<DownloadEvent>,
) -> Result<String, String> {
    let dir = models_dir(&app)?;
    let dest = safe_join(&dir, &file)?;
    tauri::async_runtime::spawn_blocking(move || {
        downloader::download(&repo_id, &file, &dest, &on_event)?;
        Ok(file)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn list_local_models(app: AppHandle) -> Result<Vec<LocalModel>, String> {
    let dir = models_dir(&app)?;
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(&dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("gguf") {
                out.push(LocalModel {
                    name: p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                    size_bytes: entry.metadata().map(|m| m.len()).unwrap_or(0),
                });
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

#[tauri::command]
pub fn delete_model(app: AppHandle, name: String) -> Result<(), String> {
    let dir = models_dir(&app)?;
    let path = safe_join(&dir, &name)?;
    // 若正在使用也允许删（mmap 在 Windows 会锁，安卓/Linux 上安全）；卸载交给用户
    fs::remove_file(path).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn load_model(
    state: tauri::State<'_, AppState>,
    app: AppHandle,
    name: String,
    threads: Option<usize>,
    on_event: Channel<LoadEvent>,
) -> Result<LoadedInfo, String> {
    let dir = models_dir(&app)?;
    let path = safe_join(&dir, &name)?;
    if !path.exists() {
        return Err(format!("模型文件不存在: {name}（请先下载）"));
    }
    let st = state.inner().clone();
    let threads_req = threads.unwrap_or(0);
    on_event
        .send(LoadEvent::Stage { stage: "mmap 加载权重".into() })
        .ok();
    tauri::async_runtime::spawn_blocking(move || {
        on_event
            .send(LoadEvent::Stage { stage: "构建推理运行时（tokenizer + 线程池 + KV cache）".into() })
            .ok();
        match engine::load(&path, &name, threads_req) {
            Ok(m) => {
                let info = LoadedInfo {
                    name: m.name.clone(),
                    arch: m.arch.clone(),
                    context_length: m.context_length,
                    threads: m.threads,
                };
                *st.loaded.lock().unwrap() = Some(m);
                on_event.send(LoadEvent::Done { info: info.clone() }).ok();
                Ok(info)
            }
            Err(e) => {
                on_event.send(LoadEvent::Failed { message: e.clone() }).ok();
                Err(e)
            }
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn unload_model(state: tauri::State<'_, AppState>) -> bool {
    state.loaded.lock().unwrap().take().is_some()
}

#[tauri::command]
pub fn model_state(state: tauri::State<'_, AppState>) -> Option<LoadedInfo> {
    let g = state.loaded.lock().unwrap();
    g.as_ref().map(|m| LoadedInfo {
        name: m.name.clone(),
        arch: m.arch.clone(),
        context_length: m.context_length,
        threads: m.threads,
    })
}

#[tauri::command]
pub fn stop_generation(state: tauri::State<'_, AppState>) {
    state.cancel.store(true, Ordering::Relaxed);
}

#[tauri::command]
pub async fn chat(
    state: tauri::State<'_, AppState>,
    messages: Vec<ChatIn>,
    params: GenParams,
    on_event: Channel<GenEvent>,
) -> Result<GenSummary, String> {
    let model = state
        .loaded
        .lock()
        .unwrap()
        .clone()
        .ok_or("请先在「模型」页下载并加载模型")?;
    state.cancel.store(false, Ordering::Relaxed);
    let cancel = state.cancel.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut msgs: Vec<ChatMessage> = Vec::new();
        if let Some(sys) = &params.system {
            if !sys.trim().is_empty() {
                msgs.push(ChatMessage::text("system", sys));
            }
        }
        for m in &messages {
            msgs.push(ChatMessage::text(&m.role, &m.content));
        }
        let mut sink = TauriSink::new(on_event.clone(), cancel);
        let out = engine::generate(&model, &msgs, params.temperature, params.max_tokens, &mut sink);
        sink.flush();
        match out {
            Ok(o) => {
                let summary = GenSummary {
                    finish: format!("{:?}", o.finish).to_lowercase(),
                    tokens: o.tokens,
                    elapsed_ms: o.elapsed_ms,
                    tok_per_s: o.tok_per_s,
                };
                on_event
                    .send(GenEvent::Done {
                        finish: summary.finish.clone(),
                        tokens: summary.tokens,
                        elapsed_ms: summary.elapsed_ms,
                        tok_per_s: summary.tok_per_s,
                    })
                    .ok();
                Ok(summary)
            }
            Err(e) => {
                on_event.send(GenEvent::Failed { message: e.clone() }).ok();
                Err(e)
            }
        }
    })
    .await
    .map_err(|e| e.to_string())?
}
