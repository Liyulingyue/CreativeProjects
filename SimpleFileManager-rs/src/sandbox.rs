use crate::error::{AppError, AppResult};
use crate::permissions::{Grants, Mode};
use crate::util::resolve_under_root;
use serde_json::{json, Value};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

const MAX_OUTPUT_BYTES: usize = 64 * 1024;
const DEFAULT_TIMEOUT_SECS: u64 = 30;
const MAX_TIMEOUT_SECS: u64 = 120;

async fn bwrap_available() -> bool {
    Command::new("bwrap")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .map(|status| status.success())
        .unwrap_or(false)
}

/// The mounts that make up what the command can see of the netdisk.
///
/// The root comes first: bound read-write when the caller may have
/// everything, and a tmpfs when the caller may have nothing by
/// default.  Then every path a rule speaks of, shallowest first, so
/// that a deeper path lands on top of the shallower one it belongs
/// under -- a rule about a folder inside a folder that is not visible
/// still has to be able to open that inner one up.
///
/// A path that is not to be seen gets a tmpfs laid over it: an empty
/// directory of the right shape, with nothing in it.  A path that may
/// only be read is mounted read-only afterwards, when the mounts are
/// all in place.
fn storage_mounts(root_path: &Path, manager_rel: Option<&str>, view: &Grants) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();

    if view.root_mode == Mode::None {
        // The caller sees nothing by default: the root is an empty
        // directory, and only what it was given is put into it.
        args.push("--tmpfs".into());
        args.push("/storage".into());
    } else {
        args.push("--bind".into());
        args.push(root_path.to_string_lossy().to_string());
        args.push("/storage".into());
    }

    // The manager directory holds the databases and the settings.  It
    // is never to be seen, wherever it sits: inside the root it gets a
    // tmpfs laid over it, outside it there is nothing to do.
    let mut plan: Vec<(String, Mode)> = view
        .paths
        .iter()
        .map(|(path, mode)| (path.clone(), *mode))
        .collect();
    if let Some(rel) = manager_rel {
        let rel = rel.trim_matches('/').to_string();
        if !rel.is_empty() && !plan.iter().any(|(path, _)| path == &rel) {
            plan.push((rel, Mode::None));
        }
    }
    plan.sort_by_key(|(path, _)| Grants::depth(path));

    let mut read_only: Vec<String> = Vec::new();
    for (path, mode) in plan {
        if path.is_empty() {
            continue;
        }
        let target = format!("/storage/{}", path);
        if mode == Mode::None {
            // Not to be seen: an empty directory of the right shape.
            args.push("--tmpfs".into());
            args.push(target);
            continue;
        }
        let host = crate::util::key_to_path(root_path, &path);
        if !host.exists() {
            continue;
        }
        args.push("--bind".into());
        args.push(host.to_string_lossy().to_string());
        args.push(target.clone());
        if mode == Mode::Read {
            read_only.push(target);
        }
    }

    // Read-only where the caller may only read.  This comes last: the
    // mounts have to be in place before a mount can be made read-only.
    for target in read_only {
        args.push("--remount-ro".into());
        args.push(target);
    }

    args
}

fn capped(data: &[u8]) -> (String, bool) {
    if data.len() > MAX_OUTPUT_BYTES {
        (
            String::from_utf8_lossy(&data[..MAX_OUTPUT_BYTES]).to_string(),
            true,
        )
    } else {
        (String::from_utf8_lossy(data).to_string(), false)
    }
}

/// Run one shell command inside bubblewrap.
///
/// The sandbox has:
/// - the storage root read-write
/// - the manager directory (databases, auth, settings) replaced by tmpfs
/// - skills mounted read-only at /skills
/// - no network
/// - a clean environment
/// - wall-clock, CPU, file-size and address-space limits
///
/// What it shows of the netdisk is what the caller may see.  A caller
/// with no rules sees the whole root; a caller with rules sees the
/// root with the paths it may not have taken away, and the paths it
/// may only read mounted read-only.  That is what makes it safe to
/// hand the sandbox to a key at all: without it the sandbox would be
/// the way around the rules rather than a place to work in them.
pub async fn run_command(
    storage_root: &Path,
    data_dir: &Path,
    command: &str,
    cwd: &str,
    timeout_secs: u64,
    view: &Grants,
) -> AppResult<Value> {
    let command = command.trim();
    if command.is_empty() {
        return Err(AppError::BadRequest("命令不能为空".into()));
    }
    if command.chars().count() > 8000 {
        return Err(AppError::BadRequest("命令过长".into()));
    }
    if !bwrap_available().await {
        return Err(AppError::ServiceUnavailable(
            "服务端没有 bubblewrap，无法安全执行命令".into(),
        ));
    }

    let cwd_path = resolve_under_root(storage_root, if cwd.trim().is_empty() { "/" } else { cwd })?;
    if !cwd_path.is_dir() {
        return Err(AppError::BadRequest("工作目录不存在".into()));
    }
    if cwd_path.starts_with(data_dir) {
        return Err(AppError::Forbidden("不能在系统管理目录中执行命令".into()));
    }

    let timeout = timeout_secs.clamp(1, MAX_TIMEOUT_SECS);
    let skills_dir = data_dir.join("skills");
    let _ = std::fs::create_dir_all(&skills_dir);
    let root_path = storage_root
        .canonicalize()
        .unwrap_or_else(|_| storage_root.to_path_buf());
    let data_path = data_dir
        .canonicalize()
        .unwrap_or_else(|_| data_dir.to_path_buf());
    let relative_cwd = cwd_path
        .strip_prefix(&root_path)
        .unwrap_or(std::path::Path::new(""));
    let cwd_string = if relative_cwd.as_os_str().is_empty() {
        "/storage".to_string()
    } else {
        format!(
            "/storage/{}",
            relative_cwd.to_string_lossy().replace('\\', "/")
        )
    };
    let data_relative = data_path.strip_prefix(&root_path).ok().map(|p| p.to_string_lossy().to_string());
    // The manager directory holds the databases and the settings, and a
    // command must not see them.  When it sits inside the storage root
    // it is hidden with a tmpfs laid over it.  When SFM_DATA_DIR points
    // somewhere else -- which is the whole point of separating the two
    // -- there is nothing to hide: the sandbox only mounts the storage
    // root, and the manager directory is not under it.
    let manager_rel = data_relative
        .as_deref()
        .map(|rel| rel.to_string())
        .filter(|rel| !rel.is_empty());
    let skills = skills_dir.to_string_lossy().to_string();
    let wrapped = format!(
        "ulimit -v 4194304 2>/dev/null || true; \
         ulimit -f 8388608 2>/dev/null || true; \
         ulimit -t {} 2>/dev/null || true; \
         {}",
        timeout + 5,
        command
    );

    let mut args: Vec<String> = vec![
        "--die-with-parent".into(),
        "--unshare-all".into(),
        "--new-session".into(),
        "--ro-bind".into(),
        "/usr".into(),
        "/usr".into(),
        "--ro-bind".into(),
        "/bin".into(),
        "/bin".into(),
        "--ro-bind".into(),
        "/sbin".into(),
        "/sbin".into(),
        "--ro-bind".into(),
        "/lib".into(),
        "/lib".into(),
        "--ro-bind".into(),
        "/lib64".into(),
        "/lib64".into(),
        "--ro-bind".into(),
        "/etc".into(),
        "/etc".into(),
        "--ro-bind".into(),
        skills,
        "/skills".into(),
    ];
    args.extend(storage_mounts(&root_path, manager_rel.as_deref(), view));
    args.extend([
        "--proc".into(),
        "/proc".into(),
        "--dev".into(),
        "/dev".into(),
        "--tmpfs".into(),
        "/tmp".into(),
        "--chdir".into(),
        cwd_string.clone(),
        "--clearenv".into(),
        "--setenv".into(),
        "PATH".into(),
        "/usr/local/bin:/usr/bin:/bin".into(),
        "--setenv".into(),
        "HOME".into(),
        "/tmp".into(),
        "--setenv".into(),
        "LANG".into(),
        "C.UTF-8".into(),
        "--setenv".into(),
        "TERM".into(),
        "dumb".into(),
        "--setenv".into(),
        "TMPDIR".into(),
        "/tmp".into(),
        "--".into(),
        "/bin/bash".into(),
        "-lc".into(),
        wrapped,
    ]);
    args.shrink_to_fit();


    // bubblewrap becomes pid 1 inside the sandbox's own pid namespace, so
    // its environment is readable from there as /proc/1/environ.  It would
    // otherwise inherit the server's environment, which holds the API keys.
    // The command inside the sandbox gets its environment from --setenv,
    // so nothing is lost by starting bwrap with nothing at all.
    let child = Command::new("bwrap")
        .args(&args)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| AppError::ServiceUnavailable(format!("启动沙箱失败：{e}")))?;

    let output = tokio::time::timeout(Duration::from_secs(timeout), child.wait_with_output()).await;
    match output {
        Ok(Ok(output)) => {
            let (stdout, out_truncated) = capped(&output.stdout);
            let (stderr, err_truncated) = capped(&output.stderr);
            Ok(json!({
                "stdout": stdout,
                "stderr": stderr,
                "exit_code": output.status.code(),
                "success": output.status.success(),
                "truncated": out_truncated || err_truncated,
                "cwd": cwd_string,
                "command": command,
            }))
        }
        Ok(Err(e)) => Err(AppError::ServiceUnavailable(format!("执行命令失败：{e}"))),
        Err(_) => Ok(json!({
            "stdout": "",
            "stderr": format!("命令超过 {timeout} 秒，已被终止"),
            "exit_code": Value::Null,
            "success": false,
            "truncated": false,
            "cwd": cwd_path.to_string_lossy(),
            "command": command,
        })),
    }
}

pub fn default_timeout() -> u64 {
    DEFAULT_TIMEOUT_SECS
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn echo_runs_inside_the_sandbox() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        let data = root.join(".simplefilemanager");
        std::fs::create_dir_all(&data).unwrap();
        let out = run_command(&root, &data, "echo sandbox-ok", "", 10)
            .await
            .expect("sandbox should run");
        assert_eq!(out.get("exit_code").and_then(|v| v.as_i64()), Some(0));
        assert!(out
            .get("stdout")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .contains("sandbox-ok"));

        let hidden = run_command(
            &root,
            &data,
            "test -z \"$(ls -A /storage/.simplefilemanager)\" && echo hidden",
            "",
            10,
        )
        .await
        .expect("sandbox should run");
        assert_eq!(hidden.get("exit_code").and_then(|v| v.as_i64()), Some(0));
        assert!(hidden
            .get("stdout")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .contains("hidden"));
    }

    /// The sandbox must show the caller only what the caller may see.
    ///
    /// A folder the caller may not see is an empty directory of the
    /// right shape: the path is there, and nothing is in it.  A folder
    /// the caller may only read is mounted read-only.
    #[tokio::test]
    async fn the_sandbox_is_narrowed_to_the_callers_view() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        let data = dir.path().join("data");
        std::fs::create_dir_all(root.join("open")).unwrap();
        std::fs::create_dir_all(root.join("secret")).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(root.join("open").join("note.txt"), b"visible").unwrap();
        std::fs::write(root.join("secret").join("key.txt"), b"hidden").unwrap();

        let view = crate::permissions::Grants {
            root_mode: Mode::Write,
            paths: vec![
                ("secret".into(), Mode::None),
                ("open".into(), Mode::Read),
            ],
        };

        // The folder that may not be seen is there, and is empty.
        let out = run_command(
            &root,
            &data,
            "test -z \"$(ls -A /storage/secret)\" && echo empty",
            "",
            10,
            &view,
        )
        .await
        .expect("sandbox should run");
        assert_eq!(out.get("exit_code").and_then(|v| v.as_i64()), Some(0));
        assert!(out
            .get("stdout")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .contains("empty"));

        // The folder that may only be read cannot be written to.
        let out = run_command(
            &root,
            &data,
            "touch /storage/open/new.txt 2>/dev/null && echo wrote || echo readonly",
            "",
            10,
            &view,
        )
        .await
        .expect("sandbox should run");
        assert!(out
            .get("stdout")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .contains("readonly"));

        // The file in it can still be read.
        let out = run_command(
            &root,
            &data,
            "cat /storage/open/note.txt",
            "",
            10,
            &view,
        )
        .await
        .expect("sandbox should run");
        assert!(out
            .get("stdout")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .contains("visible"));
    }

    /// A key that sees nothing by default sees nothing in the sandbox
    /// either: the root is empty and only what it was given is in it.
    #[tokio::test]
    async fn a_whitelist_sandbox_holds_only_what_was_granted() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        let data = dir.path().join("data");
        std::fs::create_dir_all(root.join("mine")).unwrap();
        std::fs::create_dir_all(root.join("theirs")).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(root.join("mine").join("a.txt"), b"mine").unwrap();
        std::fs::write(root.join("theirs").join("b.txt"), b"theirs").unwrap();

        let view = crate::permissions::Grants {
            root_mode: Mode::None,
            paths: vec![("mine".into(), Mode::Write)],
        };

        let out = run_command(
            &root,
            &data,
            "ls -A /storage",
            "",
            10,
            &view,
        )
        .await
        .expect("sandbox should run");
        let listed = out.get("stdout").and_then(|v| v.as_str()).unwrap_or("");
        assert!(listed.contains("mine"), "the granted folder should be there");
        assert!(!listed.contains("theirs"), "the other folder should not be");
    }

    /// The sandbox must not be able to read the server's own environment.
    ///
    /// bubblewrap becomes pid 1 inside the sandbox, so whatever environment
    /// it starts with is readable at /proc/1/environ.  That environment
    /// holds the API keys, so it has to start out empty.
    #[tokio::test]
    async fn the_sandbox_cannot_read_the_servers_environment() {
        // A key only this test knows about.
        std::env::set_var("SFM_TEST_SECRET", "s3cret-value");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        let data = root.join(".simplefilemanager");
        std::fs::create_dir_all(&data).unwrap();

        let out = run_command(
            &root,
            &data,
            "cat /proc/1/environ | tr '\\0' '\\n' | grep -c SFM_TEST_SECRET || true",
            "",
            10,
        )
        .await
        .expect("sandbox should run");
        assert_eq!(out.get("exit_code").and_then(|v| v.as_i64()), Some(0));
        assert_eq!(
            out.get("stdout").and_then(|v| v.as_str()).unwrap_or("").trim(),
            "0",
            "the sandbox could read the server's environment"
        );
        std::env::remove_var("SFM_TEST_SECRET");
    }
}
