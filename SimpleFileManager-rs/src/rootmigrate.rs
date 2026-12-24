//! Moving the netdisk to another place.
//!
//! The storage root and the manager directory are two different things.
//! The storage root is what the user sees: their files, the trash, the
//! version history.  The manager directory is the service's own
//! bookkeeping: the databases, the settings, the thumbnails.  They used
//! to live together, in `.simplefilemanager` inside the root, and they
//! moved together -- which meant that putting the files on a big disk
//! also put the SQLite databases on it, and SQLite on exFAT or NTFS
//! corrupts itself quietly.
//!
//! This module moves either of them, and moves the files *without* the
//! databases, so the two can end up on different disks.  The paths in
//! the databases are relative to the root, so nothing has to be
//! rewritten: a copied data directory still knows where its files are.

use anyhow::{anyhow, bail, Context, Result};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::{normalize_lexically, read_env_file};
use crate::util::hash_file;

/// The filesystems that cannot hold the databases.
///
/// SQLite in WAL mode needs POSIX file locks and a working fsync.
/// exFAT and NTFS have neither, and a netdisk whose index lives on
/// such a disk fails in ways that look like nothing at all: the index
/// silently stops updating, or the database is corrupt after an
/// unclean shutdown.
const REFUSED_FILESYSTEMS: [&str; 6] = ["exfat", "ntfs", "ntfs3", "vfat", "fuseblk", "msdos"];

/// What a copy moved.
#[derive(Default, Debug, Clone)]
pub struct CopyStats {
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
}

/// What a comparison found.
#[derive(Debug, Clone)]
pub struct CompareResult {
    pub files: u64,
    pub bytes: u64,
    pub missing: Vec<String>,
    pub extra: Vec<String>,
    pub different: Vec<String>,
}

impl CompareResult {
    pub fn is_clean(&self) -> bool {
        self.missing.is_empty() && self.extra.is_empty() && self.different.is_empty()
    }
}

/// The filesystem a path lives on.
pub fn filesystem_of(path: &Path) -> Option<String> {
    let mounts = fs::read_to_string("/proc/mounts").ok()?;
    let mut best: Option<(usize, String)> = None;
    for line in mounts.lines() {
        let mut parts = line.split_whitespace();
        let (_device, mount, fstype) = match (parts.next(), parts.next(), parts.next()) {
            (Some(a), Some(b), Some(c)) => (a, b, c),
            _ => continue,
        };
        let mount = unescape_octal(mount);
        let mount_path = Path::new(&mount);
        if !path.starts_with(mount_path) {
            continue;
        }
        let depth = mount_path.components().count();
        if best.as_ref().is_none_or(|(d, _)| depth > *d) {
            best = Some((depth, fstype.to_string()));
        }
    }
    best.map(|(_, fstype)| fstype)
}

/// A path as it is written in `/proc/mounts`, where a space is an
/// escape sequence rather than a space.
fn unescape_octal(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() {
            if let Ok(value) = u8::from_str_radix(&raw[i + 1..i + 4], 8) {
                out.push(value);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The path as it is, with `.` and `..` taken out.
pub fn resolved(path: &Path) -> PathBuf {
    crate::util::canonicalize_lenient(path).unwrap_or_else(|_| normalize_lexically(path))
}

/// Copy a directory tree, keeping permissions and modification times.
///
/// The times matter: the index decides what to re-read by comparing the
/// modification time it recorded with the one on disk, so a copy that
/// resets them makes the whole netdisk look changed.
pub fn copy_tree(src: &Path, dst: &Path, skip: Option<&Path>) -> Result<CopyStats> {
    let mut stats = CopyStats::default();
    // A disk of Windows' making does not keep Unix permissions, and
    // asking it to will fail.  So the copy is told what the disk can
    // do, and leaves the permissions alone when it cannot.
    let keeps_permissions = keeps_unix_permissions(dst);
    copy_dir(src, dst, skip, &mut stats, keeps_permissions)?;
    // The destination itself has to look like the source.  The service
    // runs as the owner of the files, and it has to be able to write
    // into the root it was given -- a root that belongs to root and
    // can only be read is no use to it.
    if let Ok(meta) = fs::metadata(src) {
        let _ = fs::set_permissions(dst, meta.permissions());
        keep_owner(dst, &meta);
    }
    Ok(stats)
}

fn copy_dir(
    src: &Path,
    dst: &Path,
    skip: Option<&Path>,
    stats: &mut CopyStats,
    keeps_permissions: bool,
) -> Result<()> {
    fs::create_dir_all(dst).with_context(|| format!("建不了目录 {}", dst.display()))?;
    let entries = fs::read_dir(src).with_context(|| format!("读不了目录 {}", src.display()))?;
    for entry in entries {
        let entry = entry.with_context(|| format!("读不了目录 {}", src.display()))?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let meta = fs::symlink_metadata(&from)
            .with_context(|| format!("读不了 {}", from.display()))?;
        if meta.file_type().is_symlink() {
            let link = fs::read_link(&from)?;
            let _ = fs::remove_file(&to);
            make_symlink(&link, &to)
                .with_context(|| format!("建不了链接 {}", to.display()))?;
        } else if meta.is_dir() {
            if let Some(skipped) = skip {
                if resolved(&from) == resolved(skipped) {
                    continue;
                }
            }
            copy_dir(&from, &to, skip, stats, keeps_permissions)?;
            stats.dirs += 1;
            keep_times(&to, &meta)?;
            if keeps_permissions {
                keep_permissions(&to, &meta)?;
                keep_owner(&to, &meta);
            }
        } else if meta.is_file() {
            fs::copy(&from, &to).with_context(|| {
                format!("复制不了 {} 到 {}", from.display(), to.display())
            })?;
            // fs::copy carries the permissions over, and a read-only
            // file cannot be opened for writing -- which is how the
            // times are set.  So it is made writable for a moment, and
            // the permissions of the source go back afterwards.
            let mut perms = meta.permissions();
            if perms.readonly() && keeps_permissions {
                perms.set_readonly(false);
                fs::set_permissions(&to, perms)?;
            }
            keep_times(&to, &meta)?;
            if keeps_permissions {
                fs::set_permissions(&to, meta.permissions())?;
                keep_owner(&to, &meta);
            }
            stats.files += 1;
            stats.bytes += meta.len();
        }
    }
    Ok(())
}

fn keep_times(path: &Path, meta: &fs::Metadata) -> Result<()> {
    let mut times = fs::FileTimes::new();
    if let Ok(accessed) = meta.accessed() {
        times = times.set_accessed(accessed);
    }
    if let Ok(modified) = meta.modified() {
        times = times.set_modified(modified);
    }
    if meta.is_dir() {
        // A directory cannot be opened for writing, so it is opened for
        // reading.  That is enough to set the times on Linux, and on
        // Windows it is not -- a directory's time is not worth failing
        // a migration over.
        if let Ok(file) = fs::File::open(path) {
            let _ = file.set_times(times);
        }
        return Ok(());
    }
    let file = fs::OpenOptions::new().write(true).open(path)?;
    file.set_times(times)?;
    Ok(())
}

fn keep_permissions(path: &Path, meta: &fs::Metadata) -> Result<()> {
    fs::set_permissions(path, meta.permissions())?;
    Ok(())
}

/// Whether the disk keeps Unix permissions.
///
/// exFAT and NTFS do not, and asking them to will fail with a
/// permission error that has nothing to do with the copy.  On such a
/// disk the ownership is decided by how the disk is mounted, and the
/// copy leaves it alone.
fn keeps_unix_permissions(path: &Path) -> bool {
    match crate::storage::filesystem_of(path) {
        Some(fstype) => !matches!(
            fstype.as_str(),
            "exfat" | "vfat" | "ntfs" | "ntfs3" | "msdos" | "fuseblk"
        ),
        None => true,
    }
}

/// Who owns the file stays who owns the file.
///
/// The migration is run with sudo, because it has to stop the service.
/// A file copied by root belongs to root, and the service runs as
/// somebody else and would not be able to write it.  So the ownership
/// of the source is put back.  Without root the copy already has the
/// right owner, and the attempt does nothing.
#[cfg(unix)]
fn keep_owner(path: &Path, meta: &fs::Metadata) {
    use std::os::unix::fs::{chown, MetadataExt};
    let _ = chown(path, Some(meta.uid()), Some(meta.gid()));
}

#[cfg(not(unix))]
fn keep_owner(_path: &Path, _meta: &fs::Metadata) {}

/// Recreate a symbolic link at the new place.
#[cfg(unix)]
fn make_symlink(link: &Path, to: &Path) -> Result<()> {
    std::os::unix::fs::symlink(link, to)?;
    Ok(())
}

/// On Windows a symbolic link needs a privilege most people do not have,
/// so a link to a directory becomes an empty directory and a link to a
/// file becomes a file that says where it pointed.  The netdisk is
/// meant for Linux; this only keeps the build working elsewhere.
#[cfg(windows)]
fn make_symlink(link: &Path, to: &Path) -> Result<()> {
    if link.is_dir() {
        fs::create_dir_all(to)?;
    } else {
        fs::write(to, link.to_string_lossy().as_bytes())?;
    }
    Ok(())
}

/// Compare two trees: the same files, the same sizes, the same content.
///
/// The paths are compared relative to their own root, so a tree that was
/// copied to another disk still lines up.
pub fn compare_trees(src: &Path, dst: &Path, skip: Option<&Path>, with_hashes: bool) -> Result<CompareResult> {
    let left = inventory(src, skip, with_hashes)?;
    let right = inventory(dst, None, with_hashes)?;
    let mut result = CompareResult {
        files: left.len() as u64,
        bytes: left.values().map(|entry| entry.0).sum(),
        missing: Vec::new(),
        extra: Vec::new(),
        different: Vec::new(),
    };
    for (name, (size, hash)) in &left {
        match right.get(name) {
            None => result.missing.push(name.clone()),
            Some((other_size, other_hash)) => {
                if size != other_size {
                    result.different.push(format!("{name}（大小 {size} → {other_size}）"));
                } else if with_hashes && hash != other_hash {
                    result.different.push(format!("{name}（内容不同）"));
                }
            }
        }
    }
    for name in right.keys() {
        if !left.contains_key(name) {
            result.extra.push(name.clone());
        }
    }
    Ok(result)
}

/// Every file under a root, by its path relative to that root.
fn inventory(root: &Path, skip: Option<&Path>, with_hashes: bool) -> Result<BTreeMap<String, (u64, String)>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            let meta = match fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(_) => continue,
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                if let Some(skipped) = skip {
                    if resolved(&path) == resolved(skipped) {
                        continue;
                    }
                }
                stack.push(path);
                continue;
            }
            if !meta.is_file() {
                continue;
            }
            let name = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let hash = if with_hashes {
                hash_file(&path).unwrap_or_default()
            } else {
                String::new()
            };
            out.insert(name, (meta.len(), hash));
        }
    }
    Ok(out)
}

/// The total size of a tree.
pub fn tree_size(root: &Path, skip: Option<&Path>) -> u64 {
    let Ok(files) = inventory(root, skip, false) else {
        return 0;
    };
    files.values().map(|e| e.0).sum()
}

/// Rewrite the two paths in an environment file.
///
/// The file is read line by line and only the two lines that name the
/// paths are touched; the comments and the order survive, because
/// somebody wrote them.
pub fn update_env_file(path: &Path, storage: &Path, data: Option<&Path>) -> Result<()> {
    let original = fs::read_to_string(path).unwrap_or_default();
    let mut lines: Vec<String> = original.lines().map(|l| l.to_string()).collect();
    let storage_line = format!("STORAGE_PATH={}", storage.display());
    let data_line = data.map(|d| format!("SFM_DATA_DIR={}", d.display()));

    let mut storage_written = false;
    let mut data_written = false;
    for line in lines.iter_mut() {
        let trimmed = line.trim();
        if trimmed.starts_with("STORAGE_PATH=") && !trimmed.starts_with('#') {
            *line = storage_line.clone();
            storage_written = true;
        } else if trimmed.starts_with("SFM_DATA_DIR=") && !trimmed.starts_with('#') {
            if let Some(ref value) = data_line {
                *line = value.clone();
                data_written = true;
            }
        }
    }
    if !storage_written {
        lines.push(storage_line);
    }
    if let Some(ref value) = data_line {
        if !data_written {
            lines.push(value.clone());
        }
    }

    let mut text = lines.join("\n");
    if !text.ends_with('\n') {
        text.push('\n');
    }
    if path.exists() {
        fs::copy(path, path.with_extension("bak"))?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Write one value into the environment file.
///
/// The file belongs to the deployment, and the service reads it when
/// it starts.  A line that is there already is replaced; one that is
/// not there is added.  The old file is kept next to the new one.
pub fn set_env_value(path: &Path, key: &str, value: &str) -> Result<()> {
    let original = fs::read_to_string(path).unwrap_or_default();
    let mut lines: Vec<String> = original.lines().map(|l| l.to_string()).collect();
    let prefix = format!("{key}=");
    let mut written = false;
    for line in lines.iter_mut() {
        let trimmed = line.trim();
        if trimmed.starts_with(&prefix) && !trimmed.starts_with('#') {
            *line = format!("{prefix}{value}");
            written = true;
        }
    }
    if !written {
        lines.push(format!("{prefix}{value}"));
    }
    let mut text = lines.join("\n");
    if !text.ends_with('\n') {
        text.push('\n');
    }
    if path.exists() {
        fs::copy(path, path.with_extension("bak"))?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Rewrite the directories a unit is allowed to write to.
///
/// The unit says which directories the service may write to, and after
/// a migration that is not what it said before.  Without this the
/// service comes back up against a read-only root, because
/// ProtectSystem=strict is doing its job.
pub fn update_unit_paths(
    unit: &str,
    storage: &Path,
    manager: &Path,
    backup: Option<&Path>,
) -> Result<()> {
    let file = Path::new("/etc/systemd/system").join(format!("{unit}.service"));
    let text = fs::read_to_string(&file)
        .map_err(|e| anyhow!("读不了单元文件 {}：{e}", file.display()))?;
    // The dash in front of the storage root says "this one may be
    // missing": the root can be on a disk that is unplugged, and a
    // service that refuses to start because a path is not there
    // cannot tell anybody what is wrong.  The manager directory has no
    // dash: it is on the machine's own disk, and systemd making it on
    // the first start is what lets a fresh installation work.
    // The backup directory is on a disk that can be unplugged, so it
    // has the dash as well.  Without it the service could not start
    // while the backup disk is not there.
    let mut value = format!("-{} {}", storage.display(), manager.display());
    if let Some(backup) = backup {
        value.push_str(&format!(" -{}", backup.display()));
    }

    let mut lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    let mut written = false;
    let mut insert_after: Option<usize> = None;
    for (index, line) in lines.iter_mut().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("ReadWritePaths=") {
            *line = format!("ReadWritePaths={value}");
            written = true;
        } else if trimmed.starts_with("ProtectSystem=")
            || trimmed.starts_with("ProtectHome=")
            || trimmed.starts_with("ProtectKernelModules=")
        {
            insert_after = Some(index);
        }
    }
    if !written {
        // The order matters: systemd applies the path rules in the order
        // they appear, so the writable directories have to come after
        // the ones that make everything read-only.
        match insert_after {
            Some(index) => lines.insert(index + 1, format!("ReadWritePaths={value}")),
            None => lines.push(format!("ReadWritePaths={value}")),
        }
    }

    let mut out = lines.join("\n");
    if !out.ends_with('\n') {
        out.push('\n');
    }
    let tmp = file.with_extension("tmp");
    fs::write(&tmp, out)?;
    fs::rename(&tmp, &file)?;
    daemon_reload()?;
    Ok(())
}

/// The user a unit runs as.
/// Where the unit file says the repository is.
///
/// The unit is rendered from a template that lives in the repository,
/// so the repository is one line above it: the working directory of
/// the service.
fn unit_repo(unit: &str) -> Option<PathBuf> {
    let file = Path::new("/etc/systemd/system").join(format!("{unit}.service"));
    let text = fs::read_to_string(file).ok()?;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(value) = trimmed.strip_prefix("WorkingDirectory=") {
            let value = value.trim();
            if !value.is_empty() {
                return Some(PathBuf::from(value));
            }
        }
    }
    None
}

/// Render the unit again from the template.
///
/// The unit on the machine is rendered from the template in the
/// repository, and the paths in it come from the env file.  So after
/// the env file has been changed, the unit is rendered again rather
/// than patched: that way the file on the machine and the template
/// cannot say different things about the same paths.
///
/// When the repository is not where it should be -- a machine that was
/// set up by hand, or one that was moved -- there is no template to
/// render from, and the unit is patched in place as it always was.
pub fn render_unit(unit: &str, env_file: &Path) -> Result<bool> {
    let Some(repo) = unit_repo(unit) else {
        return Ok(false);
    };
    let script = repo.join("deploy").join("install-unit.sh");
    if !script.exists() {
        return Ok(false);
    }
    println!("从模板重新渲染单元 {}", unit);
    let status = std::process::Command::new("bash")
        .arg(&script)
        .env("UNIT_NAME", unit)
        .env("SFM_ENV_FILE", env_file)
        .status()
        .map_err(|e| anyhow!("跑不了 {}：{e}", script.display()))?;
    if !status.success() {
        bail!("渲染单元失败：{}", script.display());
    }
    Ok(true)
}

pub fn unit_user(unit: &str) -> Option<String> {
    let file = Path::new("/etc/systemd/system").join(format!("{unit}.service"));
    let text = fs::read_to_string(file).ok()?;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(value) = trimmed.strip_prefix("User=") {
            let value = value.trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

/// The number a user is, from the passwd file.
#[cfg(unix)]
fn uid_gid_of(user: &str) -> Option<(u32, u32)> {
    let text = fs::read_to_string("/etc/passwd").ok()?;
    for line in text.lines() {
        let mut fields = line.split(':');
        let name = fields.next()?;
        if name != user {
            continue;
        }
        // name:password:uid:gid:gecos:home:shell
        fields.next()?;
        let uid = fields.next()?;
        let gid = fields.next()?;
        return Some((uid.parse().ok()?, gid.parse().ok()?));
    }
    None
}

/// Give a directory to a user.
#[cfg(unix)]
pub fn set_owner_to(path: &Path, user: &str) -> Result<()> {
    use std::os::unix::fs::chown;
    let (uid, gid) = uid_gid_of(user).ok_or_else(|| anyhow!("找不到用户 {user}"))?;
    chown(path, Some(uid), Some(gid))
        .with_context(|| format!("改不了 {} 的属主", path.display()))?;
    Ok(())
}

#[cfg(not(unix))]
pub fn set_owner_to(_path: &Path, _user: &str) -> Result<()> {
    Ok(())
}

/// Options of the `migrate-root` command.
pub struct Options {
    pub to: PathBuf,
    pub manager: Option<PathBuf>,
    pub env_file: Option<PathBuf>,
    pub dry_run: bool,
    pub with_hashes: bool,
    pub systemd: Option<String>,
    pub force: bool,
}

/// The command.
pub fn run(argv: &[String]) -> Result<()> {
    let options = parse_args(argv)?;
    let cwd = std::env::current_dir()?;

    // Where the service reads its configuration from.  The shell the
    // command runs in does not have the service's environment, so the
    // paths the service actually uses come from that file.
    let env_file = options.env_file.clone().unwrap_or_else(default_env_file);
    let from_file = read_env_file(&env_file);

    // Without the file and without an environment of its own, the
    // command does not know where the netdisk is -- and guessing would
    // mean moving the wrong directory.
    if !env_file.exists() && std::env::var("STORAGE_PATH").is_err() {
        bail!(
            "找不到配置文件 {}，也不知道 STORAGE_PATH 是多少。\n\
             用 --env-file <文件> 指明，或者把 STORAGE_PATH 设进环境里。",
            env_file.display()
        );
    }

    let current_storage = pick_path("STORAGE_PATH", &from_file, &cwd, "./data")?
        .unwrap_or_else(|| absolute(Path::new("./data"), &cwd));
    let current_manager = pick_path("SFM_DATA_DIR", &from_file, &cwd, "")?
        .unwrap_or_else(|| current_storage.join(".simplefilemanager"));

    let to = absolute(&options.to, &cwd);
    let manager_arg = options.manager.as_ref().map(|m| absolute(m, &cwd));

    let manager_inside = resolved(&current_manager).starts_with(resolved(&current_storage));
    let new_manager = match manager_arg.clone() {
        Some(m) => m,
        // The manager directory sits inside the storage root and no new
        // home was given: it travels with the files.
        None if manager_inside => to.join(".simplefilemanager"),
        None => current_manager.clone(),
    };

    println!("存储根: {}", current_storage.display());
    println!("管理目录: {}", current_manager.display());
    println!("新的存储根: {}", to.display());
    println!("新的管理目录: {}", new_manager.display());

    // --- 前置检查 ---
    // The manager directory travels with the files only when it sits
    // inside the storage root and no new home was given for it.
    let skip_manager = match manager_arg {
        Some(_) if manager_inside => Some(current_manager.clone()),
        _ => None,
    };
    let needed = tree_size(&current_storage, skip_manager.as_deref())
        + if manager_arg.is_some() && manager_inside {
            tree_size(&current_manager, None)
        } else {
            0
        };

    let mut problems: Vec<String> = Vec::new();
    if !current_storage.exists() {
        problems.push(format!(
            "当前的存储根不存在：{}",
            current_storage.display()
        ));
    }
    if !current_manager.exists() {
        problems.push(format!(
            "当前的管理目录不存在：{}",
            current_manager.display()
        ));
    }
    if resolved(&to) == resolved(&current_storage) {
        problems.push("目标就是当前的存储根".into());
    }
    if resolved(&to).starts_with(resolved(&current_storage)) {
        problems.push("目标在当前存储根里面，不能作为新的存储根".into());
    }
    if resolved(&current_storage).starts_with(resolved(&to)) {
        problems.push("当前存储根在目标里面，迁移会把源一起搬走".into());
    }
    if manager_arg.is_some() && resolved(&new_manager).starts_with(resolved(&current_storage)) {
        problems.push("新的管理目录在当前存储根里面，它会跟着文件一起搬走".into());
    }
    if to.exists() {
        let empty = fs::read_dir(&to)
            .map(|mut d| d.next().is_none())
            .unwrap_or(true);
        if !empty && !options.force {
            problems.push(format!("目标目录不是空的：{}", to.display()));
        }
    }
    for (label, path) in [("存储根", &to), ("管理目录", &new_manager)] {
        if let Some(fstype) = filesystem_of(&path) {
            if REFUSED_FILESYSTEMS.contains(&fstype.as_str()) {
                if label == "管理目录" {
                    problems.push(format!(
                        "管理目录所在的文件系统是 {fstype}，SQLite 在上面不能正常工作（需要 POSIX 文件锁）"
                    ));
                } else {
                    println!("注意：存储根在 {fstype} 上，放文件没问题，但管理目录不能跟着过去");
                }
            }
        }
    }
    if let Some(free) = free_space(&to) {
        if free < needed + needed / 10 {
            problems.push(format!(
                "目标可用空间 {} 不够，需要约 {}",
                human(free),
                human(needed + needed / 10)
            ));
        }
    }
    if !problems.is_empty() {
        for problem in &problems {
            eprintln!("  ✗ {problem}");
        }
        bail!("前置检查没有通过");
    }

    // The databases must not be in use.  SQLite in WAL mode lets two
    // connections share a file, so a lock that is not there does not
    // prove the service is stopped -- the copy checks the write-ahead
    // log again afterwards.
    let wal = current_manager.join("app.db-wal");

    if options.dry_run {
        println!("\n--dry-run：只检查，不动手。以上检查通过。");
        return Ok(());
    }

    // --- 停服务 ---
    let mut stopped = false;
    if let Some(unit) = &options.systemd {
        println!("\n停服务 {} ...", unit);
        systemctl(unit, &["stop"])?;
        stopped = true;
    }

    let result = (|| -> Result<()> {
        // The stamp is taken after the service has stopped: a clean
        // shutdown checkpoints the write-ahead log, and that is not
        // the service writing.
        let wal_before = file_stamp(&wal);

        println!("\n复制文件到 {}", to.display());
        fs::create_dir_all(&to)?;
        let stats = copy_tree(&current_storage, &to, skip_manager.as_deref())?;
        println!(
            "  {} 个文件，{} 个目录，{}",
            stats.files,
            stats.dirs,
            human(stats.bytes)
        );

        if let Some(target_manager) = &manager_arg {
            println!("复制管理目录到 {}", target_manager.display());
            fs::create_dir_all(target_manager)?;
            let mstats = copy_tree(&current_manager, target_manager, None)?;
            println!("  {} 个文件，{}", mstats.files, human(mstats.bytes));
        }

        println!("\n校验 ...");
        let cmp = compare_trees(&current_storage, &to, skip_manager.as_deref(), options.with_hashes)?;
        if !cmp.is_clean() {
            bail!(
                "校验没有通过：少了 {} 个，多了 {} 个，{} 个对不上",
                cmp.missing.len(),
                cmp.extra.len(),
                cmp.different.len()
            );
        }
        println!(
            "  {} 个文件，{}，内容一致",
            cmp.files,
            human(cmp.bytes)
        );

        if let Some(target_manager) = &manager_arg {
            let mcmp = compare_trees(&current_manager, target_manager, None, options.with_hashes)?;
            if !mcmp.is_clean() {
                bail!("管理目录校验没有通过");
            }
            println!("  管理目录内容一致");
        }

        // The service must have been quiet all along.
        if let (Some(before), Some(after)) = (wal_before, file_stamp(&wal)) {
            if before != after {
                bail!("复制期间 app.db-wal 变了，说明服务还在写，请先停服务再迁移");
            }
        }

        println!("\n写配置文件 {}", env_file.display());
        update_env_file(&env_file, &to, Some(&new_manager))?;

        if let Some(unit) = &options.systemd {
            // The unit says which directories the service may write to,
            // and it has to say the new ones.  Without this the service
            // comes back up against a read-only root, because
            // ProtectSystem=strict is doing its job.
            // The unit is rendered from the template in the repository,
            // and the paths in it come from the env file that was just
            // written.  So it is rendered again rather than patched.
            // Only when there is no template to render from -- a
            // machine set up by hand -- is it patched in place.
            if !render_unit(unit, &env_file)? {
                println!("改单元 {} 的可写目录", unit);
                update_unit_paths(unit, &to, &new_manager, None)?;
            }

            // The roots themselves have to belong to the user the
            // service runs as.  They were made by whoever ran the
            // command, and the service is not that person: it would
            // find a directory it cannot write to, and a database it
            // cannot open.
            if let Some(user) = unit_user(unit) {
                println!("把新的根目录交给 {}", user);
                set_owner_to(&to, &user)?;
                set_owner_to(&new_manager, &user)?;
            }
        }
        // The device the new storage root is on is written down, so
        // that a disk that is unplugged later can be told from a
        // netdisk that is empty.
        if let Some(device) = crate::storage::device_of(&to) {
            let _ = fs::write(new_manager.join("storage-device"), device.to_string());
        }

        Ok(())
    })();

    match result {
        Ok(()) => {
            if stopped {
                if let Some(unit) = &options.systemd {
                    println!("\n起服务 {} ...", unit);
                    systemctl(unit, &["start"])?;
                }
            }
            println!("\n迁移完成。");
            println!("  存储根: {}", to.display());
            println!("  管理目录: {}", new_manager.display());
            println!("  旧数据还在原处，确认无误后可以删掉：{}", current_storage.display());
            Ok(())
        }
        Err(e) => {
            eprintln!("\n迁移失败：{e}");
            if stopped {
                if let Some(unit) = &options.systemd {
                    eprintln!("把配置和单元改回原来的样子，再重启服务 ...");
                    let _ = update_env_file(&env_file, &current_storage, Some(&current_manager));
                    if !render_unit(unit, &env_file).unwrap_or(false) {
                        let _ = update_unit_paths(unit, &current_storage, &current_manager, None);
                    }
                    let _ = systemctl(unit, &["start"]);
                }
            }
            Err(e)
        }
    }
}

fn parse_args(argv: &[String]) -> Result<Options> {
    let mut to: Option<PathBuf> = None;
    let mut manager = None;
    let mut env_file = None;
    let mut dry_run = false;
    let mut with_hashes = true;
    let mut systemd = None;
    let mut force = false;
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--to" => {
                i += 1;
                to = Some(PathBuf::from(value(argv, i, "--to")?));
            }
            "--manager" => {
                i += 1;
                manager = Some(PathBuf::from(value(argv, i, "--manager")?));
            }
            "--env-file" => {
                i += 1;
                env_file = Some(PathBuf::from(value(argv, i, "--env-file")?));
            }
            "--systemd" => {
                i += 1;
                systemd = Some(value(argv, i, "--systemd")?);
            }
            "--dry-run" => dry_run = true,
            "--no-hash" => with_hashes = false,
            "--force" => force = true,
            "-h" | "--help" => {
                println!("{}", HELP);
                std::process::exit(0);
            }
            other => bail!("不认识的参数：{other}"),
        }
        i += 1;
    }
    Ok(Options {
        to: to.ok_or_else(|| anyhow!("要给出新的存储根：--to <目录>"))?,
        manager,
        env_file,
        dry_run,
        with_hashes,
        systemd,
        force,
    })
}

/// The value that follows a flag.
fn value(argv: &[String], index: usize, name: &str) -> Result<String> {
    argv.get(index)
        .cloned()
        .ok_or_else(|| anyhow!("{name} 后面要跟一个值"))
}

const HELP: &str = "\
把网盘搬到别的地方。

用法：
  sfm-rs migrate-root --to <目录> [选项]

选项：
  --to <目录>        新的存储根（必填）
  --manager <目录>   新的管理目录。给了它，数据库就不跟着文件走
  --env-file <文件>  要改的配置文件，默认 ~/.config/sfm-rs.env
  --systemd <单元>   迁移前后停、起这个 systemd 单元
  --dry-run          只做检查，不动手
  --no-hash          校验时不算哈希，只比文件名和大小
  --force            目标目录不空也继续
";

pub fn default_env_file() -> PathBuf {
    if let Ok(explicit) = std::env::var("SFM_ENV_FILE") {
        if !explicit.trim().is_empty() {
            return PathBuf::from(explicit.trim());
        }
    }
    // The command has to be run with sudo, because it stops the
    // service.  Under sudo the home directory is root's, and the
    // configuration file belongs to the user the service runs as, so
    // it is looked for in that user's home.
    if let Ok(user) = std::env::var("SUDO_USER") {
        let user = user.trim();
        if !user.is_empty() && user != "root" {
            if let Some(home) = home_of(user) {
                let candidate = home.join(".config/sfm-rs.env");
                if candidate.exists() {
                    return candidate;
                }
            }
        }
    }
    let home = std::env::var("HOME").unwrap_or_default();
    Path::new(&home).join(".config/sfm-rs.env")
}

/// The home directory of a user, from the passwd file.
pub fn home_of(user: &str) -> Option<PathBuf> {
    let text = std::fs::read_to_string("/etc/passwd").ok()?;
    for line in text.lines() {
        let mut fields = line.split(':');
        let name = fields.next()?;
        if name != user {
            continue;
        }
        // name:password:uid:gid:gecos:home:shell
        for _ in 0..4 {
            fields.next()?;
        }
        let home = fields.next()?;
        if home.is_empty() {
            return None;
        }
        return Some(PathBuf::from(home));
    }
    None
}

/// The path a service uses, from its own environment first and from the
/// configuration file second.
pub fn pick_path(
    key: &str,
    from_file: &BTreeMap<String, String>,
    cwd: &Path,
    fallback: &str,
) -> Result<Option<PathBuf>> {
    let raw = match std::env::var(key) {
        Ok(v) if !v.trim().is_empty() => v,
        _ => match from_file.get(key) {
            Some(v) if !v.trim().is_empty() => v.clone(),
            _ => {
                if fallback.is_empty() {
                    return Ok(None);
                }
                fallback.to_string()
            }
        },
    };
    let path = absolute(Path::new(raw.trim()), cwd);
    Ok(Some(path))
}

pub fn absolute(path: &Path, cwd: &Path) -> PathBuf {
    if path.is_absolute() {
        normalize_lexically(path)
    } else {
        normalize_lexically(&cwd.join(path))
    }
}

/// The size and modification time of a file, or None if it is not there.
pub fn file_stamp(path: &Path) -> Option<(u64, Option<std::time::SystemTime>)> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()))
}

/// The free space on the filesystem a path lives on.
pub fn free_space(path: &Path) -> Option<u64> {
    let mut probe = path.to_path_buf();
    while !probe.exists() {
        if !probe.pop() {
            return None;
        }
    }
    fs2::available_space(&probe).ok()
}

/// A number a person can read.
pub fn human(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// Tell systemd to do something with a unit.
pub fn systemctl(unit: &str, action: &[&str]) -> Result<()> {
    let status = Command::new("systemctl")
        .args(action)
        .arg(unit)
        .status()
        .map_err(|e| anyhow!("调用 systemctl 失败：{e}"))?;
    if !status.success() {
        bail!("systemctl {} {} 失败了", action.join(" "), unit);
    }
    Ok(())
}

/// Ask systemd to read the unit files again.  This one takes no unit:
/// it reloads all of them.
pub fn daemon_reload() -> Result<()> {
    let status = Command::new("systemctl")
        .arg("daemon-reload")
        .status()
        .map_err(|e| anyhow!("调用 systemctl 失败：{e}"))?;
    if !status.success() {
        bail!("systemctl daemon-reload 失败了");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sfm-rootmigrate-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_tree_is_copied_and_the_copy_matches() {
        let src = temp_dir("copy-src");
        let dst = temp_dir("copy-dst");
        fs::create_dir_all(src.join("健康档案")).unwrap();
        fs::write(src.join("健康档案/饮食记录.md"), "今天吃了牛肉\n").unwrap();
        fs::write(src.join("个人信息.md"), "身高 178\n").unwrap();

        let stats = copy_tree(&src, &dst, None).unwrap();
        assert_eq!(stats.files, 2);

        let cmp = compare_trees(&src, &dst, None, true).unwrap();
        assert!(cmp.is_clean(), "{cmp:?}");
        assert_eq!(cmp.files, 2);
    }

    #[test]
    fn the_manager_directory_can_be_left_out_of_the_copy() {
        let src = temp_dir("skip-src");
        let dst = temp_dir("skip-dst");
        fs::create_dir_all(src.join(".simplefilemanager")).unwrap();
        fs::write(src.join(".simplefilemanager/app.db"), "db").unwrap();
        fs::write(src.join("a.txt"), "a").unwrap();

        copy_tree(&src, &dst, Some(&src.join(".simplefilemanager"))).unwrap();

        assert!(dst.join("a.txt").exists());
        assert!(!dst.join(".simplefilemanager").exists());
    }

    #[test]
    fn a_copy_that_lost_a_file_is_not_clean() {
        let src = temp_dir("diff-src");
        let dst = temp_dir("diff-dst");
        fs::write(src.join("a.txt"), "a").unwrap();
        fs::write(src.join("b.txt"), "b").unwrap();
        copy_tree(&src, &dst, None).unwrap();
        fs::remove_file(dst.join("b.txt")).unwrap();

        let cmp = compare_trees(&src, &dst, None, true).unwrap();
        assert!(!cmp.is_clean());
        assert_eq!(cmp.missing.len(), 1);
    }

    #[test]
    fn a_copy_with_different_content_is_not_clean() {
        let src = temp_dir("hash-src");
        let dst = temp_dir("hash-dst");
        fs::write(src.join("a.txt"), "a").unwrap();
        copy_tree(&src, &dst, None).unwrap();
        fs::write(dst.join("a.txt"), "b").unwrap();

        let cmp = compare_trees(&src, &dst, None, true).unwrap();
        assert!(!cmp.is_clean());
        assert_eq!(cmp.different.len(), 1);
    }

    #[test]
    fn a_read_only_file_is_copied_and_stays_read_only() {
        let src = temp_dir("ro-src");
        let dst = temp_dir("ro-dst");
        let file = src.join("只读.md");
        fs::write(&file, "内容\n").unwrap();
        let mut perms = fs::metadata(&file).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&file, perms).unwrap();

        copy_tree(&src, &dst, None).unwrap();

        assert!(dst.join("只读.md").exists());
        assert!(fs::metadata(dst.join("只读.md"))
            .unwrap()
            .permissions()
            .readonly());
        let cmp = compare_trees(&src, &dst, None, true).unwrap();
        assert!(cmp.is_clean(), "{cmp:?}");
    }

    #[test]
    fn the_configuration_file_keeps_its_comments() {
        let dir = temp_dir("env");
        let file = dir.join("sfm-rs.env");
        fs::write(
            &file,
            "# 这是注释\nSTORAGE_PATH=/old/data\nSFM_BIND=0.0.0.0:16084\n",
        )
        .unwrap();

        update_env_file(&file, Path::new("/new/data"), Some(Path::new("/var/lib/sfm"))).unwrap();

        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("# 这是注释"));
        assert!(text.contains("SFM_BIND=0.0.0.0:16084"));
        assert!(text.contains("STORAGE_PATH=/new/data"));
        assert!(text.contains("SFM_DATA_DIR=/var/lib/sfm"));
    }

    #[test]
    fn a_path_from_a_file_is_read_the_way_systemd_reads_it() {
        let dir = temp_dir("read");
        let file = dir.join("env");
        fs::write(&file, "# comment\n\nSTORAGE_PATH=/a/b\nSFM_DATA_DIR=\"/c/d\"\n").unwrap();
        let map = read_env_file(&file);
        assert_eq!(map.get("STORAGE_PATH").map(String::as_str), Some("/a/b"));
        assert_eq!(map.get("SFM_DATA_DIR").map(String::as_str), Some("/c/d"));
    }
}
