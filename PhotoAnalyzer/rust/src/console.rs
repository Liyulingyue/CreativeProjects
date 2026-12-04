//! 控制台 / 终端处理。
//!
//! 同一个可执行文件有两种使用形态，选择依据是「有没有交互式终端」，
//! 而不是「用了哪个子命令」：
//!
//! | 环境 | GUI 形态 | CLI 形态 |
//! |---|---|---|
//! | 有交互式终端（cmd / PowerShell） | 后台运行，终端立即返回 | 前台运行，输出可见，Ctrl+C 有效 |
//! | 自建控制台（双击） | 释放控制台，无黑窗 | 释放控制台，输出转日志文件 |
//! | 无控制台（服务 / 计划任务） | 释放控制台，无黑窗 | 输出转日志文件 |

use std::fs;
use std::path::PathBuf;

/// 当前进程所处的终端环境。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Terminal {
    /// 与父 shell 共享控制台（用户在 cmd / PowerShell 里敲的命令）
    Interactive,
    /// 独占一个控制台（双击运行，Windows 给它新分配了一个）
    Owned,
    /// 根本没有控制台（从 GUI 程序启动、计划任务、CI 等）
    None,
}

#[cfg(windows)]
extern "system" {
    fn GetConsoleProcessList(process_list: *mut u32, process_count: u32) -> u32;
    fn GetCurrentProcessId() -> u32;
    fn FreeConsole() -> i32;
}

#[cfg(windows)]
pub fn detect() -> Terminal {
    let mut pids = [0u32; 16];
    // 返回 0 表示进程根本没有关联控制台
    let count = unsafe { GetConsoleProcessList(pids.as_mut_ptr(), pids.len() as u32) };
    if count == 0 {
        return Terminal::None;
    }
    let current = unsafe { GetCurrentProcessId() };
    if count == 1 && pids[0] == current {
        // 控制台里只有自己 —— 是 Windows 为这次启动新分配的那个
        Terminal::Owned
    } else {
        // 还有别的进程（通常是父 shell）共享同一个控制台
        Terminal::Interactive
    }
}

#[cfg(not(windows))]
pub fn detect() -> Terminal {
    Terminal::Interactive
}

/// 释放自己关联的控制台。
///
/// 只应该在 `Terminal::Owned` 时调用 —— 那种控制台是本次启动新分配的，
/// 释放它窗口就消失了。`Interactive` 时绝不能调用：那会把用户正在用的
/// 终端窗口一起关掉。
pub fn release() {
    #[cfg(windows)]
    unsafe {
        FreeConsole();
    }
}

/// 是否应该把输出重定向到日志文件。
///
/// 没有交互式终端时，用户看不到 stdout，与其让输出写到一个看不见的地方，
/// 不如落到日志文件里。
pub fn should_redirect_output() -> bool {
    detect() != Terminal::Interactive
}

/// 日志文件路径：`data_dir()/logs/photoanalyzer.log`
pub fn log_file_path() -> PathBuf {
    crate::paths::data_dir()
        .join("logs")
        .join("photoanalyzer.log")
}

/// 标记「我是被后台拉起来的 GUI 进程」。
///
/// 环境变量而不是命令行参数：命令行参数会被用户看到，也容易和业务参数混淆。
pub const DETACHED_ENV: &str = "PHOTO_ANALYZER_DETACHED";

/// 传给后台 GUI 进程的初始路径。
pub const INITIAL_PATH_ENV: &str = "PHOTO_ANALYZER_INITIAL_PATH";

/// 当前进程是不是后台拉起的 GUI 进程。
pub fn is_detached_gui() -> bool {
    std::env::var(DETACHED_ENV).map(|v| v == "1").unwrap_or(false)
}

/// 读取后台 GUI 进程继承下来的初始路径。
pub fn initial_path() -> Option<String> {
    std::env::var(INITIAL_PATH_ENV)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// 在后台重新拉起一个 GUI 进程，然后调用方立即退出，把终端还给用户。
///
/// 做法是：父进程用 `DETACHED_PROCESS` 启动自己（不继承控制台），
/// 父进程随即退出 —— 于是 shell 的提示符立刻回来，
/// 而 GUI 窗口在后台正常运行。
///
/// 返回 `true` 表示已经成功拉起，调用方应该退出；
/// 返回 `false` 表示拉起失败，调用方应该在前台继续跑 GUI。
#[cfg(windows)]
pub fn spawn_detached_gui(initial_path: Option<&str>) -> bool {
    use std::os::windows::process::CommandExt;

    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return false,
    };

    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

    let mut command = std::process::Command::new(exe);
    command.env(DETACHED_ENV, "1");
    if let Some(path) = initial_path {
        command.env(INITIAL_PATH_ENV, path);
    }
    // 隐藏新控制台窗口（双击场景下父进程随后也会释放自己的控制台）
    command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);

    match command.spawn() {
        Ok(_) => true,
        Err(_) => false,
    }
}

#[cfg(not(windows))]
pub fn spawn_detached_gui(_initial_path: Option<&str>) -> bool {
    false
}

/// CLI 的输出目标。
///
/// 没有交互式终端时（双击运行、从 GUI 程序启动），stdout 用户看不见，
/// 与其让输出写进黑洞，不如落到日志文件里。
///
/// 注意：这里不用 `SetStdHandle` 之类的 OS 级重定向 —— Rust 在启动时就
/// 把 stdout 绑定了，运行期改系统句柄不会影响 `println!`。
/// 所以改成在 Rust 层直接选写入目标。
pub enum Output {
    /// 写到标准输出
    Stdout,
    /// 写到日志文件
    File(std::io::BufWriter<std::fs::File>),
}

impl Output {
    /// 按当前终端环境选择输出目标。
    pub fn detect() -> Self {
        if should_redirect_output() {
            match Self::open_log_file() {
                Ok(file) => Output::File(std::io::BufWriter::new(file)),
                Err(_) => Output::Stdout,
            }
        } else {
            Output::Stdout
        }
    }

    /// 打开日志文件（追加写）。
    pub fn open_log_file() -> std::io::Result<std::fs::File> {
        let path = log_file_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
    }

    pub fn write_line(&mut self, line: &str) {
        match self {
            Output::Stdout => {
                use std::io::Write;
                let _ = writeln!(std::io::stdout(), "{}", line);
                let _ = std::io::stdout().flush();
            }
            Output::File(writer) => {
                use std::io::Write;
                let _ = writeln!(writer, "{}", line);
                let _ = writer.flush();
            }
        }
    }

    /// 写一行进度（带 `\r` 回车覆盖）。文件模式下退化为普通换行。
    pub fn write_progress(&mut self, line: &str) {
        match self {
            Output::Stdout => {
                use std::io::Write;
                let _ = write!(std::io::stdout(), "\r{}", line);
                let _ = std::io::stdout().flush();
            }
            Output::File(writer) => {
                use std::io::Write;
                let _ = writeln!(writer, "{}", line.trim_start_matches('\r'));
                let _ = writer.flush();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_returns_a_valid_variant() {
        // 单元测试进程通常由 cargo 以控制台方式启动
        let t = detect();
        assert!(matches!(
            t,
            Terminal::Interactive | Terminal::Owned | Terminal::None
        ));
    }

    #[test]
    fn log_path_is_under_data_dir() {
        let path = log_file_path();
        assert!(path.ends_with("photoanalyzer.log"));
        assert!(path.to_string_lossy().contains("logs"));
    }
}
