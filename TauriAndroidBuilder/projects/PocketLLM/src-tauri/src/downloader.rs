//! ModelScope GGUF 下载器。
//!
//! - 直链: `GET /models/{repo}/resolve/master/{file}` 匿名 302 → cdn-lfs-cn（auth_key 时效签名）
//! - 续传: `.part` 文件 + `Range: bytes={offset}-`（CDN 支持 206）；遇 403 视为签名过期重试
//! - 校验: 列文件 API 拿 Size/Sha256，完成后流式比对；不符即删 .part
//! - 原则: 只把 resolve URL 当作可重建资源，从不持久化 CDN URL

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::ipc::Channel;

const FILES_API: &str = "https://modelscope.cn/api/v1/models/{repo}/repo/files?Revision=master";
const RESOLVE_URL: &str = "https://modelscope.cn/models/{repo}/resolve/master/{file}";
const CHUNK: usize = 1024 * 1024;
const PROGRESS_EVERY: u64 = 4 * 1024 * 1024;
const AUTH_RETRIES: usize = 3;

#[derive(Debug, Clone, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "event",
    content = "data"
)]
pub enum DownloadEvent {
    Started { total: u64, resume_from: u64 },
    Progress { downloaded: u64, total: u64 },
    Verifying { downloaded: u64 },
    Done { path: String },
    Failed { message: String },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteFile {
    pub name: String,
    pub size_bytes: u64,
}

fn client() -> Result<reqwest::blocking::Client, String> {
    // 不要设置整体 timeout：大文件 body 读取会被它掐断；只限连接超时
    reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())
}

/// 大小写不敏感地取 JSON 字段（ModelScope 返回 PascalCase，字段名不做硬编码假设）
fn jget<'a>(v: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
    if let Some(x) = v.get(key) {
        return Some(x);
    }
    v.as_object()?.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}

/// 列出仓库里的 .gguf 文件（自定义下载模式用）
pub fn list_gguf_files(repo_id: &str) -> Result<Vec<RemoteFile>, String> {
    let v: serde_json::Value = client()?
        .get(FILES_API.replace("{repo}", repo_id))
        .send()
        .map_err(|e| format!("连接 ModelScope 失败: {e}"))?
        .json()
        .map_err(|e| format!("解析列文件响应失败: {e}"))?;
    let files = jget(&v, "Data")
        .and_then(|d| jget(d, "Files"))
        .and_then(|f| f.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for f in files {
        let name = jget(&f, "Name").and_then(|x| x.as_str()).unwrap_or("");
        if name.to_ascii_lowercase().ends_with(".gguf") {
            out.push(RemoteFile {
                name: name.to_string(),
                size_bytes: jget(&f, "Size").and_then(|x| x.as_u64()).unwrap_or(0),
            });
        }
    }
    out.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    Ok(out)
}

/// (total, sha256)；API 不可达/字段缺失时优雅降级为 (None, None)
fn fetch_meta_lenient(repo_id: &str, file: &str) -> (Option<u64>, Option<String>) {
    let Ok(http) = client() else {
        return (None, None);
    };
    let Ok(resp) = http
        .get(FILES_API.replace("{repo}", repo_id))
        .timeout(Duration::from_secs(30))
        .send()
    else {
        return (None, None);
    };
    let Ok(v) = resp.json::<serde_json::Value>() else {
        return (None, None);
    };
    let Some(files) = jget(&v, "Data")
        .and_then(|d| jget(d, "Files"))
        .and_then(|f| f.as_array())
    else {
        return (None, None);
    };
    for f in files {
        let name = jget(f, "Name").and_then(|x| x.as_str()).unwrap_or("");
        if name == file {
            return (
                jget(f, "Size").and_then(|x| x.as_u64()),
                jget(f, "Sha256").and_then(|x| x.as_str()).map(str::to_string),
            );
        }
    }
    (None, None)
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// 阻塞式下载 + 续传 + 校验；在 spawn_blocking 中调用
pub fn download(
    repo_id: &str,
    file: &str,
    dest: &PathBuf,
    chan: &Channel<DownloadEvent>,
) -> Result<(), String> {
    let http = client()?;
    let (total, expected_sha) = fetch_meta_lenient(repo_id, file);
    let url = RESOLVE_URL
        .replace("{repo}", repo_id)
        .replace("{file}", file);
    let part = dest.with_extension("gguf.part");

    let mut offset = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if let Some(total) = total {
        if offset > total {
            fs::remove_file(&part).ok();
            offset = 0;
        }
    }
    chan.send(DownloadEvent::Started {
        total: total.unwrap_or(0),
        resume_from: offset,
    })
    .ok();

    let mut last_progress = offset;
    let mut renewed = 0usize;
    let mut result = Ok(());
    loop {
        let mut req = http.get(&url);
        if offset > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={offset}-"));
        }
        let mut resp = match req.send() {
            Ok(r) => r,
            Err(e) => {
                result = Err(format!("连接失败: {e}"));
                break;
            }
        };
        match resp.status().as_u16() {
            // 206: 从 offset 续传（append）；200: 服务端不支持 Range, 从头下载
            206 | 200 => {
                if resp.status().as_u16() == 200 {
                    offset = 0;
                    fs::remove_file(&part).ok();
                }
                let mut f = if offset > 0 {
                    OpenOptions::new().create(true).append(true).open(&part)
                } else {
                    File::create(&part)
                }
                .map_err(|e| format!("写文件失败: {e}"))?;
                let mut buf = vec![0u8; CHUNK];
                loop {
                    match resp.read(&mut buf) {
                        Ok(0) => break, // 本轮 EOF
                        Ok(n) => {
                            if f.write_all(&buf[..n]).is_err() {
                                result = Err("磁盘写入失败（存储空间不足？）".into());
                                break;
                            }
                            offset += n as u64;
                            if offset - last_progress >= PROGRESS_EVERY {
                                last_progress = offset;
                                chan.send(DownloadEvent::Progress {
                                    downloaded: offset,
                                    total: total.unwrap_or(0),
                                })
                                .ok();
                            }
                        }
                        Err(e) => {
                            // 网络中断: 保留 .part, 由上层 size 校验/下次续传兜底
                            result = Err(format!("下载中断（已保留进度，重试可续传）: {e}"));
                            break;
                        }
                    }
                }
                break;
            }
            // auth_key 签名过期: 重新 GET resolve（302 会带来新签名）
            403 if renewed < AUTH_RETRIES => {
                renewed += 1;
                std::thread::sleep(Duration::from_secs(1));
            }
            416 => break, // 已下载完整（Range 越界）→ 直接进入校验
            status => {
                result = Err(format!("ModelScope 返回 HTTP {status}"));
                break;
            }
        }
    }
    if let Err(e) = result {
        chan.send(DownloadEvent::Failed { message: e.clone() }).ok();
        return Err(e);
    }

    // 大小校验
    let downloaded = fs::metadata(&part).map_err(|e| format!("读取 .part 失败: {e}"))?.len();
    if let Some(total) = total {
        if downloaded != total {
            return Err(format!(
                "下载不完整: {downloaded} / {total} 字节（保留进度，重试可续传）"
            ));
        }
    }

    // sha256 校验
    chan.send(DownloadEvent::Verifying { downloaded }).ok();
    let actual = sha256_file(&part)?;
    if let Some(expected) = &expected_sha {
        if !expected.eq_ignore_ascii_case(&actual) {
            fs::remove_file(&part).ok();
            return Err("sha256 校验失败：文件损坏已删除，请重试下载".into());
        }
    }

    fs::rename(&part, dest).map_err(|e| format!("落盘失败: {e}"))?;
    chan.send(DownloadEvent::Done {
        path: dest.display().to_string(),
    })
    .ok();
    Ok(())
}
