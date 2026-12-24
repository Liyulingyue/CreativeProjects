//! Moving the cold backup to another place.
//!
//! The page can pick any directory under the one the deployment
//! allows, and it can be changed at any time.  What the page cannot
//! do is move the backup to another disk: the unit says which
//! directories the service may write to, and that is settled when the
//! service starts.  This command is for that.
//!
//! Two ways to move:
//!
//! - **repoint** (the default): the configuration says the backup
//!   lives somewhere else now, and the next cold backup fills that
//!   place from scratch.  Seconds.
//! - **carry it over** (`--move`): what is there now is moved to the
//!   new place.  On the same disk that is a rename and takes no time
//!   at all; across disks it is a copy of a hundred gigabytes, and it
//!   is checked afterwards.
//!
//! The cold backup is a mirror: the netdisk is the only original, and
//! anything that goes wrong here can be made right by running the
//! backup again.  That is why this command does not have to be as
//! careful as `migrate-root`, which moves the original.

use anyhow::{anyhow, bail, Result};
use std::fs;
use std::path::{Path, PathBuf};

use crate::config::read_env_file;
use crate::rootmigrate::{
    absolute, compare_trees, copy_tree, daemon_reload, default_env_file, free_space,
    human, pick_path, render_unit, resolved, set_env_value, set_owner_to, systemctl, tree_size,
    unit_user, update_unit_paths,
};

/// The options of the `migrate-backup` command.
pub struct Options {
    /// Where the cold backup should live.
    pub to: PathBuf,
    /// The directory the backup is allowed to be in.
    ///
    /// When it is not given, the backup root stays as it is if the
    /// new directory is under it, and becomes the new directory
    /// itself otherwise -- which is what moving to another disk
    /// means.
    pub root: Option<PathBuf>,
    pub env_file: Option<PathBuf>,
    /// Whether the existing backup is carried over.
    pub move_data: bool,
    /// Whether the old copy is removed after it was carried over.
    pub delete_old: bool,
    pub dry_run: bool,
    pub with_hashes: bool,
    pub systemd: Option<String>,
    pub force: bool,
}

/// The command.
pub fn run(argv: &[String]) -> Result<()> {
    let options = parse_args(argv)?;
    let cwd = std::env::current_dir()?;

    // The command stops the service and rewrites the unit, so it has
    // to run as root.
    if !is_root() {
        bail!("这个命令要 root 跑：它要停服务、改单元：sudo sfm-rs migrate-backup ...");
    }

    let env_file = options.env_file.clone().unwrap_or_else(default_env_file);
    let from_file = read_env_file(&env_file);

    let storage = pick_path("STORAGE_PATH", &from_file, &cwd, "./data")?
        .unwrap_or_else(|| absolute(Path::new("./data"), &cwd));
    let manager = pick_path("SFM_DATA_DIR", &from_file, &cwd, "")?
        .unwrap_or_else(|| storage.join(".simplefilemanager"));
    let current_root = pick_path("SFM_BACKUP_ROOT", &from_file, &cwd, "")?;
    let current_path = cold_backup_path(&manager)
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty());

    let to = absolute(&options.to, &cwd);
    // The new root: the one that is there now when the new directory
    // is under it, and the new directory itself otherwise.
    let new_root = match &options.root {
        Some(root) => absolute(root, &cwd),
        None => match &current_root {
            Some(root) if resolved(&to).starts_with(resolved(root)) => root.clone(),
            _ => to.clone(),
        },
    };

    println!("网盘目录: {}", storage.display());
    println!("管理目录: {}", manager.display());
    match &current_root {
        Some(root) => println!("现在的允许目录: {}", root.display()),
        None => println!("现在的允许目录: （没有，冷备是关着的）"),
    }
    match &current_path {
        Some(path) => println!("现在的冷备目录: {}", path.display()),
        None => println!("现在的冷备目录: （还没有设）"),
    }
    println!("新的允许目录: {}", new_root.display());
    println!("新的冷备目录: {}", to.display());

    // --- 前置检查 ---
    let mut problems: Vec<String> = Vec::new();

    if options.to.to_string_lossy().contains("..") {
        problems.push("新的冷备目录里有 .. ：那会指到别处去".into());
    }
    if !resolved(&to).starts_with(resolved(&new_root)) {
        problems.push(format!(
            "新的冷备目录不在新的允许目录 {} 下面",
            new_root.display()
        ));
    }
    for (label, root) in [("网盘目录", &storage), ("管理目录", &manager)] {
        if resolved(&to).starts_with(resolved(root)) {
            problems.push(format!("新的冷备目录不能放在{label}里面：{}", to.display()));
        }
        if resolved(root).starts_with(resolved(&to)) {
            problems.push(format!(
                "{label}在新的冷备目录里面，镜像会把源一起删掉",
            ));
        }
    }
    // The backup has to be on another disk: on the system's own disk
    // it does not survive the disk.
    if let (Some(target), Some(system)) = (
        crate::storage::filesystem_id(&to),
        crate::storage::filesystem_id(Path::new("/")),
    ) {
        if target == system {
            problems.push(
                "新的冷备目录现在还在系统盘上（目标盘是不是没插上？）：备份跟系统在同一条命上就白备了"
                    .into(),
            );
        }
    }
    if to.exists() {
        let empty = fs::read_dir(&to)
            .map(|mut d| d.next().is_none())
            .unwrap_or(true);
        if !empty && !options.force {
            problems.push(format!("目标目录不是空的：{}", to.display()));
        }
    }
    if let Some(old) = &current_path {
        if resolved(old) == resolved(&to) {
            problems.push("新的冷备目录就是现在的冷备目录".into());
        }
        if resolved(&to).starts_with(resolved(old)) || resolved(old).starts_with(resolved(&to)) {
            problems.push("新的冷备目录和现在的冷备目录一个包着另一个".into());
        }
    }

    // What moving the data would cost.
    if options.move_data {
        match &current_path {
            None => problems.push("现在没有冷备可以搬".into()),
            Some(old) => {
                if !old.exists() {
                    problems.push(format!("现在的冷备目录不存在：{}", old.display()));
                } else {
                    let needed = tree_size(old, None);
                    let same_disk = match (
                        crate::storage::filesystem_id(old),
                        crate::storage::filesystem_id(&to),
                    ) {
                        (Some(a), Some(b)) => a == b,
                        _ => false,
                    };
                    if !same_disk {
                        if let Some(free) = free_space(&to) {
                            if free < needed + needed / 10 {
                                problems.push(format!(
                                    "目标可用空间 {} 不够，需要约 {}",
                                    human(free),
                                    human(needed + needed / 10)
                                ));
                            }
                        }
                    }
                }
            }
        }
    }

    if !problems.is_empty() {
        for problem in &problems {
            eprintln!("  ✗ {problem}");
        }
        bail!("前置检查没有通过");
    }

    if options.dry_run {
        println!("\n--dry-run：只检查，不动手。以上检查通过。");
        return Ok(());
    }

    // --- 停服务 ---
    // The service writes the settings file, and it holds the cold
    // backup's place in it.  So it has to be quiet while the settings
    // are rewritten.
    let mut stopped = false;
    if let Some(unit) = &options.systemd {
        println!("\n停服务 {} ...", unit);
        systemctl(unit, &["stop"])?;
        stopped = true;
    }

    let result = (|| -> Result<()> {
        // --- 搬数据 ---
        if options.move_data {
            if let Some(old) = &current_path {
                if old.exists() {
                    let same_disk = match (
                        crate::storage::filesystem_id(old),
                        crate::storage::filesystem_id(&to),
                    ) {
                        (Some(a), Some(b)) => a == b,
                        _ => false,
                    };
                    if same_disk {
                        println!("\n把 {} 移到 {}", old.display(), to.display());
                        if let Some(parent) = to.parent() {
                            fs::create_dir_all(parent)?;
                        }
                        fs::rename(old, &to)?;
                        println!("  同一块盘上，改个名字就好");
                    } else {
                        println!("\n复制 {} 到 {}", old.display(), to.display());
                        fs::create_dir_all(&to)?;
                        let stats = copy_tree(old, &to, None)?;
                        println!(
                            "  {} 个文件，{} 个目录，{}",
                            stats.files,
                            stats.dirs,
                            human(stats.bytes)
                        );
                        println!("\n校验 ...");
                        let cmp = compare_trees(old, &to, None, options.with_hashes)?;
                        if !cmp.is_clean() {
                            bail!(
                                "校验没有通过：少了 {} 个，多了 {} 个，{} 个对不上",
                                cmp.missing.len(),
                                cmp.extra.len(),
                                cmp.different.len()
                            );
                        }
                        println!("  {} 个文件，{}，内容一致", cmp.files, human(cmp.bytes));
                    }
                }
            }
        }

        // --- 改配置 ---
        println!("\n写配置文件 {}", env_file.display());
        set_env_value(&env_file, "SFM_BACKUP_ROOT", &new_root.display().to_string())?;
        set_cold_backup_path(&manager, &to.display().to_string())?;

        if let Some(unit) = &options.systemd {
            // The unit says which directories the service may write
            // to, and it has to say the new one.  It is rendered from
            // the template, which reads the env file that was just
            // written; only a machine set up by hand is patched.
            if !render_unit(unit, &env_file)? {
                println!("改单元 {} 的可写目录", unit);
                update_unit_paths(unit, &storage, &manager, Some(&new_root))?;
            }
            // The directory is made here, and given to the user the
            // service runs as.  The service would make it too, but
            // then it would belong to whoever ran this command, and
            // the service could not write into its own backup.
            if !to.exists() {
                println!("建 {}", to.display());
                fs::create_dir_all(&to)?;
            }
            if let Some(user) = unit_user(unit) {
                println!("把 {} 交给 {}", to.display(), user);
                set_owner_to(&new_root, &user)?;
                set_owner_to(&to, &user)?;
            }
        }
        daemon_reload()?;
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
            println!("\n冷备搬完了。");
            println!("  允许目录: {}", new_root.display());
            println!("  冷备目录: {}", to.display());
            // What is left of the old copy.  When it was moved on the
            // same disk there is nothing left of it; when it was
            // copied across disks the old one is still there.
            match (&current_path, options.move_data) {
                (Some(old), false) => {
                    println!("  旧的那份还在原处，确认新的一份好了以后可以删掉：{}", old.display());
                }
                (Some(old), true) if old.exists() && !options.delete_old => {
                    println!("  旧的那份还在原处：{}", old.display());
                }
                _ => {}
            }
            Ok(())
        }
        Err(e) => {
            eprintln!("\n搬冷备失败：{e}");
            if stopped {
                eprintln!("把配置改回原来的样子，再重启服务 ...");
                if let Some(old_root) = &current_root {
                    let _ = set_env_value(&env_file, "SFM_BACKUP_ROOT", &old_root.display().to_string());
                }
                if let Some(old_path) = &current_path {
                    let _ = set_cold_backup_path(&manager, &old_path.display().to_string());
                }
                if let Some(unit) = &options.systemd {
                    if !render_unit(unit, &env_file).unwrap_or(false) {
                        let _ = update_unit_paths(unit, &storage, &manager, current_root.as_deref());
                    }
                    let _ = systemctl(unit, &["start"]);
                }
            }
            Err(e)
        }
    }
}

/// What the last cold backup did, read from the record the service
/// keeps next to the databases.
pub fn status(argv: &[String]) -> Result<()> {
    let cwd = std::env::current_dir()?;
    let env_file = value(argv, "--env-file").map(PathBuf::from);
    let from_file = read_env_file(env_file.as_deref().unwrap_or(&default_env_file()));
    let storage = pick_path("STORAGE_PATH", &from_file, &cwd, "./data")?
        .unwrap_or_else(|| absolute(Path::new("./data"), &cwd));
    let manager = pick_path("SFM_DATA_DIR", &from_file, &cwd, "")?
        .unwrap_or_else(|| storage.join(".simplefilemanager"));
    let record = manager.join("cold-backup.json");
    if !record.exists() {
        println!("还没有做过冷备。");
        return Ok(());
    }
    let text = fs::read_to_string(&record)?;
    println!("{}", text);
    Ok(())
}

/// The cold backup directory as the service has it.
fn cold_backup_path(manager: &Path) -> Option<String> {
    let text = fs::read_to_string(manager.join("settings.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    value
        .get("cold_backup_path")?
        .as_str()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Write the cold backup directory into the settings file.
///
/// The service is stopped while this happens: the settings file is
/// the service's own, and it writes the file back on every change.
fn set_cold_backup_path(manager: &Path, path: &str) -> Result<()> {
    let file = manager.join("settings.json");
    let text = fs::read_to_string(&file).unwrap_or_default();
    let mut value: serde_json::Value =
        serde_json::from_str(&text).unwrap_or_else(|_| serde_json::json!({}));
    if !value.is_object() {
        value = serde_json::json!({});
    }
    value["cold_backup_path"] = serde_json::Value::String(path.to_string());
    let tmp = file.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(&value)?)?;
    fs::rename(&tmp, &file)?;
    Ok(())
}

fn is_root() -> bool {
    #[cfg(unix)]
    {
        // The user id is read from the proc file, because there is no
        // portable way to ask "am I root" otherwise.
        fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|text| {
                text.lines()
                    .find(|l| l.starts_with("Uid:"))
                    .and_then(|l| l.split_whitespace().nth(1).map(|v| v.to_string()))
            })
            .map(|uid| uid == "0")
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        false
    }
}

fn parse_args(argv: &[String]) -> Result<Options> {
    // The name of the command is not an argument, but it may be
    // handed over anyway.
    let argv = match argv.first() {
        Some(first) if first == "migrate-backup" => &argv[1..],
        _ => argv,
    };
    let mut to: Option<PathBuf> = None;
    let mut root = None;
    let mut env_file = None;
    let mut move_data = false;
    let mut delete_old = false;
    let mut dry_run = false;
    let mut with_hashes = false;
    let mut systemd = None;
    let mut force = false;

    let mut index = 0;
    while index < argv.len() {
        let arg = argv[index].as_str();
        match arg {
            "--move" => move_data = true,
            "--delete-old" => delete_old = true,
            "--dry-run" => dry_run = true,
            "--with-hashes" => with_hashes = true,
            "--force" => force = true,
            "--root" => {
                index += 1;
                root = Some(PathBuf::from(need(argv, index, "--root")?));
            }
            "--env-file" => {
                index += 1;
                env_file = Some(PathBuf::from(need(argv, index, "--env-file")?));
            }
            "--unit" => {
                index += 1;
                systemd = Some(need(argv, index, "--unit")?);
            }
            other if other.starts_with('-') => {
                bail!("不认识的选项：{other}");
            }
            other => {
                if to.is_some() {
                    bail!("只能给一个的冷备目录");
                }
                to = Some(PathBuf::from(other));
            }
        }
        index += 1;
    }

    let Some(to) = to else {
        bail!(
            "用法：sfm-rs migrate-backup <新的冷备目录> [--root <允许目录>] [--move] \
             [--delete-old] [--dry-run] [--with-hashes] [--unit <名字>] [--env-file <文件>]"
        );
    };

    Ok(Options {
        to,
        root,
        env_file,
        move_data,
        delete_old,
        dry_run,
        with_hashes,
        systemd,
        force,
    })
}

fn need(argv: &[String], index: usize, name: &str) -> Result<String> {
    argv.get(index)
        .cloned()
        .ok_or_else(|| anyhow!("{name} 后面要跟一个值"))
}

#[allow(dead_code)]
fn value(argv: &[String], name: &str) -> Option<String> {
    let mut index = 0;
    while index < argv.len() {
        if argv[index] == name {
            return argv.get(index + 1).cloned();
        }
        index += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_options_are_read() {
        let argv: Vec<String> = [
            "migrate-backup",
            "/srv/sdb/backup",
            "--root",
            "/srv/sdb",
            "--move",
            "--dry-run",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let options = parse_args(&argv).unwrap();
        assert_eq!(options.to, PathBuf::from("/srv/sdb/backup"));
        assert_eq!(options.root, Some(PathBuf::from("/srv/sdb")));
        assert!(options.move_data);
        assert!(options.dry_run);
    }

    #[test]
    fn a_directory_is_needed() {
        let argv = vec!["migrate-backup".to_string()];
        assert!(parse_args(&argv).is_err());
    }

    #[test]
    fn the_cold_backup_path_is_read_and_written() {
        let dir = std::env::temp_dir().join(format!("sfm-backup-migrate-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert!(cold_backup_path(&dir).is_none());
        set_cold_backup_path(&dir, "/srv/sdb/backup").unwrap();
        assert_eq!(
            cold_backup_path(&dir).as_deref(),
            Some("/srv/sdb/backup")
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
