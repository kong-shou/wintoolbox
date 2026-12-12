//! 工程自动化入口。
//!
//! # `cargo xtask new-plugin <id> <显示名>`
//!
//! 依次完成五件事：
//!   1. 从 `crates/plugins/_template` 复制目录
//!   2. 替换 `__ID__` / `__NAME__` / `__MOD__` 占位符
//!   3. 在 `registry.rs` 的 `@@AUTO-REGISTER@@` 锚点后插入注册行
//!   4. 在 `toolbox-core/Cargo.toml` 加依赖
//!   5. 在 workspace `Cargo.toml` 的 members 里加一条
//!
//! 第 3、5 步是给 AI 专门做的：手写插件时"忘记注册"和"忘记加 member"
//! 是最高频的失败，表现为"插件不出现"，很难从现象反推原因。

use std::fs;
use std::path::{Path, PathBuf};

const TEMPLATE_REL: &str = "crates/plugins/_template";
const REGISTRY_REL: &str = "crates/toolbox-core/src/registry.rs";
const CORE_CARGO_REL: &str = "crates/toolbox-core/Cargo.toml";
const REGISTRY_ANCHOR: &str = "@@AUTO-REGISTER@@";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    match args.first().map(String::as_str) {
        Some("new-plugin") => {
            if args.len() < 3 {
                eprintln!("用法: cargo xtask new-plugin <id> <显示名>");
                eprintln!("例如: cargo xtask new-plugin my-tool \"我的工具\"");
                std::process::exit(2);
            }
            if let Err(e) = new_plugin(&args[1], &args[2]) {
                eprintln!("生成失败: {e}");
                std::process::exit(1);
            }
        }
        _ => {
            eprintln!("用法: cargo xtask <命令>");
            eprintln!();
            eprintln!("  new-plugin <id> <显示名>   生成插件骨架并自动注册");
        }
    }
}

fn new_plugin(id: &str, name: &str) -> Result<(), String> {
    validate_id(id)?;

    let root = workspace_root()?;
    let src = root.join(TEMPLATE_REL);
    let dst = root.join("crates/plugins").join(id);

    if dst.exists() {
        return Err(format!("{} 已存在，换个 id", dst.display()));
    }
    if !src.is_dir() {
        return Err(format!("模板目录不存在: {}", src.display()));
    }

    let module = id.replace('-', "_");

    copy_and_replace(&src, &dst, id, name, &module)?;
    register_plugin(&root, &module)?;
    add_core_dependency(&root, id)?;
    add_workspace_member(&root, id)?;

    println!("已生成插件 `{id}`（{name}）");
    println!();
    println!("下一步:");
    println!("  cargo test -p {id}");
    println!("  cargo run -p toolbox-cli -- plugin list");
    Ok(())
}

fn validate_id(id: &str) -> Result<(), String> {
    let ok = !id.is_empty()
        && id.len() <= 40
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !id.starts_with('-')
        && !id.ends_with('-');
    if ok {
        Ok(())
    } else {
        Err(format!(
            "id `{id}` 不合法：只允许小写字母、数字、连字符，且不以连字符开头或结尾"
        ))
    }
}

fn workspace_root() -> Result<PathBuf, String> {
    // crates/xtask -> crates -> 根
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .ok_or_else(|| "无法定位 workspace 根目录".to_string())
}

fn copy_and_replace(
    src: &Path,
    dst: &Path,
    id: &str,
    name: &str,
    module: &str,
) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("创建 {} 失败: {e}", dst.display()))?;

    let entries = fs::read_dir(src).map_err(|e| format!("读取模板失败: {e}"))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("读取模板项失败: {e}"))?;
        let from = entry.path();
        let to = dst.join(entry.file_name());

        if from.is_dir() {
            copy_and_replace(&from, &to, id, name, module)?;
            continue;
        }

        let bytes = fs::read(&from).map_err(|e| format!("读取 {} 失败: {e}", from.display()))?;

        // 文本文件做占位符替换；二进制原样复制
        let out = match String::from_utf8(bytes) {
            Ok(text) => text
                .replace("__ID__", id)
                .replace("__NAME__", name)
                .replace("__MOD__", module)
                .into_bytes(),
            Err(e) => e.into_bytes(),
        };

        fs::write(&to, out).map_err(|e| format!("写入 {} 失败: {e}", to.display()))?;
    }

    Ok(())
}

fn register_plugin(root: &Path, module: &str) -> Result<(), String> {
    let path = root.join(REGISTRY_REL);
    let text = fs::read_to_string(&path)
        .map_err(|e| format!("读取 registry.rs 失败: {e}"))?;

    if text.contains(&format!("{module}::plugin()")) {
        return Err(format!("`{module}` 已在 registry.rs 注册"));
    }
    if !text.contains(REGISTRY_ANCHOR) {
        return Err(format!("registry.rs 里找不到锚点 {REGISTRY_ANCHOR}"));
    }

    let mut out = String::with_capacity(text.len() + 64);
    for line in text.split_inclusive('\n') {
        out.push_str(line);
        // 只认函数体里的锚点注释，不能误伤文档注释（`/// ... @@AUTO-REGISTER@@ ...`）
        let t = line.trim_start();
        if t.starts_with("// @@AUTO-REGISTER@@") && !t.starts_with("///") {
            out.push_str(&format!(
                "    plugins.push({module}::plugin());{}",
                eol_of(line)
            ));
        }
    }

    fs::write(&path, out).map_err(|e| format!("写回 registry.rs 失败: {e}"))
}

/// 当前行的行尾符。Windows 上工程文件可能是 CRLF（git autocrlf），
/// 若统一写 `\n`，会把整个文件混成两种行尾。
fn eol_of(line: &str) -> &'static str {
    if line.ends_with("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

/// 在"trim 后精确等于 `needle`"的行之后插入一行，沿用该行的行尾。
///
/// 不用 `str::contains("[dependencies]\\n")` 是有教训的：Windows 上该行实际是
/// `[dependencies]\r\n`，contains 直接失败，脚手架报"找不到 [dependencies]"。
fn insert_after_line(text: &str, needle: &str, line: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len() + line.len() + 8);
    let mut done = false;
    for cur in text.split_inclusive('\n') {
        out.push_str(cur);
        if !done && cur.trim_end_matches(['\r', '\n']).trim() == needle {
            out.push_str(line);
            out.push_str(eol_of(cur));
            done = true;
        }
    }
    if done {
        Some(out)
    } else {
        None
    }
}

fn add_core_dependency(root: &Path, id: &str) -> Result<(), String> {
    let path = root.join(CORE_CARGO_REL);
    let text = fs::read_to_string(&path)
        .map_err(|e| format!("读取 toolbox-core/Cargo.toml 失败: {e}"))?;

    let dep = format!("{id} = {{ path = \"../plugins/{id}\" }}");
    if text.contains(&dep) {
        return Ok(());
    }

    let out = insert_after_line(&text, "[dependencies]", &dep)
        .ok_or("toolbox-core/Cargo.toml 里找不到 [dependencies]")?;
    fs::write(&path, out).map_err(|e| format!("写回 toolbox-core/Cargo.toml 失败: {e}"))
}

fn add_workspace_member(root: &Path, id: &str) -> Result<(), String> {
    let path = root.join("Cargo.toml");
    let text = fs::read_to_string(&path).map_err(|e| format!("读取 Cargo.toml 失败: {e}"))?;

    let entry = format!("\"crates/plugins/{id}\",");
    if text.contains(&entry) {
        return Ok(());
    }

    // 插在 xtask 之后，保持 members 列表整齐
    let out = insert_after_line(&text, "\"crates/xtask\",", &format!("    {entry}"))
        .ok_or("workspace Cargo.toml 的 members 里找不到 \"crates/xtask\",")?;
    fs::write(&path, out).map_err(|e| format!("写回 Cargo.toml 失败: {e}"))
}

#[cfg(test)]
mod tests {
    use super::insert_after_line;

    /// Windows 上工程文件是 CRLF，插入后必须仍保持 CRLF。
    /// 这条测试对应一个真实故障：`[dependencies]` 用 `\n` 匹配，
    /// 而文件里是 `[dependencies]\r\n`，脚手架直接报"找不到 [dependencies]"。
    #[test]
    fn inserts_after_crlf_line() {
        let text = "[package]\r\nname = \"x\"\r\n\r\n[dependencies]\r\nserde = \"1\"\r\n";
        let out = insert_after_line(text, "[dependencies]", "foo = \"1\"").unwrap();
        assert_eq!(
            out, "[package]\r\nname = \"x\"\r\n\r\n[dependencies]\r\nfoo = \"1\"\r\nserde = \"1\"\r\n"
        );
    }

    #[test]
    fn inserts_after_lf_line() {
        let text = "[dependencies]\nserde = \"1\"\n";
        let out = insert_after_line(text, "[dependencies]", "foo = \"1\"").unwrap();
        assert_eq!(out, "[dependencies]\nfoo = \"1\"\nserde = \"1\"\n");
    }

    #[test]
    fn missing_marker_returns_none() {
        assert!(insert_after_line("[package]\n", "[dependencies]", "x").is_none());
    }
}
