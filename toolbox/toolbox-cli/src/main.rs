//! `toolbox` —— 命令行入口。
//!
//! # 为什么是独立的 exe
//!
//! PE 头的 subsystem 是编译期写死的。GUI 程序（`WinToolbox.exe`）被 cmd 启动时
//! 不会附加父控制台，`> out.txt` 拿不到任何输出；`AttachConsole` 方案会让输出
//! 出现在命令提示符之后，批处理捕获不到。
//!
//! 所以拆成两个二进制：本 crate 保持默认的 **console subsystem**，
//! 且**不链接 Tauri**——体积约 5–8 MB，冷启动 < 100 ms。
//!
//! 两条约束由 `toolbox/toolbox-core` 与 `toolbox/plugin-api` 保证：
//! 它们不得依赖 tauri，事件通过 `plugin_api::EventSink` 抽象。

mod cmd;
mod output;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "toolbox",
    version,
    about = "Windows 11 脚本工具箱 · 命令行接口",
    after_help = "示例:\n  toolbox doctor\n  toolbox plugin list\n  toolbox plugin info window-closer\n\n输出固定为 JSON（stdout 只放结果，日志走 stderr）。"
)]
struct Cli {
    /// 缩进输出 JSON，便于人读
    #[arg(long, global = true)]
    pretty: bool,

    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// 插件管理
    #[command(alias = "p")]
    Plugin {
        #[command(subcommand)]
        cmd: cmd::plugin::PluginCmd,
    },
    /// 检查系统与外部依赖
    Doctor,
}

fn main() {
    // 必须在任何输出之前调用：直连控制台时把代码页切到 UTF-8
    let _console = output::init();

    let cli = Cli::parse();

    let code = match cli.cmd {
        Cmd::Doctor => cmd::doctor::run(cli.pretty),
        Cmd::Plugin { cmd } => cmd::plugin::run(cmd, cli.pretty),
    };

    std::process::exit(code);
}
