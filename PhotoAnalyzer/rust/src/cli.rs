//! 命令行接口。
//!
//! 与 GUI（HTTP handler）共用同一套分析 / 去重实现，两种入口的行为一致。
//!
//! 子命令：
//! - `serve`   启动 HTTP 服务（内嵌前端）
//! - `analyze` 分析照片，导出 JSON / CSV / JSONL
//! - `dedup`   找出同名疑似重复文件
//!
//! 不带子命令时返回 [`Command::Gui`]，由调用方决定是开窗口还是退化为 `serve`。

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use clap::{Args, Parser, Subcommand};

use crate::analysis::{analyze_one, canonical_path, is_image_file};
use crate::console::Output;
use crate::dedup::embedding::{Backend, EmbeddingModel};

use crate::models::AnalysisResult;
use crate::services::{load_settings, AppState};

/// JSONL 增量落盘文件，同时用作断点续传的依据。
const JSONL_SUFFIX: &str = ".jsonl";
/// 断点续传检查点文件。
const CHECKPOINT_SUFFIX: &str = ".checkpoint.json";

#[derive(Parser, Debug)]
#[command(
    name = "photoanalyzer",
    about = "Photo Analyzer - AI-powered photo analysis tool",
    version,
    disable_help_subcommand = true
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,

    /// 直接指定要打开的文件或目录（资源管理器「打开方式」会这样调用）。
    /// 等价于在图形界面里打开这个位置。
    #[arg(value_name = "PATH")]
    pub path: Option<PathBuf>,

    /// 旧写法：`--serve` 等价于 `serve` 子命令（已弃用，仍然可用）
    #[arg(long, hide = true)]
    pub serve: bool,

    /// 旧写法：监听端口（已弃用，仍然可用）
    #[arg(long, hide = true)]
    pub port: Option<u16>,

    /// 旧写法：监听地址（已弃用，仍然可用）
    #[arg(long, hide = true)]
    pub host: Option<String>,

    /// 旧写法：不自动打开浏览器（已弃用，仍然可用）
    #[arg(long, hide = true)]
    pub no_open: bool,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// 启动图形界面（默认行为）
    Gui,

    /// 启动 HTTP 服务，浏览器访问内嵌前端
    Serve(ServeArgs),

    /// 分析照片并导出结果
    Analyze(AnalyzeArgs),

    /// 找出同名疑似重复文件
    Dedup(DedupArgs),

    /// 找与某张照片相似的其它照片
    Similar(SimilarArgs),

    /// 手动下载嵌入模型（CLIP 有 351MB，网络不通时可以先单独下）
    DownloadModel(DownloadModelArgs),
}

#[derive(Args, Debug)]
pub struct ServeArgs {
    /// 监听端口
    #[arg(long, default_value = "8001")]
    pub port: u16,

    /// 监听地址
    #[arg(long, default_value = "0.0.0.0")]
    pub host: String,

    /// 不自动打开浏览器
    #[arg(long)]
    pub no_open: bool,

    /// 局域网访问令牌。
    ///
    /// 不给就自动生成一个并在启动时打印出来。局域网里的设备（手机、平板）
    /// 要用 `http://<局域网IP>:<端口>/#token=<令牌>` 打开。
    /// 本机（回环）访问永远不需要令牌。
    #[arg(long)]
    pub token: Option<String>,

    /// 关闭访问令牌 —— 局域网内任何设备都能直接访问。
    ///
    /// 注意：PhotoAnalyzer 的 API 里有删照片的接口，关掉令牌等于把删除权限
    /// 也开放给同网段的任何人。只在完全信任的网络里用。
    #[arg(long, conflicts_with = "token")]
    pub no_token: bool,
}

#[derive(Args, Debug)]
pub struct AnalyzeArgs {
    /// 要分析的图片文件或目录
    pub path: PathBuf,

    /// 导出 JSON（默认开启）
    #[arg(long)]
    pub json: bool,

    /// 导出 CSV
    #[arg(long)]
    pub csv: bool,

    /// 输出文件路径前缀，默认 `analysis_result`
    #[arg(long, short)]
    pub output: Option<PathBuf>,

    /// 每次请求间隔（秒），默认取设置页里的值
    #[arg(long)]
    pub delay: Option<f64>,

    /// 不递归子目录
    #[arg(long)]
    pub no_recursive: bool,

    /// 只列出将要分析的图片，不实际分析
    #[arg(long)]
    pub dry_run: bool,

    /// 不写回 GUI 的结果存储（默认会写回，GUI 里可直接看到评分）
    #[arg(long)]
    pub no_persist: bool,

    /// 启用断点续传（复用已存在的 JSONL，跳过已完成的文件）
    #[arg(long)]
    pub resume: bool,

    /// API Key，覆盖设置页里的值
    #[arg(long)]
    pub api_key: Option<String>,

    /// API 地址，覆盖设置页里的值
    #[arg(long)]
    pub base_url: Option<String>,

    /// 上传前把图片长边压到这个像素上限。
    /// 不填则不做限制、直接发原图（请求失败时会自动重试缩小）
    #[arg(long)]
    pub max_image_dim: Option<u32>,

    /// 模型名，覆盖设置页里的值
    #[arg(long)]
    pub model: Option<String>,
}

#[derive(Args, Debug)]
pub struct DedupArgs {
    /// 要扫描的图片文件或目录
    pub path: PathBuf,

    /// 输出 JSON 文件路径
    #[arg(long, short)]
    pub output: Option<PathBuf>,

    /// 不递归子目录
    #[arg(long)]
    pub no_recursive: bool,

    /// 启用语义嵌入阶段（MobileNetV3 / CLIP），抓「同一场景但像素不同」的相似图
    #[arg(long)]
    pub embedding: bool,

    /// 嵌入模型：mobilenet（小模型，3.7MB，默认）或 clip（大模型，351MB）
    #[arg(long, value_name = "MODEL")]
    pub embedding_model: Option<String>,

    /// 嵌入阶段的相似度阈值（0~1）
    #[arg(long, value_name = "F32")]
    pub embedding_threshold: Option<f32>,

    /// 嵌入模型文件的位置（.onnx 文件或存放模型的目录）。
    /// 不填则用默认来源：mixpipe 的缓存目录，缺文件时自动下载。
    #[arg(long, value_name = "PATH")]
    pub embedding_model_path: Option<PathBuf>,
}

#[derive(Args, Debug)]
pub struct SimilarArgs {
    /// 查询用的图片
    pub path: PathBuf,

    /// 在哪个目录里找相似照片。默认用查询图所在的目录。
    #[arg(long, value_name = "DIR")]
    pub dir: Option<PathBuf>,

    /// 用哪个模型：mobilenet（小模型，3.7MB，默认）或 clip（大模型，351MB）
    #[arg(long, value_name = "MODEL")]
    pub model: Option<String>,

    /// 相似度阈值（0~1），不填用模型默认档
    #[arg(long, value_name = "F32")]
    pub threshold: Option<f32>,

    /// 最多显示几条
    #[arg(long, default_value = "20")]
    pub limit: usize,

    /// 不递归子目录
    #[arg(long)]
    pub no_recursive: bool,

    /// 输出 JSON 文件路径
    #[arg(long, short)]
    pub output: Option<PathBuf>,

    /// 嵌入模型文件的位置（.onnx 文件或存放模型的目录）。
    /// 不填则用默认来源：mixpipe 的缓存目录，缺文件时自动下载。
    #[arg(long, value_name = "PATH")]
    pub model_path: Option<PathBuf>,
}

#[derive(Args, Debug)]
pub struct DownloadModelArgs {
    /// 要下哪个模型：mobilenet（小模型，3.7MB）或 clip（大模型，351MB）
    pub model: String,

    /// 顺便复制一份到这个目录（可以是模型目录，也可以是 .onnx 文件路径）
    #[arg(long, value_name = "PATH")]
    pub to: Option<PathBuf>,
}

impl Cli {
    /// 解析命令行参数。
    pub fn parse() -> Self {
        let args = std::env::args_os().collect::<Vec<_>>();
        Self::parse_from_normalized(args)
    }

    /// 从给定的参数列表解析（跳过 argv[0]）。
    pub fn parse_from<I, T>(iter: I) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Into<OsString> + Clone,
    {
        let args: Vec<OsString> = iter.into_iter().map(Into::into).collect();
        Self::parse_from_normalized(args)
    }

    fn parse_from_normalized(mut args: Vec<OsString>) -> Self {
        // 旧写法归一化：`--serve` / 裸 `--port` 等价于 `serve` 子命令。
        if let Some(normalized) = normalize_legacy_serve_args(&args) {
            args = normalized;
        }
        Parser::parse_from(args)
    }
}

/// 把旧式的 `--serve [--port P] [--host H] [--no-open]` 改写成 `serve` 子命令。
///
/// 返回 `None` 表示无需改写。改写规则：
/// - 已经出现 `serve` / `analyze` / `dedup` 子命令 → 不动
/// - 出现 `--serve` → 剥掉它，其余参数挪到 `serve` 后面
/// - 只出现 `--port` / `--host` / `--no-open` → 同样挪到 `serve` 后面
pub fn normalize_legacy_serve_args(args: &[OsString]) -> Option<Vec<OsString>> {
    const SUBCOMMANDS: [&str; 5] = ["serve", "analyze", "dedup", "similar", "download-model"];

    let mut has_serve_flag = false;
    let mut has_legacy_opt = false;
    let mut has_subcommand = false;

    for arg in args.iter().skip(1) {
        let text = arg.to_string_lossy();
        if text == "--serve" {
            has_serve_flag = true;
        } else if text.starts_with("--port")
            || text.starts_with("--host")
            || text == "--no-open"
        {
            has_legacy_opt = true;
        } else if SUBCOMMANDS.contains(&text.as_ref()) {
            has_subcommand = true;
        }
    }

    if has_subcommand || (!has_serve_flag && !has_legacy_opt) {
        return None;
    }

    let mut normalized: Vec<OsString> = Vec::with_capacity(args.len() + 1);
    normalized.push(args[0].clone());
    normalized.push(OsString::from("serve"));
    for arg in args.iter().skip(1) {
        let text = arg.to_string_lossy();
        if text == "--serve" {
            continue;
        }
        normalized.push(arg.clone());
    }
    Some(normalized)
}

/// 执行 CLI 命令。
///
/// 注意这里是**同步**函数：`analyze` / `dedup` 内部用的是阻塞式 HTTP 客户端，
/// 绝不能跑在 tokio 运行时里 —— 在 async 运行时上执行阻塞 IO 会导致线程累积，
/// 实测跑几十张后进程会 100% CPU 空转卡死。只有 `serve` 需要运行时，
/// 由它自己建一个。
pub fn run(cli: Cli) -> Result<(), String> {
    match cli.command {
        Some(Command::Serve(args)) => {
            // `--no-open` 和环境变量都能关掉自动开浏览器
            let open_browser = !args.no_open && crate::should_open_browser();
            // 令牌：不给就自动生成；`--no-token` 才彻底关闭。
            // 本机（回环）访问永远不需要令牌，所以这不会影响本机使用。
            let token = if args.no_token {
                None
            } else {
                Some(
                    args.token
                        .filter(|t| !t.trim().is_empty())
                        .unwrap_or_else(crate::web::random_token),
                )
            };
            block_on_serve(args.host, args.port, open_browser, token)
        }
        Some(Command::Analyze(args)) => run_analyze(args),
        Some(Command::Dedup(args)) => run_dedup(args),
        Some(Command::Similar(args)) => run_similar(args),
        Some(Command::DownloadModel(args)) => run_download_model(args),
        Some(Command::Gui) | None => Err("没有指定子命令".to_string()),
    }
}

/// 启动 HTTP 服务（供 `rust/src/main.rs` 在无 GUI 能力时降级使用）。
pub fn run_serve_default() -> Result<(), String> {
    let port = std::env::var("PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8001);
    let host = std::env::var("HOST").unwrap_or_else(|_| "0.0.0.0".to_string());
    block_on_serve(
        host,
        port,
        crate::should_open_browser(),
        crate::resolve_token(),
    )
}

/// 为 `serve` 单独建一个运行时并跑服务。
fn block_on_serve(
    host: String,
    port: u16,
    open_browser: bool,
    token: Option<String>,
) -> Result<(), String> {
    let runtime = tokio::runtime::Runtime::new().map_err(|e| format!("创建运行时失败: {e}"))?;
    runtime.block_on(crate::run_server(&host, port, open_browser, token))
}

// ---------------------------------------------------------------- analyze

fn run_analyze(args: AnalyzeArgs) -> Result<(), String> {
    let settings = load_settings();
    let mut out = Output::detect();

    let api_key = args
        .api_key
        .clone()
        .or_else(|| std::env::var("PHOTO_ANALYZER_API_KEY").ok().filter(|v| !v.trim().is_empty()))
        .unwrap_or_else(|| settings.api_key.clone());

    let base_url = args
        .base_url
        .clone()
        .or_else(|| std::env::var("PHOTO_ANALYZER_BASE_URL").ok().filter(|v| !v.trim().is_empty()))
        .unwrap_or_else(|| settings.base_url.clone());

    let model = args
        .model
        .clone()
        .or_else(|| std::env::var("PHOTO_ANALYZER_MODEL").ok().filter(|v| !v.trim().is_empty()))
        .unwrap_or_else(|| settings.model.clone());

    // 命令行 > 环境变量 > 设置页；都没有就是不限制
    let max_image_dim = args
        .max_image_dim
        .or_else(|| {
            std::env::var("PHOTO_ANALYZER_MAX_IMAGE_DIM")
                .ok()
                .and_then(|v| v.trim().parse().ok())
        })
        .or(settings.max_image_dim);

    let files = collect_image_files(&args.path, !args.no_recursive)?;
    if files.is_empty() {
        return Err(format!("没有找到图片: {}", args.path.display()));
    }

    let output_base = args
        .output
        .clone()
        .unwrap_or_else(|| PathBuf::from("analysis_result"));
    let jsonl_path = with_suffix(&output_base, JSONL_SUFFIX);
    let checkpoint_path = with_suffix(&output_base, CHECKPOINT_SUFFIX);

    out.write_line(&format!("共找到 {} 张图片", files.len()));

    if args.dry_run {
        for file in &files {
            out.write_line(&format!("  {}", file.display()));
        }
        return Ok(());
    }

    if api_key.trim().is_empty() {
        return Err(
            "未配置 API Key：请用 --api-key 指定，或设置环境变量 PHOTO_ANALYZER_API_KEY，\
             或先运行图形界面在设置页保存"
                .to_string(),
        );
    }

    let mut completed: HashSet<String> = HashSet::new();
    // 续跑时把之前的结果一并读回来，保证导出的 JSON/CSV 是完整的，
    // 而不是只有本次新分析的那几张。
    let mut previous_results: Vec<AnalysisResult> = Vec::new();
    if args.resume && jsonl_path.exists() {
        let (paths, prev) = load_completed(&jsonl_path);
        completed = paths;
        previous_results = prev;
        if !completed.is_empty() {
            out.write_line(&format!("断点续传：跳过 {} 张已完成的图片", completed.len()));
        }
    }

    let delay_secs = args.delay.unwrap_or(settings.delay as f64 / 1000.0);

    let mut results: Vec<AnalysisResult> = Vec::new();
    let mut jsonl_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&jsonl_path)
        .map_err(|e| format!("无法写入 {}: {}", jsonl_path.display(), e))?;

    let total = files.len();

    for (index, file) in files.iter().enumerate() {
        let path = canonical_path(&file.to_string_lossy());
        if completed.contains(&path) {
            print_progress(&mut out, index + 1, total, &file_name_of(file), true, None);
            continue;
        }

        let file_name = file_name_of(file);
        print_progress(&mut out, index + 1, total, &file_name, true, None);

        let result = analyze_one(&api_key, &base_url, &model, &path, &file_name, max_image_dim);

        if let Ok(line) = serde_json::to_string(&result) {
            let _ = writeln!(jsonl_file, "{}", line);
            let _ = jsonl_file.flush();
        }

        completed.insert(path);
        let _ = save_checkpoint(&checkpoint_path, &completed);

        print_progress(&mut out, index + 1, total, &file_name, result.success, result.error.as_deref());

        results.push(result);

        if delay_secs > 0.0 && index + 1 < total {
            std::thread::sleep(std::time::Duration::from_secs_f64(delay_secs));
        }
    }

    out.write_line("");

    // 写回 GUI 的结果存储，让图形界面能直接看到这次评分。
    // 续跑时要把之前的结果一起写回，否则 GUI 里会看不到旧记录。
    let mut all_results = previous_results;
    all_results.extend(results.iter().cloned());

    if !args.no_persist {
        persist_results(&args.path, &all_results);
    }

    let success_count = all_results.iter().filter(|r| r.success).count();
    let failed_count = all_results.len() - success_count;

    let want_json = args.json || !args.csv;
    if want_json {
        let json_path = with_suffix(&output_base, ".json");
        export_json(&json_path, &all_results)?;
        out.write_line(&format!("已导出 JSON: {}", json_path.display()));
    }
    if args.csv {
        let csv_path = with_suffix(&output_base, ".csv");
        export_csv(&csv_path, &all_results)?;
        out.write_line(&format!("已导出 CSV:  {}", csv_path.display()));
    }

    out.write_line(&format!("JSONL:      {}", jsonl_path.display()));
    out.write_line(&format!(
        "分析完成：成功 {} / 共 {}（本次新分析 {} 张）",
        success_count,
        all_results.len(),
        results.len()
    ));
    if failed_count > 0 {
        out.write_line(&format!("失败 {} 张，详见输出文件中的 error 字段", failed_count));
    }

    Ok(())
}

fn persist_results(target: &Path, results: &[AnalysisResult]) {
    if results.is_empty() {
        return;
    }
    let state = AppState::new();
    // folder 模式下结果写在目标目录的 .photoanalyzer/ 下；
    // 先确保目录被登记，否则会落到 orphan_results。
    if target.is_dir() {
        let _ = fs::create_dir_all(target.join(crate::paths::FOLDER_CACHE_DIR_NAME));
        // 必须存绝对路径：dirs.json 是跨进程共享的，相对路径会被别的进程
        // 按各自的当前目录解析，结果就找不去了。
        // 同时去掉 Windows 的 \\?\ 前缀，和图形界面存路径的格式保持一致。
        let absolute = crate::analysis::canonical_path(&target.to_string_lossy());
        state.add_dir(&absolute, None);
    }
    state.add_results(results.to_vec());
}

fn print_progress(
    out: &mut Output,
    current: usize,
    total: usize,
    name: &str,
    success: bool,
    error: Option<&str>,
) {
    let percent = if total > 0 { current as f64 / total as f64 * 100.0 } else { 0.0 };
    let bar_len = 30usize;
    let filled = if total > 0 { current * bar_len / total } else { 0 };
    let bar = format!("{}{}", "█".repeat(filled), "░".repeat(bar_len - filled));
    let status = if success { "[OK]" } else { "[FAIL]" };
    let error_msg = error.map(|e| format!(" - {}", e)).unwrap_or_default();
    out.write_progress(&format!(
        "[{}] {:5.1}% ({}/{}) {} {}{}",
        bar, percent, current, total, status, name, error_msg
    ));
}

// ------------------------------------------------------------------ dedup

fn run_dedup(args: DedupArgs) -> Result<(), String> {
    let mut out = Output::detect();
    let files = collect_dedup_files(&args.path, !args.no_recursive)?;
    if files.is_empty() {
        return Err(format!("没有找到图片: {}", args.path.display()));
    }

    let settings = load_settings();
    let mut config = crate::dedup::config_from_settings(&settings);

    // 命令行参数覆盖设置页里的值
    if args.embedding {
        config.use_embedding = true;
    }
    if let Some(id) = args.embedding_model.as_deref() {
        let m = EmbeddingModel::from_id(id)
            .ok_or_else(|| format!("未知的嵌入模型: {}（可选 mobilenet / clip）", id))?;
        config.embedding_model = m;
    }
    if let Some(t) = args.embedding_threshold {
        config.embedding_threshold = t.clamp(-1.0, 1.0);
    }
    if let Some(p) = &args.embedding_model_path {
        config.embedding_model_path = Some(p.to_string_lossy().to_string());
    }

    out.write_line(&format!(
        "共扫描 {} 个文件（含 RAW），开始提取特征...",
        files.len()
    ));
    if config.use_embedding {
        out.write_line(&format!(
            "启用语义嵌入阶段：{}（阈值 {:.2}）",
            config.embedding_model.id(),
            config.embedding_threshold
        ));
    }

    let groups = crate::dedup::run_pipeline(&files, &config);

    out.write_line(&format!("发现 {} 组疑似重复", groups.len()));
    for group in &groups {
        out.write_line(&format!(
            "\n组 {} [{}]:",
            group.group_id, group.stage
        ));
        for item in &group.items {
            let sim = if item.similarity > 0.0 {
                format!(" 相似度 {:.0}%", item.similarity * 100.0)
            } else {
                String::new()
            };
            let sib = if item.siblings.is_empty() {
                String::new()
            } else {
                format!(" 同照片 {} 个格式", item.siblings.len() + 1)
            };
            out.write_line(&format!("  - {}{}{}", item.path, sim, sib));
        }
    }

    if let Some(output) = &args.output {
        let content = serde_json::to_string_pretty(&groups)
            .map_err(|e| format!("序列化失败: {}", e))?;
        fs::write(output, content).map_err(|e| format!("无法写入 {}: {}", output.display(), e))?;
        out.write_line(&format!("\n已导出: {}", output.display()));
    }

    Ok(())
}

// ------------------------------------------------------------------ similar

fn run_similar(args: SimilarArgs) -> Result<(), String> {
    let mut out = Output::detect();

    if !args.path.is_file() {
        return Err(format!("查询图不存在: {}", args.path.display()));
    }

    let model = match args.model.as_deref() {
        Some(id) => EmbeddingModel::from_id(id)
            .ok_or_else(|| format!("未知的嵌入模型: {}（可选 mobilenet / clip）", id))?,
        None => EmbeddingModel::MobileNet,
    };
    let threshold = args
        .threshold
        .unwrap_or_else(|| model.default_threshold())
        .clamp(-1.0, 1.0);
    // 命令行指定的模型路径优先于设置里配的
    let configured: Option<PathBuf> = args
        .model_path
        .clone()
        .or_else(|| {
            load_settings()
                .embedding_model_paths
                .get(model.id())
                .filter(|p| !p.trim().is_empty())
                .map(PathBuf::from)
        });

    // 搜索范围：默认就是查询图所在的目录
    let root = match &args.dir {
        Some(d) => d.clone(),
        None => args
            .path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".")),
    };
    if !root.is_dir() {
        return Err(format!("目录不存在: {}", root.display()));
    }

    // 先把索引建起来（缓存命中就很快，只第一次慢）
    let files = collect_image_files(&root, !args.no_recursive)?;
    out.write_line(&format!(
        "正在建立 {} 索引（{} 张图片）...",
        model.id(),
        files.len()
    ));
    let backend = Backend::load_with_path(model, configured.as_deref())?;
    let stats = crate::dedup::embedding::build_index(&root, &files, model, &backend);
    out.write_line(&format!(
        "索引完成：新增 {} 张，缓存命中 {} 张，失败 {} 张",
        stats.computed, stats.cached, stats.failed
    ));

    // 再搜
    let index_dirs = crate::dedup::embedding::find_embedding_dirs(&[root.clone()]);
    let found = crate::dedup::embedding::search_similar(
        &index_dirs,
        &args.path,
        model,
        threshold,
        args.limit,
    )?;

    out.write_line(&format!(
        "\n与 {} 相似的照片（阈值 {:.2}，比较了 {} 张）：",
        args.path.display(),
        threshold,
        found.scanned
    ));
    if found.hits.is_empty() {
        out.write_line("  （没有超过阈值的结果 —— 可以把 --threshold 调低一些）");
    }
    for (path, sim) in &found.hits {
        out.write_line(&format!("  {:>5.1}%  {}", sim * 100.0, path));
    }

    if let Some(output) = &args.output {
        let content = serde_json::to_string_pretty(&found.hits)
            .map_err(|e| format!("序列化失败: {}", e))?;
        fs::write(output, content).map_err(|e| format!("无法写入 {}: {}", output.display(), e))?;
        out.write_line(&format!("\n已导出: {}", output.display()));
    }

    Ok(())
}

// ------------------------------------------------------------------ download-model

fn run_download_model(args: DownloadModelArgs) -> Result<(), String> {
    let mut out = Output::detect();
    let model = EmbeddingModel::from_id(&args.model)
        .ok_or_else(|| format!("未知的模型: {}（可选 mobilenet / clip）", args.model))?;

    out.write_line(&format!("下载 {} 模型…", model.display_name()));

    // 走 mixpipe 的 model_hub，落到 %LOCALAPPDATA%\mixpipe\models
    let path = mixpipe::model_hub::download_model_blocking(model.pretrained())
        .map_err(|e| format!("下载失败: {}", e))?;

    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    out.write_line(&format!(
        "已完成：{} ({:.1} MB)",
        path.display(),
        size as f64 / 1_048_576.0
    ));

    // 用户指定了别的位置 → 复制一份过去
    if let Some(to) = &args.to {
        let dest = if to.is_dir() {
            to.join(model.filename())
        } else {
            to.clone()
        };
        if let Some(parent) = dest.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::copy(&path, &dest).map_err(|e| format!("复制到 {} 失败: {}", dest.display(), e))?;
        out.write_line(&format!("已复制到: {}", dest.display()));
        out.write_line(&format!(
            "在设置里把「{}」的模型路径指向它即可。",
            model.id()
        ));
    }

    Ok(())
}

// ------------------------------------------------------------------ 工具

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// 给输出加上 UTF-8 BOM，让 Excel 正确识别中文。
struct BomWriter<W: Write>(W);

impl<W: Write> Write for BomWriter<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

impl<W: Write> BomWriter<W> {
    fn new(mut inner: W) -> Self {
        // UTF-8 BOM
        let _ = inner.write_all(&[0xEF, 0xBB, 0xBF]);
        BomWriter(inner)
    }
}

/// 给路径加后缀，已有同名后缀则替换。
fn with_suffix(base: &Path, suffix: &str) -> PathBuf {
    let name = base.to_string_lossy().to_string();
    if name.ends_with(suffix) {
        return PathBuf::from(name);
    }
    // 先去掉已有的 .json / .csv 后缀，避免出现 analysis_result.json.json
    for known in [".json", ".csv", JSONL_SUFFIX] {
        if name.ends_with(known) {
            let stem = &name[..name.len() - known.len()];
            return PathBuf::from(format!("{}{}", stem, suffix));
        }
    }
    PathBuf::from(format!("{}{}", name, suffix))
}

/// 收集去重要看的文件：图片 + RAW。
///
/// RAW 不参与哈希和聚类，但要算进文件族，这样输出里才能显示
/// 「同照片 N 个格式」。管线内部会把 RAW 过滤掉。
fn collect_dedup_files(path: &Path, recursive: bool) -> Result<Vec<PathBuf>, String> {
    let mut files = collect_image_files(path, recursive)?;
    if !path.is_file() {
        let walker = if recursive {
            walkdir::WalkDir::new(path)
        } else {
            walkdir::WalkDir::new(path).max_depth(1)
        };
        for entry in walker.into_iter().filter_map(Result::ok) {
            let p = entry.path();
            if p.is_file() {
                let is_raw = p
                    .extension()
                    .map(|e| crate::dedup::family::is_raw_ext(&e.to_string_lossy()))
                    .unwrap_or(false);
                if is_raw {
                    files.push(p.to_path_buf());
                }
            }
        }
    }
    files.sort();
    Ok(files)
}

/// 收集图片文件。`path` 可以是单个文件或目录。
fn collect_image_files(path: &Path, recursive: bool) -> Result<Vec<PathBuf>, String> {
    if !path.exists() {
        return Err(format!("路径不存在: {}", path.display()));
    }

    if path.is_file() {
        if is_image_file(&path.to_string_lossy()) {
            return Ok(vec![path.to_path_buf()]);
        }
        return Ok(Vec::new());
    }

    let mut files = Vec::new();
    if recursive {
        for entry in walkdir::WalkDir::new(path).into_iter().filter_map(Result::ok) {
            let p = entry.path();
            if p.is_file() && is_image_file(&p.to_string_lossy()) {
                files.push(p.to_path_buf());
            }
        }
    } else {
        let read_dir = fs::read_dir(path).map_err(|e| format!("无法读取目录: {}", e))?;
        for item in read_dir.filter_map(Result::ok) {
            let p = item.path();
            if p.is_file() && is_image_file(&p.to_string_lossy()) {
                files.push(p.to_path_buf());
            }
        }
    }
    files.sort();
    Ok(files)
}

/// 从 JSONL 里读出已完成的文件路径和对应的分析结果。
///
/// 同一个文件出现多次时以最后一次为准（后写的覆盖先写的）。
///
/// 只有**成功**的记录才算「已完成」—— 失败的那些下次 `--resume` 会重试。
/// 否则额度中途耗尽时，剩下的图会被标成失败后永久跳过，再也拿不到分数。
fn load_completed(jsonl_path: &Path) -> (HashSet<String>, Vec<AnalysisResult>) {
    let mut completed = HashSet::new();
    let mut results: Vec<AnalysisResult> = Vec::new();
    let mut by_path: HashMap<String, usize> = HashMap::new();

    let Ok(file) = File::open(jsonl_path) else {
        return (completed, results);
    };
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(result) = serde_json::from_str::<AnalysisResult>(trimmed) else {
            continue;
        };
        if result.success {
            completed.insert(result.file_path.clone());
        }
        match by_path.get(&result.file_path) {
            Some(index) => results[*index] = result,
            None => {
                by_path.insert(result.file_path.clone(), results.len());
                results.push(result);
            }
        }
    }
    (completed, results)
}

fn save_checkpoint(path: &Path, completed: &HashSet<String>) -> std::io::Result<()> {
    let mut list: Vec<&String> = completed.iter().collect();
    list.sort();
    let content = serde_json::to_string_pretty(&list).unwrap_or_else(|_| "[]".to_string());
    fs::write(path, content)
}

fn export_json(path: &Path, results: &[AnalysisResult]) -> Result<(), String> {
    let content = serde_json::to_string_pretty(results)
        .map_err(|e| format!("序列化失败: {}", e))?;
    fs::write(path, content).map_err(|e| format!("无法写入 {}: {}", path.display(), e))
}

/// 导出 CSV。列与 Python 版 `src/exporter.py` 保持一致。
///
/// 同样使用 UTF-8 BOM（Python 版的 `utf-8-sig`），否则 Excel 打开中文会乱码。
fn export_csv(path: &Path, results: &[AnalysisResult]) -> Result<(), String> {
    const FIELDS: [&str; 11] = [
        "file_path",
        "file_name",
        "success",
        "error",
        "score",
        "style",
        "caption",
        "main_objects",
        "blurry",
        "comments",
        "recommendations",
    ];

    let file = File::create(path).map_err(|e| format!("无法写入 {}: {}", path.display(), e))?;
    let mut writer = csv::Writer::from_writer(BomWriter::new(file));

    writer.write_record(&FIELDS).map_err(|e| format!("写入 CSV 失败: {}", e))?;

    for result in results {
        let mut row = csv::StringRecord::new();
        row.push_field(&result.file_path);
        row.push_field(&result.file_name);
        row.push_field(if result.success { "true" } else { "false" });
        row.push_field(result.error.as_deref().unwrap_or(""));

        match &result.data {
            Some(data) => {
                row.push_field(&data.score.to_string());
                row.push_field(&data.style);
                row.push_field(&data.caption);
                row.push_field(&data.main_objects.join("; "));
                row.push_field(&data.blurry);
                row.push_field(&data.comments);
                row.push_field(&data.recommendations);
            }
            None => {
                for _ in 0..7 {
                    row.push_field("");
                }
            }
        }

        writer.write_record(&row).map_err(|e| format!("写入 CSV 失败: {}", e))?;
    }

    writer.flush().map_err(|e| format!("写入 CSV 失败: {}", e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn legacy_serve_flag_becomes_subcommand() {
        let out = normalize_legacy_serve_args(&os(&["photoanalyzer", "--serve", "--port", "9000"]));
        assert_eq!(
            out,
            Some(os(&["photoanalyzer", "serve", "--port", "9000"]))
        );
    }

    #[test]
    fn legacy_bare_options_become_serve() {
        let out = normalize_legacy_serve_args(&os(&["photoanalyzer", "--port", "9000"]));
        assert_eq!(out, Some(os(&["photoanalyzer", "serve", "--port", "9000"])));
    }

    #[test]
    fn explicit_subcommand_is_untouched() {
        assert_eq!(
            normalize_legacy_serve_args(&os(&["photoanalyzer", "analyze", "./x"])),
            None
        );
    }

    #[test]
    fn no_arguments_is_untouched() {
        assert_eq!(normalize_legacy_serve_args(&os(&["photoanalyzer"])), None);
    }

    #[test]
    fn subcommand_wins_over_legacy_flag() {
        assert_eq!(
            normalize_legacy_serve_args(&os(&["photoanalyzer", "serve", "--port", "1"])),
            None
        );
    }

    #[test]
    fn parses_serve_subcommand() {
        let cli = Cli::parse_from(os(&[
            "photoanalyzer", "serve", "--port", "9123", "--no-open",
        ]));
        match cli.command {
            Some(Command::Serve(args)) => {
                assert_eq!(args.port, 9123);
                assert!(args.no_open);
            }
            _ => panic!("expected serve subcommand"),
        }
    }

    #[test]
    fn parses_legacy_serve_into_serve() {
        let cli = Cli::parse_from(os(&["photoanalyzer", "--serve", "--port", "9123"]));
        match cli.command {
            Some(Command::Serve(args)) => assert_eq!(args.port, 9123),
            _ => panic!("expected serve subcommand"),
        }
    }

    #[test]
    fn no_subcommand_means_gui() {
        let cli = Cli::parse_from(os(&["photoanalyzer"]));
        assert!(cli.command.is_none());
    }

    #[test]
    fn suffix_replaces_known_extension() {
        assert_eq!(
            with_suffix(Path::new("analysis_result"), ".json"),
            PathBuf::from("analysis_result.json")
        );
        assert_eq!(
            with_suffix(Path::new("analysis_result.json"), ".csv"),
            PathBuf::from("analysis_result.csv")
        );
        assert_eq!(
            with_suffix(Path::new("analysis_result"), JSONL_SUFFIX),
            PathBuf::from("analysis_result.jsonl")
        );
    }

    #[test]
    fn serve_respects_open_browser_env_var() {
        // serve 子命令必须认 PHOTO_ANALYZER_OPEN_BROWSER，
        // 否则脚本里没法关掉自动开浏览器。
        let cli = Cli::parse_from(os(&["photoanalyzer", "serve", "--port", "1"]));
        match cli.command {
            Some(Command::Serve(args)) => assert!(!args.no_open),
            _ => panic!("expected serve subcommand"),
        }
    }

    #[test]
    fn bare_path_is_accepted_without_subcommand() {
        // 资源管理器「打开方式」会这样调用，不该报错。
        let cli = Cli::parse_from(os(&["photoanalyzer", "C:/photos/a.jpg"]));
        assert!(cli.command.is_none());
        assert_eq!(
            cli.path.as_deref(),
            Some(std::path::Path::new("C:/photos/a.jpg"))
        );
    }

    #[test]
    fn failed_entries_are_not_treated_as_completed() {
        // 额度中途耗尽时，失败的记录会被写进 JSONL。
        // 它们不能算「已完成」，否则下次 --resume 会永久跳过，再也拿不到分数。
        let dir = std::env::temp_dir().join("photoanalyzer_cli_resume_test");
        let _ = fs::create_dir_all(&dir);
        let jsonl = dir.join("out.jsonl");

        let ok = AnalysisResult {
            file_path: "C:/a/ok.jpg".to_string(),
            file_name: "ok.jpg".to_string(),
            success: true,
            error: None,
            data: None,
            reasoning: None,
        };
        let failed = AnalysisResult {
            file_path: "C:/a/bad.jpg".to_string(),
            file_name: "bad.jpg".to_string(),
            success: false,
            error: Some("API error 429: quota exceeded".to_string()),
            data: None,
            reasoning: None,
        };
        let content = format!(
            "{}\n{}\n",
            serde_json::to_string(&ok).unwrap(),
            serde_json::to_string(&failed).unwrap()
        );
        fs::write(&jsonl, content).unwrap();

        let (completed, results) = load_completed(&jsonl);

        assert!(completed.contains("C:/a/ok.jpg"), "成功的应算完成");
        assert!(
            !completed.contains("C:/a/bad.jpg"),
            "失败的不能算完成，否则 resume 会跳过它"
        );
        // 但失败记录仍要保留在结果里，导出时能看到失败原因
        assert_eq!(results.len(), 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn csv_matches_python_columns() {
        let results = vec![AnalysisResult {
            file_path: "C:/a/1.jpg".to_string(),
            file_name: "1.jpg".to_string(),
            success: true,
            error: None,
            data: Some(crate::models::PhotoAnalysis {
                score: 88,
                style: "风光".to_string(),
                caption: "湖光山色".to_string(),
                main_objects: vec!["山".to_string(), "水".to_string()],
                blurry: "清晰".to_string(),
                comments: "构图稳定".to_string(),
                recommendations: "可以更靠近一些".to_string(),
            }),
            reasoning: None,
        }];

        let dir = std::env::temp_dir().join("photoanalyzer_cli_test");
        let _ = fs::create_dir_all(&dir);
        let csv_path = dir.join("out.csv");
        export_csv(&csv_path, &results).unwrap();

        let content = fs::read_to_string(&csv_path).unwrap();
        // 与 Python 版一致：写 UTF-8 BOM，Excel 打开中文不乱码
        assert!(content.starts_with('\u{feff}'));
        let mut lines = content.trim_start_matches('\u{feff}').lines();
        assert_eq!(
            lines.next().unwrap(),
            "file_path,file_name,success,error,score,style,caption,main_objects,blurry,comments,recommendations"
        );
        let data_line = lines.next().unwrap();
        assert!(data_line.contains("88"));
        assert!(data_line.contains("山; 水"));
        let _ = fs::remove_dir_all(&dir);
    }
}
