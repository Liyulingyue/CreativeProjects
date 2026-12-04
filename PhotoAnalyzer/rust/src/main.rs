//! 独立 CLI 入口。
//!
//! 这个二进制不依赖 Tauri，因此没有图形界面能力：
//! 不带子命令运行时退化为 `serve`（启动 HTTP 服务）。
//!
//! 注意：`main` 刻意不是 `#[tokio::main]`。
//! `analyze` / `dedup` 用的是阻塞式 HTTP 客户端，跑在 tokio 运行时里会导致
//! 线程累积、进程 100% CPU 空转。只有 `serve` 需要运行时，由它自己建。

use photo_analyzer::cli::{self, Cli, Command};
use photo_analyzer::console::{self, Terminal};

fn main() {
    let cli = Cli::parse();
    let terminal = console::detect();

    // 没有 GUI 能力，GUI 子命令等同于 serve。
    let result = match &cli.command {
        Some(Command::Gui) | None => {
            // 没有交互式终端时释放控制台，避免留黑窗，输出转日志文件。
            if terminal == Terminal::Owned {
                console::release();
            }
            cli::run_serve_default()
        }
        _ => {
            if terminal == Terminal::Owned {
                console::release();
            }
            cli::run(cli)
        }
    };

    if let Err(error) = result {
        if terminal == Terminal::Interactive {
            eprintln!("[photo_analyzer] {}", error);
        } else {
            let mut out = console::Output::detect();
            out.write_line(&format!("[photo_analyzer] {}", error));
        }
        std::process::exit(1);
    }
}
