//! 推理引擎封装：GGUF(mmap) → TextRuntime → 流式生成。
//!
//! 约束（来自引擎设计）：
//! - `TextRuntime::generate` 是 `&mut self` 同步阻塞计算 → 调用方必须放进
//!   `spawn_blocking`，并用 Mutex 串行化多路生成
//! - 权重靠 mmap 零拷贝，模型文件放 app 私有目录即可
//! - KV cache 用 F16 减半手机内存占用

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use rust_model_inference::app::text::{build_text_runtime, RuntimeOptions};
use rust_model_inference::core::scratchpad::KvFormat;
use rust_model_inference::core::tensor::TensorSource;
use rust_model_inference::core::thread_pool::ComputePool;
use rust_model_inference::core::tokenizer::{BPETokenizer, Tokenizer};
use rust_model_inference::format::ggufrs::{open_model_source, ComponentRole};
use rust_model_inference::ops::generation_runtime::{Finish, GenerationRequest, TextRuntime, TokenSink};
use rust_model_inference::prompt::jinja::{
    render_tokens, template_from_source, ChatMessage, JinjaChatTemplate,
};

pub struct LoadedModel {
    pub name: String,
    pub arch: String,
    pub context_length: usize,
    pub threads: usize,
    pub tokenizer: Arc<BPETokenizer>,
    pub template: Option<Arc<JinjaChatTemplate>>,
    pub runtime: Mutex<Box<dyn TextRuntime>>,
}

/// tauri-managed 全局状态；Clone = 共享同一份底层 Arc
#[derive(Clone, Default)]
pub struct AppState {
    pub loaded: Arc<Mutex<Option<Arc<LoadedModel>>>>,
    pub cancel: Arc<std::sync::atomic::AtomicBool>,
}

fn meta_string(source: &dyn TensorSource, key: &str) -> Option<String> {
    source.metadata(key).and_then(|v| v.to_string_val()).map(|s| s.to_string())
}

fn resolve_threads(requested: usize) -> usize {
    if requested > 0 {
        return requested;
    }
    // 大小核混合的安卓 SoC：线程数堆满反而劣化，钳到 6
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, 6)
}

/// mmap 打开 GGUF → 构建 tokenizer / 线程池 / 统一文本运行时
pub fn load(path: &Path, name: &str, requested_threads: usize) -> Result<Arc<LoadedModel>, String> {
    let source: Arc<dyn TensorSource> =
        Arc::from(open_model_source(path, ComponentRole::Llm).map_err(|e| e.to_string())?);
    let arch = meta_string(source.as_ref(), "general.architecture")
        .ok_or_else(|| "GGUF 缺少 general.architecture 元数据".to_string())?;
    let tokenizer =
        Arc::new(BPETokenizer::from_gguf_metadata(|k| source.metadata(k).cloned())?);
    let threads = resolve_threads(requested_threads);
    let pool = Arc::new(ComputePool::new(threads));
    let options = RuntimeOptions::from_model(source.clone(), pool, tokenizer.clone())
        .with_threads(threads)
        .with_max_context(4096)
        .with_kv_format(KvFormat::F16);
    let runtime = build_text_runtime(&arch, options)?;
    let context_length = runtime.context_length();
    // 优先 GGUF 内嵌 Jinja2 chat_template（Qwen/LFM 系官方 GGUF 均有）
    let template = template_from_source(&|k| source.metadata(k).cloned())
        .transpose()?
        .map(Arc::new);
    Ok(Arc::new(LoadedModel {
        name: name.to_string(),
        arch: arch.clone(),
        context_length,
        threads,
        tokenizer,
        template,
        runtime: Mutex::new(runtime),
    }))
}

pub struct GenOutput {
    pub finish: Finish,
    pub tokens: usize,
    pub elapsed_ms: u128,
    pub tok_per_s: f64,
}

/// 阻塞式流式生成；每个解码 chunk 推给 sink（UTF-8 边界由引擎的 StreamingDecoder 保证）
pub fn generate(
    model: &LoadedModel,
    messages: &[ChatMessage],
    temperature: f32,
    max_tokens: usize,
    sink: &mut dyn TokenSink,
) -> Result<GenOutput, String> {
    let template = model
        .template
        .as_ref()
        .ok_or_else(|| "该模型 GGUF 缺少内嵌 chat_template 元数据，无法套对话模板".to_string())?;
    let prompt_ids = render_tokens(model.tokenizer.as_ref(), template, messages, true, None)?;
    let budget = model.context_length.saturating_sub(prompt_ids.len()).min(max_tokens.max(1));
    let mut request = GenerationRequest::new(prompt_ids, budget);
    request.sampling.temperature = temperature;

    let t0 = Instant::now();
    let out = model.runtime.lock().unwrap().generate(&request, sink)?;
    let elapsed_ms = t0.elapsed().as_millis();
    let tokens = out.token_ids.len();
    let tok_per_s = if elapsed_ms > 0 {
        tokens as f64 / (elapsed_ms as f64 / 1000.0)
    } else {
        0.0
    };
    Ok(GenOutput {
        finish: out.finish,
        tokens,
        elapsed_ms,
        tok_per_s,
    })
}
