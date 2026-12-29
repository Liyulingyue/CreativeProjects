//! The cold backup: a copy of the netdisk on another disk.
//!
//! A cold backup is the same files, the same names and the same times,
//! on a disk that is not the disk the netdisk lives on.  It is made
//! now and then -- every few weeks, or by hand -- so that a disk that
//! dies takes nothing with it.
//!
//! Three things are worth keeping, and they are three places:
//!
//! - the files the users put in the netdisk (the storage root);
//! - the service's own bookkeeping (the manager directory: the
//!   accounts, the settings, the index);
//! - and the rest -- the trash, the old versions -- which live inside
//!   the storage root and so come along with it.  There is nothing
//!   else to copy.
//!
//! The copy is incremental: a file whose size and time already match
//! is left alone.  The target is a mirror: what is not in the source
//! any more is removed from the target, so that the two agree.
//!
//! Three things keep the mirror from eating things it should not:
//!
//! - the target is a directory of its own, and only the two
//!   subdirectories this service creates inside it are ever deleted
//!   from; nothing else in the target is touched;
//! - nothing is deleted unless the source was read from end to end
//!   without a single error -- half a tree is not a mirror;
//! - and the target cannot be inside the source, nor the source
//!   inside the target, which is what would make the copy eat itself.

use crate::error::AppResult;
use crate::models::{
    BackupCoverage, BackupDirStatus, BackupPathStatus, BackupReport, ColdBackupStatus, Settings,
};
use crate::state::AppState;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The file that says "this directory is a cold backup of a netdisk".
const MARKER: &str = ".sfm-cold-backup";
/// The version of the layout the marker describes.
const MARKER_VERSION: u32 = 1;
/// How far the times of two files may differ and still count as equal.
///
/// exFAT keeps the time of a file to the second and rounds it down to
/// an even one, so a file copied there and back is never quite the
/// same age as it was.  Without this slack every file would look
/// changed and every run would copy the whole netdisk again.
const MTIME_TOLERANCE: Duration = Duration::from_secs(2);

/// What the service remembers between two runs.
///
/// It is written next to the databases, so that a restart does not
/// make the service forget that it backed up a week ago and start
/// over with a hundred gigabytes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BackupRecord {
    /// When the last attempt was.
    #[serde(default)]
    pub last_run_epoch: i64,
    /// When the last attempt that worked was.
    #[serde(default)]
    pub last_success_epoch: i64,
    #[serde(default)]
    pub last_ok: bool,
    #[serde(default)]
    pub last_message: String,
    #[serde(default)]
    pub last_report: Option<BackupReport>,
}

/// The marker file's contents.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Marker {
    version: u32,
    created_at: i64,
    sources: Vec<String>,
    /// What the last run copied: "netdisk", "manager", or both.
    #[serde(default)]
    parts: Vec<String>,
}

/// One thing that is copied, and where it lands.
struct Source {
    /// What the label in the interface says this is.
    label: &'static str,
    /// Where the files are now.
    from: PathBuf,
    /// Where they go.
    to: PathBuf,
}

/// What this cold backup copies.
///
/// The netdisk files and the service's own bookkeeping are two
/// different things, and one of them is often enough: a hundred
/// gigabytes of files every month, or a few megabytes of accounts and
/// settings.
fn build_plan(
    target: &Path,
    storage_root: &Path,
    data_dir: &Path,
    want_data: bool,
    want_manager: bool,
    selection: Option<&[String]>,
    include_dirs: &[String],
    include_service_dirs: bool,
) -> Result<(Vec<Source>, &'static str, u64), String> {
    if !want_data && !want_manager {
        return Err("两样都没选，这一次冷备什么也不做".into());
    }
    let mut plan: Vec<Source> = Vec::new();
    // What this run covers, and how it is written down: "full" (the
    // whole netdisk), "listed" (the directories the administrator put
    // in the list) or "manual" (the folders picked for this run).
    let mut scope = "full";
    let mut scope_dirs = 1u64;

    if want_data {
        match selection {
            // A run may name a few folders instead of the whole
            // netdisk.  Each one becomes its own small mirror, so the
            // prune that follows only reaches inside what was picked.
            Some(paths) if !paths.is_empty() => {
                scope = "manual";
                scope_dirs = paths.len() as u64;
                for rel in paths {
                    let rel = rel.trim_matches('/');
                    plan.push(Source {
                        label: "网盘文件",
                        from: storage_root.join(rel),
                        to: target.join("netdisk").join(rel),
                    });
                }
            }
            _ => {
                let listed: Vec<String> = include_dirs
                    .iter()
                    .map(|d| d.trim().trim_matches('/').to_string())
                    .filter(|d| !d.is_empty())
                    .collect();
                if listed.is_empty() {
                    plan.push(Source {
                        label: "网盘文件",
                        from: storage_root.to_path_buf(),
                        to: target.join("netdisk"),
                    });
                } else {
                    // Only the directories on the list.  Each one is a
                    // mirror of its own, so the prune that follows
                    // reaches inside it and nowhere else.
                    scope = "listed";
                    scope_dirs = listed.len() as u64;
                    for rel in &listed {
                        plan.push(Source {
                            label: "网盘文件",
                            from: storage_root.join(rel),
                            to: target.join("netdisk").join(rel),
                        });
                    }
                    // The trash and the old versions are the way back
                    // from a mistake, so they come along unless the
                    // administrator says otherwise.
                    if include_service_dirs {
                        for special in [".trash", ".versions"] {
                            let from = storage_root.join(special);
                            if !from.is_dir() {
                                continue;
                            }
                            plan.push(Source {
                                label: "网盘文件",
                                from,
                                to: target.join("netdisk").join(special),
                            });
                        }
                    }
                }
            }
        }
    } else if selection.is_some_and(|paths| !paths.is_empty()) {
        return Err("这次没有选「网盘文件」，不能只挑文件夹冷备".into());
    }
    if want_manager {
        plan.push(Source {
            label: "管理数据",
            from: data_dir.to_path_buf(),
            to: target.join("manager"),
        });
    }
    Ok((plan, scope, scope_dirs))
}

/// The directories the cold backup covers, and what is under them.
///
/// A path is inside the scope when it is one of the listed
/// directories or is under one of them.  A listed directory that is
/// inside this path is the other way round: this path holds it.
fn scope_of(settings: &Settings, relative: &str) -> (bool, &'static str, Vec<String>, Vec<String>) {
    let listed: Vec<String> = settings
        .cold_backup_include_dirs
        .iter()
        .map(|d| d.trim().trim_matches('/').to_string())
        .filter(|d| !d.is_empty())
        .collect();
    if listed.is_empty() {
        return (true, "full", Vec::new(), Vec::new());
    }
    let inside: Vec<String> = listed
        .iter()
        .filter(|dir| relative == *dir || relative.starts_with(&format!("{dir}/")))
        .cloned()
        .collect();
    let holds: Vec<String> = listed
        .iter()
        .filter(|dir| dir.starts_with(&format!("{relative}/")))
        .cloned()
        .collect();
    (!inside.is_empty(), "listed", inside, holds)
}

/// The mirror of one tree.
struct Mirror<'a> {
    report: BackupReport,
    /// The paths of the source, relative to its root.  What is in the
    /// target and not in here is not in the source any more.
    seen: HashSet<PathBuf>,
    /// The first few errors, so that a failure can be said out loud
    /// instead of only counted.
    errors: Vec<String>,
    /// Whether the source was read from end to end.  A tree that was
    /// not read to the end is not mirrored, it is only added to.
    complete: bool,
    cancel: &'a AtomicBool,
    state: &'a crate::backup::BackupState,
}

impl<'a> Mirror<'a> {
    fn new(state: &'a crate::backup::BackupState, cancel: &'a AtomicBool) -> Self {
        Self {
            report: BackupReport::default(),
            seen: HashSet::new(),
            errors: Vec::new(),
            complete: true,
            cancel,
            state,
        }
    }

    fn note_error(&mut self, message: String) {
        self.report.errors += 1;
        if self.errors.len() < 10 {
            self.errors.push(message);
        }
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Copy one tree into the target, and make the target agree with
    /// it.
    fn run(
        &mut self,
        source: &Source,
        // `skip`: the files the source walk should not touch -- the
        // databases are snapshotted instead of copied.
        // `allow_delete`: whether the target may be cleaned up.  Only
        // a target that is known to be a cold backup of this service
        // is cleaned.
        skip: &dyn Fn(&Path) -> bool,
        allow_delete: bool,
    ) {
        if !source.from.is_dir() {
            self.note_error(format!(
                "{}：{} 不在（盘是不是没插上？）",
                source.label,
                source.from.display()
            ));
            self.complete = false;
            return;
        }
        if let Err(e) = std::fs::create_dir_all(&source.to) {
            self.note_error(format!("建不了 {}：{e}", source.to.display()));
            self.complete = false;
            return;
        }
        self.seen.clear();
        self.copy_tree(&source.from, &source.to, skip);
        if !self.complete {
            // The source was not read to the end, so what is in the
            // target may well be right.  Nothing is deleted.
            self.state.set_current(Some(format!(
                "{}：源目录没读完，这一轮不删任何东西",
                source.label
            )));
            return;
        }
        if allow_delete {
            self.prune(&source.to);
        }
    }

    /// Copy the files, and remember which ones there are.
    ///
    /// The paths that are remembered are the ones relative to the root
    /// of the tree: that is what says whether a file in the target
    /// still has a file in the source.
    fn copy_tree(&mut self, from: &Path, to: &Path, skip: &dyn Fn(&Path) -> bool) {
        let mut stack: Vec<(PathBuf, PathBuf, PathBuf)> =
            vec![(from.to_path_buf(), to.to_path_buf(), PathBuf::new())];
        while let Some((from_dir, to_dir, rel_dir)) = stack.pop() {
            if self.cancelled() {
                self.complete = false;
                return;
            }
            let entries = match std::fs::read_dir(&from_dir) {
                Ok(entries) => entries,
                Err(e) => {
                    self.note_error(format!("读不了 {}：{e}", from_dir.display()));
                    self.complete = false;
                    continue;
                }
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(kind) = entry.file_type() else { continue };
                let name = entry.file_name();
                let target = to_dir.join(&name);
                let rel = rel_dir.join(&name);
                if kind.is_dir() {
                    // A folder that is skipped is still seen: it is
                    // not in the source any more, it is just not this
                    // run's business.  Without this the prune would
                    // take it away.
                    self.seen.insert(rel.clone());
                    if skip(&path) {
                        continue;
                    }
                    if let Err(e) = std::fs::create_dir_all(&target) {
                        self.note_error(format!("建不了 {}：{e}", target.display()));
                        self.complete = false;
                        continue;
                    }
                    stack.push((path, target, rel));
                } else if kind.is_file() {
                    if skip(&path) {
                        // The databases are written again by a
                        // snapshot after the walk, so the prune must
                        // leave them alone.
                        self.seen.insert(rel);
                        continue;
                    }
                    if self.cancelled() {
                        self.complete = false;
                        return;
                    }
                    self.seen.insert(rel);
                    let meta = match entry.metadata() {
                        Ok(meta) => meta,
                        Err(e) => {
                            self.note_error(format!("读不了 {}：{e}", path.display()));
                            self.complete = false;
                            continue;
                        }
                    };
                    if !needs_copy(&meta, &target) {
                        self.report.skipped += 1;
                        continue;
                    }
                    self.state.set_current(Some(path.display().to_string()));
                    match copy_file(&path, &target, self.cancel) {
                        Ok(bytes) => {
                            self.report.copied += 1;
                            self.report.copied_bytes += bytes;
                        }
                        Err(e) => {
                            self.note_error(e);
                            self.complete = false;
                        }
                    }
                }
            }
        }
        self.state.set_current(None);
    }

    /// Remove from the target what is not in the source any more.
    fn prune(&mut self, to: &Path) {
        let mut files: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut dirs: Vec<(PathBuf, PathBuf)> = Vec::new();
        collect_entries(to, Path::new(""), &mut files, &mut dirs);
        for (file, rel) in files {
            if self.seen.contains(&rel) {
                continue;
            }
            match std::fs::remove_file(&file) {
                Ok(()) => self.report.deleted += 1,
                Err(e) => self.note_error(format!("删不掉 {}：{e}", file.display())),
            }
        }
        // The directories that are left are the ones the source still
        // has; the ones that are not are removed whole.
        for (dir, rel) in dirs.into_iter().rev() {
            if self.seen.contains(&rel) {
                continue;
            }
            match std::fs::remove_dir_all(&dir) {
                Ok(()) => self.report.deleted += 1,
                Err(e) => self.note_error(format!("删不掉 {}：{e}", dir.display())),
            }
        }
    }
}

/// Everything under a directory, so that the ones the source does not
/// have can be found.  The path that comes back is the one relative
/// to the root of the tree.
fn collect_entries(
    dir: &Path,
    rel: &Path,
    files: &mut Vec<(PathBuf, PathBuf)>,
    dirs: &mut Vec<(PathBuf, PathBuf)>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        let name = entry.file_name();
        let rel = rel.join(&name);
        if kind.is_dir() {
            dirs.push((path.clone(), rel.clone()));
            collect_entries(&path, &rel, files, dirs);
        } else {
            files.push((path, rel));
        }
    }
}

/// Whether the file in the target has to be written again.
///
/// The same size and (about) the same time means the same file: this
/// is the same rule rsync uses.
fn needs_copy(src: &std::fs::Metadata, dst: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(dst) else {
        return true;
    };
    if meta.len() != src.len() {
        return true;
    }
    match (src.modified(), meta.modified()) {
        (Ok(a), Ok(b)) => match (a.duration_since(UNIX_EPOCH), b.duration_since(UNIX_EPOCH)) {
            (Ok(x), Ok(y)) => x.abs_diff(y) > MTIME_TOLERANCE,
            _ => true,
        },
        _ => true,
    }
}

/// Copy a file, and keep its time.
///
/// The copy goes to a temporary name first and is then moved into
/// place, so that a backup that is interrupted halfway leaves the
/// old file alone instead of a half-written one.
///
/// The file is copied in pieces, and the cancel flag is looked at
/// between them: the netdisk holds archives of gigabytes, and a
/// backup that is told to stop should not carry on to the end of
/// one.
fn copy_file(src: &Path, dst: &Path, cancel: &AtomicBool) -> Result<u64, String> {
    if let Some(parent) = dst.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = temporary_path(dst);
    let _ = std::fs::remove_file(&tmp);

    let mut input = std::fs::File::open(src)
        .map_err(|e| format!("读不了 {}：{e}", src.display()))?;
    let mut output = std::fs::File::create(&tmp)
        .map_err(|e| format!("写不了 {}：{e}", tmp.display()))?;
    let mut buffer = vec![0u8; 1024 * 1024];
    let mut bytes = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = std::fs::remove_file(&tmp);
            return Err("冷备被取消了".into());
        }
        let read = input
            .read(&mut buffer)
            .map_err(|e| format!("读不了 {}：{e}", src.display()))?;
        if read == 0 {
            break;
        }
        output
            .write_all(&buffer[..read])
            .map_err(|e| format!("写不了 {}：{e}", tmp.display()))?;
        bytes += read as u64;
    }
    output
        .flush()
        .map_err(|e| format!("写不了 {}：{e}", tmp.display()))?;
    drop(output);

    keep_the_time(src, &tmp);
    std::fs::rename(&tmp, dst).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("写不到 {}：{e}", dst.display())
    })?;
    Ok(bytes)
}

/// Give the copy the time of the original.
///
/// Without this the next run would see a different time and copy the
/// same file again, forever.
fn keep_the_time(src: &Path, dst: &Path) {
    let Ok(meta) = std::fs::metadata(src) else {
        return;
    };
    let Ok(modified) = meta.modified() else {
        return;
    };
    if let Ok(file) = std::fs::File::options().write(true).open(dst) {
        let _ = file.set_times(std::fs::FileTimes::new().set_modified(modified));
    }
}

/// The name a file has while it is being written.
fn temporary_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    path.with_file_name(format!(".{name}.sfm-tmp"))
}

/// A snapshot of a SQLite database.
///
/// A database that is being written cannot be copied as a file: what
/// comes out is half of one.  The backup interface takes a consistent
/// snapshot instead, page by page, without stopping the service.
fn snapshot_db(src: &Path, dst: &Path) -> Result<u64, String> {
    if !src.exists() {
        return Ok(0);
    }
    let tmp = temporary_path(dst);
    let _ = std::fs::remove_file(&tmp);
    {
        // Read-write, not read-only: a database in WAL mode needs to
        // be able to open its own log file to read it.
        let source = rusqlite::Connection::open_with_flags(
            src,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )
        .map_err(|e| format!("打开 {} 失败：{e}", src.display()))?;
        let mut target = rusqlite::Connection::open(&tmp)
            .map_err(|e| format!("写不了 {}：{e}", tmp.display()))?;
        let backup = rusqlite::backup::Backup::new(&source, &mut target)
            .map_err(|e| format!("快照 {} 失败：{e}", src.display()))?;
        backup
            .run_to_completion(256, Duration::from_millis(0), None)
            .map_err(|e| format!("快照 {} 失败：{e}", src.display()))?;
    }
    let size = std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
    std::fs::rename(&tmp, dst).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("写不到 {}：{e}", dst.display())
    })?;
    Ok(size)
}

/// A path as the system sees it: no `.` and no `..`, and no symbolic
/// links on the way.
///
/// A path that does not exist yet is put together from the deepest
/// part that does exist, so that both sides of a comparison look the
/// same.
fn real_path(path: &Path) -> PathBuf {
    if let Ok(real) = std::fs::canonicalize(path) {
        return real;
    }
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut current = path.to_path_buf();
    loop {
        let Some(parent) = current.parent().map(|p| p.to_path_buf()) else {
            break;
        };
        let Some(name) = current.file_name().map(|n| n.to_os_string()) else {
            break;
        };
        tail.push(name);
        current = parent;
        if let Ok(real) = std::fs::canonicalize(&current) {
            let mut out = real;
            for name in tail.iter().rev() {
                out.push(name);
            }
            return out;
        }
    }
    path.to_path_buf()
}

/// Whether two paths are on the same filesystem.
fn same_filesystem(a: &Path, b: &Path) -> bool {
    match (
        crate::storage::filesystem_id(a),
        crate::storage::filesystem_id(b),
    ) {
        (Some(a), Some(b)) => a == b,
        // Without a way to tell, the answer that keeps the data
        // safe is "they are the same".
        _ => true,
    }
}

/// The target and the sources may not be inside one another.
///
/// A target inside a source would copy itself, forever; a source
/// inside the target would be deleted by the mirror.
fn check_layout(target: &Path, sources: &[PathBuf]) -> Result<(), String> {
    let target = real_path(target);
    for src in sources {
        let src_real = real_path(src);
        if target.starts_with(&src_real) {
            return Err(format!(
                "冷备目录不能放在被备份的目录里面：{}",
                src_real.display()
            ));
        }
        if src_real.starts_with(&target) {
            return Err(format!(
                "被备份的目录不能放在冷备目录里面：{}",
                src_real.display()
            ));
        }
    }
    Ok(())
}

/// What the manager directory does not copy.
///
/// The databases are snapshotted instead of copied -- a database that
/// is being written cannot be copied as a file -- and the temporary
/// files of an upload are not worth keeping.
fn is_manager_skipped(path: &Path, databases: &[String]) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if name == "tmp" {
        return true;
    }
    databases.iter().any(|db| {
        name == db.as_str() || name == format!("{db}-wal") || name == format!("{db}-shm")
    })
}

/// Make the cold backup.
///
/// It either finishes or says why it could not; it never leaves the
/// service in a worse state than it found it.
pub fn run(
    state: &AppState,
    target: &Path,
    selection: Option<&[String]>,
) -> Result<BackupReport, String> {
    let target = target.to_path_buf();
    if target.as_os_str().is_empty() {
        return Err("还没有设置冷备目录".into());
    }
    if !target.is_absolute() {
        return Err(format!("冷备目录要写绝对路径：{}", target.display()));
    }
    // The deployment says where the service may write outside the
    // netdisk.  The page can only pick a directory inside that one,
    // and this is the same rule said again where it is acted on.
    match &state.cfg.backup_root {
        Some(root) => {
            if !real_path(&target).starts_with(real_path(root)) {
                return Err(format!("冷备目录只能在 {} 下面", root.display()));
            }
        }
        None => return Err("这台机器没有允许冷备的目录".into()),
    }
    if !target.is_dir() {
        // The directory can be made -- but only where the backup disk
        // is.  A mount point that is empty because the disk was
        // unplugged is on the system disk, and a backup written there
        // is no backup at all.
        if let Some(parent) = target.parent() {
            if parent.is_dir() && !same_filesystem(parent, Path::new("/")) {
                let _ = std::fs::create_dir_all(&target);
            }
        }
        if !target.is_dir() {
            return Err(format!(
                "冷备目录不在：{}（目标盘是不是没插上？）",
                target.display()
            ));
        }
    }

    // The target cannot be the source, or inside it: the copy would
    // then copy itself, forever.  And the source cannot be inside the
    // target, or the mirror would delete the source.
    let target_real = std::fs::canonicalize(&target).unwrap_or_else(|_| target.clone());
    let sources = [
        state.cfg.storage_root.clone(),
        state.cfg.data_dir.clone(),
    ];

    // The target has to be on another disk.  A directory that is a
    // mount point is still there when the disk is unplugged -- what
    // is under it is then the system disk.  Writing there would look
    // like a backup and be nothing of the kind.
    if let (Some(target_fs), Some(system_fs)) = (
        crate::storage::filesystem_id(&target_real),
        crate::storage::filesystem_id(Path::new("/")),
    ) {
        if target_fs == system_fs {
            return Err("目标盘没插上：这个目录现在还在系统盘上".into());
        }
    }

    check_layout(&target_real, &sources)?;

    // What this run copies.
    let settings = state.settings.get();
    let want_data = settings.cold_backup_data;
    let want_manager = settings.cold_backup_manager;
    let (plan, scope, scope_dirs) = build_plan(
        &target,
        &state.cfg.storage_root,
        &state.cfg.data_dir,
        want_data,
        want_manager,
        selection,
        &settings.cold_backup_include_dirs,
        settings.cold_backup_include_service_dirs,
    )?;
    // A run that covers only part of the netdisk does not say that the
    // rest of it is safe.  The list is the scope, though: a run that
    // covered the list covered everything the standing backup covers.
    let partial = scope == "manual";

    // The marker says that this directory belongs to the cold backup.
    // A target that has a marker of another version is not touched.
    let marker_path = target.join(MARKER);
    let mut known_target = false;
    let mut created_at = now_secs();
    if marker_path.exists() {
        let text = std::fs::read_to_string(&marker_path).unwrap_or_default();
        match serde_json::from_str::<Marker>(&text) {
            Ok(marker) if marker.version == MARKER_VERSION => {
                known_target = true;
                created_at = marker.created_at;
            }
            Ok(marker) => {
                return Err(format!(
                    "目标目录里的冷备是版本 {} 写的，这个服务只认版本 {}：先把它删掉，或者换个目录",
                    marker.version, MARKER_VERSION
                ))
            }
            Err(_) => {
                return Err(
                    "目标目录里的冷备标记读不出来：先把它删掉，或者换个目录".into(),
                )
            }
        }
    }
    // The marker is written at the end, when the copy is done: it
    // says what the target holds, and a copy that was stopped halfway
    // does not hold what it claims.

    // The databases are snapshotted, not copied, so the walk leaves
    // them alone.
    let databases: Vec<String> = [
        state.cfg.app_db(),
        state.cfg.search_db(),
        state.cfg.index_db(),
    ]
    .iter()
    .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(|s| s.to_string()))
    .collect();

    let cancel = state.backup.cancel_flag();
    let mut mirror = Mirror::new(&state.backup, &cancel);
    for source in &plan {
        if mirror.cancelled() {
            return Err("冷备被取消了".into());
        }
        let is_manager = source.label == "管理数据";
        let skip = |path: &Path| is_manager && is_manager_skipped(path, &databases);
        mirror.run(source, &skip, known_target);
    }

    // The databases are written after the tree, so that a snapshot is
    // never half-written and never deleted by the mirror.
    if want_manager {
        let manager_dst = target.join("manager");
        for db in [
            state.cfg.app_db(),
            state.cfg.search_db(),
            state.cfg.index_db(),
        ] {
            let Some(name) = db.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let dst = manager_dst.join(name);
            match snapshot_db(&db, &dst) {
                Ok(bytes) => {
                    mirror.report.copied += 1;
                    mirror.report.copied_bytes += bytes;
                }
                Err(e) => mirror.note_error(e),
            }
        }
    }

    // The marker says what the target holds: a target with the netdisk
    // files but not the bookkeeping has to be recognizable as such.
    let marker = Marker {
        version: MARKER_VERSION,
        created_at,
        sources: sources
            .iter()
            .map(|p| p.display().to_string())
            .collect(),
        // What halves of the target this run covers, by their place
        // in the target: "netdisk" and/or "manager".  A selected
        // folder is still part of the netdisk half, not a half of its
        // own -- the marker describes the layout, not the last run.
        parts: {
            let mut parts: Vec<String> = Vec::new();
            for source in &plan {
                if let Ok(rel) = source.to.strip_prefix(&target) {
                    if let Some(first) = rel.components().next() {
                        let name = first.as_os_str().to_string_lossy().to_string();
                        if !name.is_empty() && !parts.contains(&name) {
                            parts.push(name);
                        }
                    }
                }
            }
            parts
        },
    };
    let text = serde_json::to_string_pretty(&marker).unwrap_or_default();
    if let Err(e) = std::fs::write(&marker_path, text) {
        mirror.note_error(format!("写不了 {}：{e}", marker_path.display()));
    }

    let mut report = mirror.report;
    report.partial = partial;
    report.scope = scope.to_string();
    report.scope_dirs = scope_dirs;
    if !mirror.errors.is_empty() {
        report.message = mirror.errors.join("；");
    }
    Ok(report)
}

/// Put the folders a run asked for in order.
///
/// The paths come from a page, so each one is checked against the
/// netdisk itself: it has to be a directory that is really there and
/// inside the storage root.  A path inside another chosen one is
/// dropped -- the parent already covers it.
fn normalize_selection(state: &AppState, raw_paths: &[String]) -> Result<Vec<String>, String> {
    let root = &state.cfg.storage_root;
    let mut out: Vec<String> = Vec::new();
    for raw in raw_paths {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        let path = crate::util::resolve_under_root(root, raw)
            .map_err(|_| format!("路径不对：{raw}"))?;
        if !path.is_dir() {
            return Err(format!("{raw} 不是一个目录"));
        }
        let Ok(rel) = path.strip_prefix(root) else {
            return Err(format!("{raw} 不在网盘里"));
        };
        let rel = rel
            .to_string_lossy()
            .replace('\\', "/")
            .trim_matches('/')
            .to_string();
        if rel.is_empty() {
            return Err("不能只挑网盘的根目录".into());
        }
        if !out.contains(&rel) {
            out.push(rel);
        }
    }
    out.sort();
    let all = out.clone();
    out.retain(|p| {
        !all.iter()
            .any(|other| other != p && p.starts_with(&format!("{other}/")))
    });
    Ok(out)
}

/// Start the cold backup, if it is not already running.
///
/// A manual run may name the folders it wants (`selection`); left
/// out, the whole netdisk is copied.  The copy takes a long time -- it
/// is a hundred gigabytes on a slow disk -- so it runs in the
/// background and the page watches it.
pub fn start(state: Arc<AppState>, selection: Option<Vec<String>>) -> Result<(), String> {
    let settings = state.settings.get();
    let target = settings.cold_backup_path.trim().to_string();
    if target.is_empty() {
        return Err("还没有设置冷备目录".into());
    }
    let selection = match selection {
        Some(paths) => {
            let normalized = normalize_selection(&state, &paths)?;
            if normalized.is_empty() {
                None
            } else {
                Some(normalized)
            }
        }
        None => None,
    };
    let selected_count = selection.as_ref().map(|paths| paths.len()).unwrap_or(0);
    if !state.backup.begin() {
        return Err("已经有一份冷备在跑了".into());
    }
    let state2 = state.clone();
    tokio::task::spawn_blocking(move || {
        let path = PathBuf::from(&target);
        match run(&state2, &path, selection.as_deref()) {
            Ok(report) => {
                let message = if report.errors > 0 {
                    format!(
                        "复制了 {} 个文件，有 {} 处出错：{}",
                        report.copied,
                        report.errors,
                        report.message
                    )
                } else if report.scope == "listed" {
                    format!(
                        "只备了清单上的 {} 个目录：复制了 {} 个文件，{} 个没动，删了 {} 个",
                        report.scope_dirs, report.copied, report.skipped, report.deleted
                    )
                } else if report.scope == "manual" {
                    format!(
                        "只备了这次挑的 {} 个目录：复制了 {} 个文件，{} 个没动，删了 {} 个",
                        selected_count, report.copied, report.skipped, report.deleted
                    )
                } else {
                    format!(
                        "复制了 {} 个文件，{} 个没动，删了 {} 个",
                        report.copied, report.skipped, report.deleted
                    )
                };
                let ok = report.errors == 0;
                state2.backup.finish(ok, message, Some(report));
            }
            Err(e) => {
                tracing::warn!("冷备没有做成：{e}");
                state2.backup.finish(false, e.clone(), None);
            }
        }
    });
    Ok(())
}

/// Ask the cold backup that is running to stop.
///
/// The files that were already copied stay copied; the rest is
/// picked up next time.
pub fn stop(state: &AppState) {
    state.backup.cancel.store(true, Ordering::Relaxed);
}

/// The state of the cold backup, and the record of the last run.
pub struct BackupState {
    pub running: std::sync::atomic::AtomicBool,
    pub cancel: AtomicBool,
    pub status: Mutex<ColdBackupStatus>,
    path: PathBuf,
}

impl BackupState {
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("cold-backup.json");
        let record: BackupRecord = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let status = ColdBackupStatus {
            configured: false,
            target: String::new(),
            running: false,
            current: None,
            last_run_at: human_time(record.last_run_epoch),
            last_success_at: human_time(record.last_success_epoch),
            last_ok: Some(record.last_ok),
            last_message: record.last_message,
            last_report: record.last_report,
            allowed_root: String::new(),
        };
        Self {
            running: std::sync::atomic::AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            status: Mutex::new(status),
            path,
        }
    }

    /// What the last run was, read from the record on disk.
    pub fn record(&self) -> BackupRecord {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// The flag the walk looks at.
    pub fn cancel_flag(&self) -> &AtomicBool {
        &self.cancel
    }

    /// Take the turn, if it is free.
    pub fn begin(&self) -> bool {
        self.running
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::SeqCst,
                std::sync::atomic::Ordering::SeqCst,
            )
            .is_ok()
    }

    pub fn finish(&self, ok: bool, message: String, report: Option<BackupReport>) {
        self.running
            .store(false, std::sync::atomic::Ordering::SeqCst);
        self.cancel.store(false, Ordering::Relaxed);
        let now = now_secs();
        // A run that covered the standing scope -- the whole netdisk,
        // or exactly the directories on the list -- says the netdisk
        // is safe as of now, so it pushes the automatic backup a whole
        // interval away.  A run that picked a few folders for itself
        // does not.
        let full_success = ok
            && report.as_ref().is_some_and(|r| r.scope != "manual");
        let mut status = self.status.lock();
        status.running = false;
        status.current = None;
        status.last_run_at = human_time(now);
        status.last_ok = Some(ok);
        status.last_message = message;
        status.last_report = report;
        let record = BackupRecord {
            last_run_epoch: now,
            last_success_epoch: if full_success { now } else { self.record().last_success_epoch },
            last_ok: ok,
            last_message: status.last_message.clone(),
            last_report: status.last_report.clone(),
        };
        if full_success {
            status.last_success_at = human_time(now);
        }
        drop(status);
        if let Ok(text) = serde_json::to_string_pretty(&record) {
            let _ = std::fs::write(&self.path, text);
        }
    }

    pub fn set_current(&self, current: Option<String>) {
        self.status.lock().current = current;
    }

    /// The status, with what the settings say filled in.
    pub fn describe(&self, state: &AppState) -> ColdBackupStatus {
        let settings = state.settings.get();
        let mut status = self.status.lock().clone();
        status.running = self.running.load(std::sync::atomic::Ordering::SeqCst);
        status.configured = !settings.cold_backup_path.trim().is_empty();
        status.target = settings.cold_backup_path.trim().to_string();
        status.allowed_root = state
            .cfg
            .backup_root
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        status
    }
}

/// The time as a person reads it.
pub fn human_time(epoch: i64) -> Option<String> {
    if epoch <= 0 {
        return None;
    }
    chrono::DateTime::from_timestamp(epoch, 0).map(|t| {
        t.with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M")
            .to_string()
    })
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// How many files one answer is allowed to look at.
///
/// A folder with a hundred thousand files in it must not turn a right
/// click into a walk of the whole disk, so the comparison stops here
/// and says that it did.
const MAX_FILES_COMPARED: usize = 20_000;

/// What the cold backup holds of one place in the netdisk.
///
/// The cold backup is a mirror: the netdisk is copied to another disk
/// as it is.  So the state of a folder in the backup is a question of
/// comparing it with its copy over there -- and the answer is the
/// one a person actually wants: "is my stuff over there, and is it
/// still the same?".
pub fn path_status(state: &AppState, path: &Path) -> AppResult<BackupPathStatus> {
    let settings = state.settings.get();
    let status = state.backup.describe(state);
    let mut out = BackupPathStatus {
        configured: !settings.cold_backup_path.trim().is_empty()
            && settings.cold_backup_data,
        last_run_at: status.last_run_at.clone(),
        last_success_at: status.last_success_at.clone(),
        last_ok: status.last_ok,
        last_message: status.last_message.clone(),
        ..Default::default()
    };
    if !out.configured {
        return Ok(out);
    }

    // The copy of a place in the netdisk is at the same place under
    // the netdisk part of the backup.
    let root = &state.cfg.storage_root;
    let relative = crate::util::relative_to_root(root, path).unwrap_or_default();
    let target = PathBuf::from(settings.cold_backup_path.trim());
    let backup_root = target.join("netdisk");
    let backup_path = if relative.is_empty() {
        backup_root.clone()
    } else {
        backup_root.join(&relative)
    };
    out.backup_path = backup_path.to_string_lossy().to_string();

    // A place that the administrator left out of the list is not
    // missing from the backup -- it was never meant to be there.
    let (in_scope, scope_kind, covered_by, contains) = scope_of(&settings, &relative);
    out.in_scope = in_scope;
    out.scope_kind = scope_kind.to_string();
    out.covered_by = covered_by;
    out.contains = contains;
    if !in_scope {
        return Ok(out);
    }

    if !backup_path.exists() {
        // Nothing over there: everything here is missing from it.
        out.backed_up = false;
        let files = count_files(path, MAX_FILES_COMPARED);
        out.missing_in_backup = files.0;
        out.truncated = files.1;
        return Ok(out);
    }
    out.backed_up = true;

    // A file is compared with itself; a folder with everything under
    // it.
    if path.is_file() {
        let same = files_match(path, &backup_path);
        if same {
            out.same = 1;
            out.up_to_date = true;
        } else {
            out.changed_since_backup = 1;
        }
        return Ok(out);
    }

    let mut missing = 0u64;
    let mut changed = 0u64;
    let mut same = 0u64;
    let mut truncated = false;

    // What is here, by its place under this folder.
    let mut here: HashMap<String, (u64, Option<SystemTime>)> = HashMap::new();
    collect_files(path, "", &mut here, MAX_FILES_COMPARED, &mut truncated);

    // What is over there.
    let mut there: HashMap<String, (u64, Option<SystemTime>)> = HashMap::new();
    let mut there_truncated = false;
    collect_files(
        &backup_path,
        "",
        &mut there,
        MAX_FILES_COMPARED,
        &mut there_truncated,
    );
    truncated = truncated || there_truncated;

    for (name, stamp) in &here {
        match there.get(name) {
            None => missing += 1,
            Some(other) => {
                if stamps_match(stamp, other) {
                    same += 1;
                } else {
                    changed += 1;
                }
            }
        }
    }
    for name in there.keys() {
        if !here.contains_key(name) {
            // Over there but not here: it was deleted here after the
            // last backup, and the mirror has not caught up yet.
            out.only_in_backup += 1;
        }
    }

    out.missing_in_backup = missing;
    out.changed_since_backup = changed;
    out.same = same;
    out.truncated = truncated;
    out.up_to_date = missing == 0 && changed == 0 && out.only_in_backup == 0;
    Ok(out)
}

/// How each directory of the cold backup's scope is doing.
///
/// The list is the scope: a directory that is on it should have a
/// copy over there, and the answer says whether that copy is the
/// same as what is here now.
pub fn coverage(state: &AppState) -> AppResult<BackupCoverage> {
    let settings = state.settings.get();
    let mut out = BackupCoverage {
        scope_kind: "full".to_string(),
        dirs: Vec::new(),
    };
    let listed: Vec<String> = settings
        .cold_backup_include_dirs
        .iter()
        .map(|d| d.trim().trim_matches('/').to_string())
        .filter(|d| !d.is_empty())
        .collect();
    if listed.is_empty() {
        // The whole netdisk is the scope: the top-level folders are
        // what a person would want to see.
        out.scope_kind = "full".to_string();
        let root = &state.cfg.storage_root;
        let Ok(entries) = std::fs::read_dir(root) else {
            return Ok(out);
        };
        let mut names: Vec<String> = entries
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|name| !name.starts_with('.'))
            .collect();
        names.sort();
        for name in names {
            let path = root.join(&name);
            out.dirs.push(dir_status(state, &path, &name));
        }
        return Ok(out);
    }

    out.scope_kind = "listed".to_string();
    for name in listed {
        let path = state.cfg.storage_root.join(&name);
        out.dirs.push(dir_status(state, &path, &name));
    }
    Ok(out)
}

/// How one directory of the scope is doing.
fn dir_status(state: &AppState, path: &Path, relative: &str) -> BackupDirStatus {
    let mut out = BackupDirStatus {
        path: format!("/{relative}"),
        exists: path.is_dir(),
        ..Default::default()
    };
    if !out.exists {
        return out;
    }
    let settings = state.settings.get();
    if settings.cold_backup_path.trim().is_empty() || !settings.cold_backup_data {
        return out;
    }
    let backup_path = PathBuf::from(settings.cold_backup_path.trim())
        .join("netdisk")
        .join(relative);
    if !backup_path.exists() {
        let (files, truncated) = count_files(path, MAX_FILES_COMPARED);
        out.missing_in_backup = files;
        out.truncated = truncated;
        return out;
    }
    out.backed_up = true;

    if path.is_file() {
        if files_match(path, &backup_path) {
            out.same = 1;
            out.up_to_date = true;
        } else {
            out.changed_since_backup = 1;
        }
        return out;
    }

    let mut here: HashMap<String, Stamp> = HashMap::new();
    let mut truncated = false;
    collect_files(path, "", &mut here, MAX_FILES_COMPARED, &mut truncated);
    let mut there: HashMap<String, Stamp> = HashMap::new();
    let mut there_truncated = false;
    collect_files(
        &backup_path,
        "",
        &mut there,
        MAX_FILES_COMPARED,
        &mut there_truncated,
    );
    truncated = truncated || there_truncated;

    for (name, stamp) in &here {
        match there.get(name) {
            None => out.missing_in_backup += 1,
            Some(other) => {
                if stamps_match(stamp, other) {
                    out.same += 1;
                } else {
                    out.changed_since_backup += 1;
                }
            }
        }
    }
    for name in there.keys() {
        if !here.contains_key(name) {
            out.only_in_backup += 1;
        }
    }
    out.truncated = truncated;
    out.up_to_date = out.missing_in_backup == 0
        && out.changed_since_backup == 0
        && out.only_in_backup == 0;
    out
}

/// The size and the time of a file, or of the directory that holds it.
type Stamp = (u64, Option<SystemTime>);

/// Whether two stamps are the same file.
///
/// The size has to match and so does the time: the copy keeps the
/// time of the original, so a file that was changed after the backup
/// has a later time over there.
fn stamps_match(a: &Stamp, b: &Stamp) -> bool {
    if a.0 != b.0 {
        return false;
    }
    match (a.1, b.1) {
        (Some(x), Some(y)) => match (x.duration_since(UNIX_EPOCH), y.duration_since(UNIX_EPOCH)) {
            (Ok(x), Ok(y)) => x.abs_diff(y) <= MTIME_TOLERANCE,
            _ => true,
        },
        _ => true,
    }
}

/// Whether one file and its copy are the same.
fn files_match(a: &Path, b: &Path) -> bool {
    let Ok(x) = a.metadata() else {
        return false;
    };
    let Ok(y) = b.metadata() else {
        return false;
    };
    stamps_match(
        &(x.len(), x.modified().ok()),
        &(y.len(), y.modified().ok()),
    )
}

/// Every file under a folder, by its place under that folder.
///
/// The walk stops at `limit` files; what was left is reported by the
/// flag, so that an answer never quietly pretends to have seen
/// everything.
fn collect_files(
    root: &Path,
    prefix: &str,
    out: &mut HashMap<String, Stamp>,
    limit: usize,
    truncated: &mut bool,
) {
    if out.len() >= limit {
        *truncated = true;
        return;
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= limit {
            *truncated = true;
            return;
        }
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            let sub = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            collect_files(&path, &sub, out, limit, truncated);
        } else if kind.is_file() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let key = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            out.insert(key, (meta.len(), meta.modified().ok()));
        }
    }
}

/// How many files are under a folder, and whether the count was cut
/// short.
fn count_files(root: &Path, limit: usize) -> (u64, bool) {
    let mut map: HashMap<String, Stamp> = HashMap::new();
    let mut truncated = false;
    collect_files(root, "", &mut map, limit, &mut truncated);
    (map.len() as u64, truncated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sfm-backup-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, text).unwrap();
    }

    #[test]
    fn a_file_that_is_the_same_is_not_copied_again() {
        let dir = scratch("same");
        let src = dir.join("src");
        let dst = dir.join("dst");
        write(&src.join("a.txt"), "hello");
        fs::create_dir_all(&dst).unwrap();
        write(&dst.join("a.txt"), "hello");

        // The times have to match for the file to be left alone.
        let meta = fs::metadata(&src.join("a.txt")).unwrap();
        let file = fs::File::options().write(true).open(dst.join("a.txt")).unwrap();
        file.set_times(std::fs::FileTimes::new().set_modified(meta.modified().unwrap()))
            .unwrap();

        assert!(!needs_copy(&meta, &dst.join("a.txt")));
        assert!(needs_copy(&meta, &dst.join("missing.txt")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_that_is_different_is_copied_again() {
        let dir = scratch("different");
        let src = dir.join("a.txt");
        let dst = dir.join("b.txt");
        write(&src, "hello");
        write(&dst, "hello there");
        let meta = fs::metadata(&src).unwrap();
        assert!(needs_copy(&meta, &dst));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_time_of_the_original_is_kept() {
        let dir = scratch("time");
        let src = dir.join("a.txt");
        let dst = dir.join("b.txt");
        write(&src, "hello");
        let meta = fs::metadata(&src).unwrap();
        copy_file(&src, &dst, &AtomicBool::new(false)).unwrap();
        let copied = fs::metadata(&dst).unwrap();
        assert_eq!(copied.len(), meta.len());
        let a = meta.modified().unwrap().duration_since(UNIX_EPOCH).unwrap();
        let b = copied.modified().unwrap().duration_since(UNIX_EPOCH).unwrap();
        assert!(a.abs_diff(b) <= MTIME_TOLERANCE);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_mirror_removes_what_the_source_does_not_have() {
        let dir = scratch("prune");
        let src = dir.join("src");
        let dst = dir.join("dst");
        write(&src.join("keep.txt"), "keep");
        write(&dst.join("keep.txt"), "keep");
        write(&dst.join("gone.txt"), "gone");

        let cancel = AtomicBool::new(false);
        let state = crate::backup::BackupState::load(&dir.join("state"));
        let mut mirror = Mirror::new(&state, &cancel);
        mirror.run(
            &Source {
                label: "网盘文件",
                from: src.clone(),
                to: dst.clone(),
            },
            &|_| false,
            true,
        );

        assert!(dst.join("keep.txt").exists());
        assert!(!dst.join("gone.txt").exists());
        assert_eq!(mirror.report.deleted, 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_second_run_copies_nothing() {
        let dir = scratch("twice");
        let src = dir.join("src");
        let dst = dir.join("dst");
        write(&src.join("a.txt"), "hello");
        write(&src.join("sub").join("b.txt"), "world");

        let cancel = AtomicBool::new(false);
        let state = crate::backup::BackupState::load(&dir.join("state"));
        let source = Source {
            label: "网盘文件",
            from: src.clone(),
            to: dst.clone(),
        };

        let mut first = Mirror::new(&state, &cancel);
        first.run(&source, &|_| false, true);
        assert_eq!(first.report.copied, 2);
        assert_eq!(first.report.skipped, 0);

        let mut second = Mirror::new(&state, &cancel);
        second.run(&source, &|_| false, true);
        assert_eq!(second.report.copied, 0, "the same files are copied again");
        assert_eq!(second.report.skipped, 2);
        assert!(dst.join("sub").join("b.txt").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_target_may_not_be_inside_the_source() {
        let dir = scratch("layout");
        let src = dir.join("src");
        fs::create_dir_all(src.join("inside")).unwrap();
        let sources = vec![src.clone()];
        assert!(check_layout(&src.join("inside"), &sources).is_err());
        assert!(check_layout(&src.join("inside").join("deeper"), &sources).is_err());
        assert!(check_layout(&dir.join("target"), &sources).is_ok());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_source_may_not_be_inside_the_target() {
        let dir = scratch("layout2");
        let target = dir.join("target");
        let src = target.join("netdisk");
        fs::create_dir_all(&src).unwrap();
        let sources = vec![src.clone()];
        assert!(check_layout(&target, &sources).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_what_was_asked_for_is_copied() {
        let target = PathBuf::from("/srv/sdb/backup");
        let storage = PathBuf::from("/srv/sda/netdisk");
        let manager = PathBuf::from("/home/u/.local/share/sfm-rs");
        let no_dirs: Vec<String> = Vec::new();

        let (both, scope, _) =
            build_plan(&target, &storage, &manager, true, true, None, &no_dirs, false).unwrap();
        assert_eq!(both.len(), 2);
        assert_eq!(both[0].to, target.join("netdisk"));
        assert_eq!(both[1].to, target.join("manager"));
        assert_eq!(scope, "full");

        let (data_only, _, _) =
            build_plan(&target, &storage, &manager, true, false, None, &no_dirs, false).unwrap();
        assert_eq!(data_only.len(), 1);
        assert_eq!(data_only[0].label, "网盘文件");

        let (manager_only, _, _) =
            build_plan(&target, &storage, &manager, false, true, None, &no_dirs, false).unwrap();
        assert_eq!(manager_only.len(), 1);
        assert_eq!(manager_only[0].label, "管理数据");

        assert!(
            build_plan(&target, &storage, &manager, false, false, None, &no_dirs, false).is_err()
        );
    }

    #[test]
    fn a_list_narrows_the_backup_to_the_directories_on_it() {
        let target = PathBuf::from("/srv/sdb/backup");
        let storage = PathBuf::from("/srv/sda/netdisk");
        let manager = PathBuf::from("/home/u/.local/share/sfm-rs");
        let listed = vec!["个人档案".to_string(), "我的专利".to_string()];

        let (plan, scope, dirs) =
            build_plan(&target, &storage, &manager, true, false, None, &listed, false).unwrap();
        assert_eq!(scope, "listed");
        assert_eq!(dirs, 2);
        // One mirror per listed directory, and nothing else: the
        // hundred gigabytes that are not on the list stay out.
        assert_eq!(plan.len(), 2);
        assert_eq!(plan[0].from, storage.join("个人档案"));
        assert_eq!(plan[0].to, target.join("netdisk").join("个人档案"));
        assert_eq!(plan[1].to, target.join("netdisk").join("我的专利"));
    }

    #[test]
    fn a_folders_picked_for_one_run_win_over_the_list() {
        let target = PathBuf::from("/srv/sdb/backup");
        let storage = PathBuf::from("/srv/sda/netdisk");
        let manager = PathBuf::from("/home/u/.local/share/sfm-rs");
        let listed = vec!["个人档案".to_string()];
        let picked = vec!["健康档案".to_string()];

        let (plan, scope, _) =
            build_plan(&target, &storage, &manager, true, false, Some(&picked), &listed, false)
                .unwrap();
        assert_eq!(scope, "manual");
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].from, storage.join("健康档案"));
    }

    #[test]
    fn a_place_is_inside_the_scope_when_the_list_says_so() {
        let listed = vec!["个人档案".to_string(), "资料/2026".to_string()];
        let settings = Settings {
            cold_backup_include_dirs: listed.clone(),
            ..Default::default()
        };

        // The directory itself, and what is under it.
        let (inside, kind, covered, holds) = scope_of(&settings, "个人档案");
        assert!(inside);
        assert_eq!(kind, "listed");
        assert_eq!(covered, vec!["个人档案".to_string()]);
        assert!(holds.is_empty());

        let (inside, _, covered, _holds) = scope_of(&settings, "个人档案/照片");
        assert!(inside);
        assert_eq!(covered, vec!["个人档案".to_string()]);

        // A directory that holds one of the listed ones.
        let (inside, _, covered, holds) = scope_of(&settings, "资料");
        assert!(!inside);
        assert!(covered.is_empty());
        assert_eq!(holds, vec!["资料/2026".to_string()]);

        // Something that is not on the list at all.
        let (inside, _, _, _) = scope_of(&settings, "我的专利");
        assert!(!inside);
    }

    #[test]
    fn an_empty_list_means_the_whole_netdisk() {
        let settings = Settings::default();
        let (inside, kind, covered, holds) = scope_of(&settings, "任何地方");
        assert!(inside);
        assert_eq!(kind, "full");
        assert!(covered.is_empty());
        assert!(holds.is_empty());
    }

    #[test]
    fn a_mirror_only_touches_its_own_half_of_the_target() {
        let dir = scratch("halves");
        let src = dir.join("src");
        let dst = dir.join("dst");
        write(&src.join("a.txt"), "a");
        // The other half of the target is there, and it is not this
        // source's business.
        write(&dst.join("manager").join("keep.db"), "keep");

        let cancel = AtomicBool::new(false);
        let state = crate::backup::BackupState::load(&dir.join("state"));
        let mut mirror = Mirror::new(&state, &cancel);
        mirror.run(
            &Source {
                label: "网盘文件",
                from: src.clone(),
                to: dst.join("netdisk"),
            },
            &|_| false,
            true,
        );

        assert!(dst.join("netdisk").join("a.txt").exists());
        assert!(dst.join("manager").join("keep.db").exists());
        assert_eq!(mirror.report.deleted, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_database_is_snapshotted_and_can_be_read_back() {
        let dir = scratch("sqlite");
        let src = dir.join("app.db");
        {
            let conn = rusqlite::Connection::open(&src).unwrap();
            conn.execute("CREATE TABLE t (a TEXT)", []).unwrap();
            conn.execute("INSERT INTO t VALUES ('x')", []).unwrap();
        }
        let dst = dir.join("copy.db");
        snapshot_db(&src, &dst).unwrap();
        let conn = rusqlite::Connection::open(&dst).unwrap();
        let value: String = conn
            .query_row("SELECT a FROM t", [], |row| row.get(0))
            .unwrap();
        assert_eq!(value, "x");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_mirror_that_is_not_allowed_to_delete_leaves_the_extra_alone() {
        let dir = scratch("nodrop");
        let src = dir.join("src");
        let dst = dir.join("dst");
        write(&src.join("keep.txt"), "keep");
        write(&dst.join("other.txt"), "other");

        let cancel = AtomicBool::new(false);
        let state = crate::backup::BackupState::load(&dir.join("state"));
        let mut mirror = Mirror::new(&state, &cancel);
        mirror.run(
            &Source {
                label: "网盘文件",
                from: src.clone(),
                to: dst.clone(),
            },
            &|_| false,
            false,
        );

        assert!(dst.join("other.txt").exists());
        assert_eq!(mirror.report.deleted, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_is_the_same_when_every_file_under_it_is() {
        let dir = scratch("compare");
        let src = dir.join("src");
        let dst = dir.join("dst");
        write(&src.join("a.txt"), "a");
        write(&dst.join("a.txt"), "a");
        // The copy keeps the time of the original.
        let meta = fs::metadata(&src.join("a.txt")).unwrap();
        let file = fs::File::options().write(true).open(dst.join("a.txt")).unwrap();
        file.set_times(fs::FileTimes::new().set_modified(meta.modified().unwrap()))
            .unwrap();

        let mut here = HashMap::new();
        let mut truncated = false;
        collect_files(&src, "", &mut here, 100, &mut truncated);
        let mut there = HashMap::new();
        collect_files(&dst, "", &mut there, 100, &mut truncated);
        assert_eq!(here.len(), 1);
        assert!(stamps_match(&here["a.txt"], &there["a.txt"]));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_changed_after_the_backup_is_not_the_same() {
        let dir = scratch("changed");
        let src = dir.join("src");
        let dst = dir.join("dst");
        write(&src.join("a.txt"), "a longer version");
        write(&dst.join("a.txt"), "a");

        let mut here = HashMap::new();
        let mut there = HashMap::new();
        let mut truncated = false;
        collect_files(&src, "", &mut here, 100, &mut truncated);
        collect_files(&dst, "", &mut there, 100, &mut truncated);
        assert!(!stamps_match(&here["a.txt"], &there["a.txt"]));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_walk_that_stops_short_says_so() {
        let dir = scratch("limit");
        let src = dir.join("src");
        for i in 0..10 {
            write(&src.join(format!("f{i}.txt")), "x");
        }
        let mut map = HashMap::new();
        let mut truncated = false;
        collect_files(&src, "", &mut map, 4, &mut truncated);
        assert_eq!(map.len(), 4);
        assert!(truncated, "the walk should say it did not see everything");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_that_is_skipped_is_still_seen() {
        // The databases are written again by a snapshot after the
        // walk.  If the prune did not see them, it would count them
        // as deleted every time -- and the number would be a lie.
        let dir = scratch("skipped");
        let src = dir.join("src");
        let dst = dir.join("dst");
        write(&src.join("app.db"), "db");
        write(&dst.join("app.db"), "old db");

        let cancel = AtomicBool::new(false);
        let state = crate::backup::BackupState::load(&dir.join("state"));
        let mut mirror = Mirror::new(&state, &cancel);
        mirror.run(
            &Source {
                label: "管理数据",
                from: src.clone(),
                to: dst.clone(),
            },
            &|path: &Path| {
                path.file_name().and_then(|n| n.to_str()) == Some("app.db")
            },
            true,
        );

        assert!(dst.join("app.db").exists(), "the database was taken away");
        assert_eq!(mirror.report.deleted, 0, "it should not count as deleted");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_partial_run_leaves_the_rest_of_the_target_alone() {
        let dir = scratch("partial");
        let src = dir.join("src");
        let dst = dir.join("dst");
        write(&src.join("a").join("x.txt"), "x");
        write(&src.join("b").join("y.txt"), "y");
        write(&dst.join("a").join("gone.txt"), "old");
        write(&dst.join("b").join("y.txt"), "y");

        let cancel = AtomicBool::new(false);
        let state = crate::backup::BackupState::load(&dir.join("state"));
        let mut mirror = Mirror::new(&state, &cancel);
        mirror.run(
            &Source {
                label: "网盘文件",
                from: src.join("a"),
                to: dst.join("a"),
            },
            &|_| false,
            true,
        );

        assert!(dst.join("a").join("x.txt").exists());
        assert!(
            !dst.join("a").join("gone.txt").exists(),
            "the chosen folder is still mirrored"
        );
        assert!(dst.join("b").join("y.txt").exists(), "the rest is not touched");
        assert_eq!(mirror.report.deleted, 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_plan_can_be_narrowed_to_the_folders_that_were_picked() {
        let target = PathBuf::from("/srv/sdb/backup");
        let storage = PathBuf::from("/srv/sda/netdisk");
        let manager = PathBuf::from("/home/u/.local/share/sfm-rs");
        let picked = vec!["健康档案".to_string(), "资料/2026".to_string()];

        let no_dirs: Vec<String> = Vec::new();
        let (plan, scope, _) =
            build_plan(&target, &storage, &manager, true, false, Some(&picked), &no_dirs, false)
                .unwrap();
        assert_eq!(scope, "manual");
        assert_eq!(plan.len(), 2);
        assert_eq!(plan[0].from, storage.join("健康档案"));
        assert_eq!(plan[0].to, target.join("netdisk").join("健康档案"));
        assert_eq!(plan[1].to, target.join("netdisk").join("资料").join("2026"));

        // Picking folders while the netdisk part is switched off says so.
        assert!(
            build_plan(&target, &storage, &manager, false, true, Some(&picked), &no_dirs, false)
                .is_err()
        );
    }
}
