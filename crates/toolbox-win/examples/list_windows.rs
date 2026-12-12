//! 打印当前可见窗口，验证 `list_windows` 的返回内容。
//!
//! 界面上的 `window-picker` 依赖这份数据；用命令行直接看，比截图更省事。
//!
//!     cargo run -p toolbox-win --example list_windows

fn main() {
    let windows = toolbox_win::list_windows();
    println!("共 {} 个可见窗口", windows.len());
    for w in windows.iter().take(15) {
        println!("  {:<38}  {}", truncate(&w.title, 38), w.process);
    }
    if windows.len() > 15 {
        println!("  …还有 {} 个", windows.len() - 15);
    }

    let no_proc = windows.iter().filter(|w| w.process.is_empty()).count();
    if no_proc > 0 {
        println!("\n其中 {no_proc} 个拿不到进程名（权限不足，属预期）");
    }
}

fn truncate(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().count() > max_chars {
        out.push('…');
    }
    out
}
