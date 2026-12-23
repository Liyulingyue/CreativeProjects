//! Whether the storage root is really there.
//!
//! The storage root is usually a disk of its own: a USB drive that is
//! plugged in and out.  When it is not plugged in, the path is still
//! there -- it is a directory on the system disk, empty -- and the
//! service would happily treat it as a netdisk with nothing in it.
//!
//! That is the worst kind of wrong.  The files are not gone, the disk
//! is simply not there, and the difference matters: one is a disaster
//! and the other is a cable.
//!
//! So the service asks two questions.  Is the path there? And is it
//! still on the disk it was on?  The answer is written down when the
//! root is set up, and compared afterwards.
//!
//! When the answer is "not there", the service does not refuse to
//! start: a person has to be able to log in and read what is wrong.
//! What it does is stop writing, stop indexing, and say so.

use crate::error::{AppError, AppResult};
use crate::state::AppState;
use std::path::Path;

/// How the storage root is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// It is there, and it is on the disk it was on.
    Ready,
    /// The path is not there at all.
    Missing,
    /// The path is there, but it is not the disk: the drive was
    /// unplugged and this is an empty directory on the system disk.
    NotMounted,
}

impl Status {
    pub fn is_ready(&self) -> bool {
        matches!(self, Status::Ready)
    }

    /// What to say about it, in words a person can act on.
    pub fn reason(&self) -> Option<&'static str> {
        match self {
            Status::Ready => None,
            Status::Missing => Some("存储根这个路径不在了"),
            Status::NotMounted => Some("存储根所在的硬盘没有挂上，现在看到的是本机上的一个空目录"),
        }
    }
}

/// The filesystems that do not keep Unix permissions, and do not
/// distinguish upper case from lower case.
const WINDOWS_FILESYSTEMS: [&str; 6] = ["exfat", "vfat", "ntfs", "ntfs3", "msdos", "fuseblk"];

/// The device a path lives on.
///
/// On Linux this is the number the kernel gives the filesystem the
/// path is on.  Two paths on the same disk have the same number; the
/// same path on a different disk does not.
#[cfg(unix)]
pub fn device_of(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|m| m.dev())
}

/// Windows does not have devices in this sense: the drive letter is
/// the disk, and it is either there or it is not.
///
/// The number is a fiction, but it is the same fiction everywhere, so
/// that "the path is not there" can still be told from "the path is
/// on another disk".
#[cfg(not(unix))]
pub fn device_of(_path: &Path) -> Option<u64> {
    Some(0)
}

/// The filesystem's own name: its UUID, when it has one.
///
/// The device number changes when the machine is rebooted and the
/// drives come up in another order -- which is exactly what happens to
/// a drive in a USB box.  The UUID does not: it belongs to the disk
/// itself, and it says the same thing whether the disk is /dev/sda
/// today or /dev/sdb tomorrow.
///
/// When the filesystem has no UUID -- a tmpfs, or something that was
/// made by hand -- the device number is used instead, which is worse
/// but better than nothing.
#[cfg(unix)]
pub fn filesystem_id(path: &Path) -> Option<String> {
    if let Some(uuid) = uuid_of(path) {
        return Some(uuid);
    }
    device_of(path).map(|d| d.to_string())
}

#[cfg(not(unix))]
pub fn filesystem_id(_path: &Path) -> Option<String> {
    Some("0".to_string())
}

/// The UUID of the filesystem the path is on.
///
/// It is found by looking at what `/proc/mounts` says the path is on,
/// and then at what `/dev/disk/by-uuid` calls that device.
#[cfg(unix)]
fn uuid_of(path: &Path) -> Option<String> {
    let mounts = std::fs::read_to_string("/proc/mounts").ok()?;
    let mut best: Option<(usize, String)> = None;
    for line in mounts.lines() {
        let mut parts = line.split_whitespace();
        let (device, mount) = match (parts.next(), parts.next()) {
            (Some(a), Some(b)) => (a, b),
            _ => continue,
        };
        let mount = unescape_octal(mount);
        let mount_path = Path::new(&mount);
        if !path.starts_with(mount_path) {
            continue;
        }
        let depth = mount_path.components().count();
        if best.as_ref().is_none_or(|(d, _)| depth > *d) {
            best = Some((depth, device.to_string()));
        }
    }
    let (_, device) = best?;
    let device = Path::new(&device);
    let entries = std::fs::read_dir("/dev/disk/by-uuid").ok()?;
    for entry in entries.flatten() {
        let Ok(target) = std::fs::read_link(entry.path()) else {
            continue;
        };
        // The links are relative ("../../sda1"), and what /proc/mounts
        // says is absolute ("/dev/sda1"), so both are made absolute
        // before they are compared.  A UUID that cannot be found is
        // worse than the device number, which at least is something.
        let target = std::fs::canonicalize(&target).unwrap_or(target);
        let device = std::fs::canonicalize(device).unwrap_or_else(|_| device.to_path_buf());
        if target == device {
            return Some(entry.file_name().to_string_lossy().to_string());
        }
    }
    None
}

/// The filesystem the path is on, as it is written in `/proc/mounts`.
pub fn filesystem_of(path: &Path) -> Option<String> {
    let mounts = std::fs::read_to_string("/proc/mounts").ok()?;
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
    String::from_utf8_lossy(&out).to_string()
}

/// Whether the disk keeps upper case and lower case apart.
///
/// On such a disk "报告.md" and "报告.MD" are one file, and the
/// netdisk would show two paths for one thing.
#[cfg(unix)]
pub fn is_case_insensitive(state: &AppState) -> bool {
    filesystem_of(&state.cfg.storage_root)
        .map(|fstype| WINDOWS_FILESYSTEMS.contains(&fstype.as_str()))
        .unwrap_or(false)
}

/// Windows does not tell upper case from lower case either.
#[cfg(not(unix))]
pub fn is_case_insensitive(_state: &AppState) -> bool {
    true
}

/// Whether the disk keeps Unix permissions.
pub fn keeps_permissions(state: &AppState) -> bool {
    filesystem_of(&state.cfg.storage_root)
        .map(|fstype| !WINDOWS_FILESYSTEMS.contains(&fstype.as_str()))
        .unwrap_or(true)
}

/// Where the device of the storage root is written down.
fn record_file(state: &AppState) -> std::path::PathBuf {
    state.cfg.data_dir.join("storage-filesystem")
}

/// What was written down about the storage root: the device it was on,
/// and the path it was at.
///
/// The path matters as much as the device.  A root that has moved is
/// not a disk that was unplugged: it is a different place, and the
/// old answer is not the right answer any more.
#[cfg(unix)]
pub struct Recorded {
    /// The filesystem's UUID, or its device number when it has none.
    pub id: String,
    pub path: String,
}

/// Read what was written down about the storage root.
#[cfg(unix)]
fn recorded(state: &AppState) -> Option<Recorded> {
    let raw = std::fs::read_to_string(record_file(state)).ok()?;
    let (id, path) = raw.trim().split_once('\n')?;
    Some(Recorded {
        id: id.trim().to_string(),
        path: path.trim().to_string(),
    })
}

/// Write down the device the storage root is on, and where it is.
pub fn remember_device(state: &AppState) {
    let Some(id) = filesystem_id(&state.cfg.storage_root) else {
        return;
    };
    let path = state.cfg.storage_root.to_string_lossy().to_string();
    let _ = std::fs::write(record_file(state), format!("{id}\n{path}"));
}

/// How the storage root is doing, before there is a service to ask.
///
/// The state is built before the service exists, and the state wants
/// to know whether it may make directories in the storage root.
pub fn status_probe(cfg: &crate::config::Config) -> Status {
    let Some(current) = filesystem_id(&cfg.storage_root) else {
        return Status::Missing;
    };
    let path = cfg.storage_root.to_string_lossy().to_string();
    let recorded = std::fs::read_to_string(cfg.data_dir.join("storage-device"))
        .ok()
        .and_then(|raw| {
            let (id, was_path) = raw.trim().split_once('\n')?;
            Some((id.trim().to_string(), was_path.trim().to_string()))
        });
    match recorded {
        Some((was, was_path)) if was != current => {
            if was_path != path {
                Status::Ready
            } else {
                // The root is at the same path but on another
                // filesystem: if that is the machine's own disk, then
                // the disk that was there was unplugged.
                let manager = filesystem_id(&cfg.data_dir);
                if manager.as_deref() == Some(current.as_str()) {
                    Status::NotMounted
                } else {
                    Status::Ready
                }
            }
        }
        _ => Status::Ready,
    }
}

/// How the storage root is doing.
///
/// On Windows there is no disk to unplug in this sense, so the
/// question does not arise there.
#[cfg(not(unix))]
pub fn status(_state: &AppState) -> Status {
    Status::Ready
}

/// How the storage root is doing.
#[cfg(unix)]
pub fn status(state: &AppState) -> Status {
    let root = &state.cfg.storage_root;
    let Some(current) = filesystem_id(root) else {
        return Status::Missing;
    };
    let path = root.to_string_lossy().to_string();
    match recorded(state) {
        Some(was) if was.id != current => {
            // The root is on a different disk than it was.  If it has
            // moved to another path as well, then it was moved, and
            // the old answer is no longer the question.  If it is at
            // the same path but on the system disk, then the disk
            // that was there was unplugged; if it is on another disk,
            // then a different disk was plugged in, which is fine.
            if was.path != path {
                Status::Ready
            } else {
                let manager = filesystem_id(&state.cfg.data_dir);
                if manager.as_deref() == Some(current.as_str()) {
                    Status::NotMounted
                } else {
                    Status::Ready
                }
            }
        }
        _ => Status::Ready,
    }
}

/// A description of the storage root, for the page that shows it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Info {
    pub status: String,
    /// What is wrong, when something is.
    pub detail: String,
    pub path: String,
    pub filesystem: String,
    /// Whether the disk keeps upper case and lower case apart.
    pub case_insensitive: bool,
    /// Whether the disk keeps Unix permissions.
    pub keeps_permissions: bool,
}

/// The storage root as it is right now.
pub fn info(state: &AppState) -> Info {
    let status = status(state);
    Info {
        status: match status {
            Status::Ready => "ready",
            Status::Missing => "missing",
            Status::NotMounted => "not_mounted",
        }
        .to_string(),
        detail: status.reason().unwrap_or("").to_string(),
        path: state.cfg.storage_root.to_string_lossy().to_string(),
        filesystem: filesystem_of(&state.cfg.storage_root).unwrap_or_default(),
        case_insensitive: is_case_insensitive(state),
        keeps_permissions: keeps_permissions(state),
    }
}

/// Refuse to write when the storage root is not there.
///
/// Writing to an unplugged root would scatter the files over the
/// system disk, where they would sit next to the real ones and be
/// found -- or lost -- later.
pub fn ensure_writable(state: &AppState) -> AppResult<()> {
    let status = status(state);
    if !status.is_ready() {
        return Err(AppError::ServiceUnavailable(format!(
            "{}。存储根是 {}",
            status.reason().unwrap_or("存储根不可用"),
            state.cfg.storage_root.display()
        )));
    }
    if let Some(problem) = write_problem(&state.cfg.storage_root) {
        return Err(AppError::ServiceUnavailable(problem));
    }
    Ok(())
}

/// Whether the service can write in this directory, and what to say
/// about it if it cannot.
///
/// A disk of Windows' making is mounted with root-only permissions by
/// default, and the service runs as somebody else: every write would
/// fail with a permission error halfway through, which says nothing
/// about what to do about it.  The mount options are what to do about
/// it, so that is what is said.
///
/// The check writes a file and takes it away again.  It is cheap, and
/// it happens only when something is about to be written.
fn write_problem(root: &Path) -> Option<String> {
    let probe = root.join(".sfm-write-probe");
    match std::fs::File::create(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            None
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Some(format!(
            "这个盘不让服务写：挂载参数里的 uid=、gid=、fmask=、dmask= 得给服务运行的那个用户。存储根是 {}",
            root.display()
        )),
        Err(e) if e.raw_os_error() == Some(30) => Some(format!(
            "这个盘是只读的，挂不上或者挂成了 ro。存储根是 {}",
            root.display()
        )),
        // Anything else -- a full disk, a broken disk -- is not
        // something to guess at here: the operation that follows will
        // say what it was.
        Err(_) => None,
    }
}

/// A name that is already taken on a disk that does not tell upper
/// case from lower case.
///
/// On such a disk "报告.md" and "报告.MD" are one file.  Writing the
/// second one overwrites the first, and the netdisk would show two
/// paths for one thing.
pub fn case_conflict(dir: &Path, name: &str) -> Option<String> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let existing = entry.file_name().to_string_lossy().to_string();
        if existing != name && existing.eq_ignore_ascii_case(name) {
            return Some(existing);
        }
    }
    None
}

/// Refuse a name that would collide on a disk that cannot tell them
/// apart.
pub fn ensure_no_case_conflict(state: &AppState, dir: &Path, name: &str) -> AppResult<()> {
    if !is_case_insensitive(state) {
        return Ok(());
    }
    if let Some(existing) = case_conflict(dir, name) {
        return Err(AppError::Conflict(format!(
            "这个盘不区分大小写，已经有「{existing}」了，不能再放一个只差大小写的「{name}」"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn the_same_path_has_the_same_device() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("x"), b"x").unwrap();
        let a = device_of(dir.path()).unwrap();
        let b = device_of(&dir.path().join("x")).unwrap();
        assert_eq!(a, b);
    }

    #[cfg(unix)]
    #[test]
    fn a_path_that_is_not_there_has_no_device() {
        assert_eq!(device_of(Path::new("/nonexistent/sfm/path")), None);
    }

    #[test]
    fn names_that_only_differ_in_case_are_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("报告.md"), b"x").unwrap();
        assert_eq!(
            case_conflict(dir.path(), "报告.MD").as_deref(),
            Some("报告.md")
        );
        assert_eq!(case_conflict(dir.path(), "报告.md"), None);
        assert_eq!(case_conflict(dir.path(), "别的.md"), None);
    }
}
