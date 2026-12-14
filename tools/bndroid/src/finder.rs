//! Parse one literal path or a Finder drop. No shell evaluation.
use anyhow::{Context, Result, ensure};
use std::path::Path;
pub fn paths(line: &str) -> Result<Vec<String>> {
    let raw = line.trim();
    if raw.is_empty() {
        return Ok(vec![]);
    }
    if Path::new(raw).exists() {
        return Ok(vec![raw.to_owned()]);
    }
    let parts = shlex::split(raw).context("拖入的路径引号不匹配。")?;
    ensure!(
        !parts.is_empty() && parts.iter().all(|s| !s.is_empty()),
        "请拖入有效的文件或目录。"
    );
    Ok(parts)
}
pub fn single(line: &str) -> Result<Option<String>> {
    let mut selection = paths(line)?;
    ensure!(selection.len() <= 1, "请一次只拖入一个文件或目录。");
    Ok(selection.pop())
}
