//! Snapshots of individual files copied into an application's private
//! external files directory. No recursive host filesystem access.
use crate::packages::{self, Snapshot};
use anyhow::{Context, Result, ensure};
use bndr_sm::android_files::{self as wire, MAX_BYTES, MAX_FILES};
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

pub(crate) struct Data {
    pub name: String,
    pub file: Snapshot,
}

pub fn names(args: &[String]) -> Result<Vec<(&str, &str)>> {
    ensure!(
        (1..=MAX_FILES).contains(&args.len()),
        "一次可指定 1 到 {MAX_FILES} 个应用数据文件。"
    );
    let mut files = Vec::with_capacity(args.len());
    for arg in args {
        let (name, src) = arg
            .split_once('=')
            .context("请使用 --app-file 相对路径=本地文件。")?;
        ensure!(
            wire::relative(name) && !src.is_empty(),
            "应用内路径只允许英文、数字、点、下划线、短横线和目录分隔符。"
        );
        ensure!(
            !files.iter().any(|&(old, _)| wire::conflict(name, old)),
            "应用数据文件的目标路径冲突。"
        );
        files.push((name, src));
    }
    Ok(files)
}

pub(crate) fn stage(args: &[String], dir: &Path) -> Result<Vec<Data>> {
    let mut remaining = MAX_BYTES as u64;
    let mut files = Vec::new();
    for (index, (name, src)) in names(args)?.into_iter().enumerate() {
        let input = match Path::new(src).strip_prefix("~") {
            Ok(tail) => PathBuf::from(std::env::var_os("HOME").context("缺少主目录")?).join(tail),
            Err(_) => PathBuf::from(src),
        };
        let file = packages::capture(&input, &dir.join(format!("app-file-{index}")), remaining)
            .with_context(|| format!("无法暂存 {name}，请指定普通文件，总计不超过 96 MiB。"))?;
        remaining -= file.size;
        files.push(Data {
            name: name.into(),
            file,
        });
    }
    Ok(files)
}

pub(crate) fn receipt(files: &[Data]) -> Value {
    json!({"bytes":files.iter().map(|f|f.file.size).sum::<u64>(),
           "files":files.iter().map(|f|json!({"path":f.name,"bytes":f.file.size,"sha256":f.file.sha256})).collect::<Vec<_>>()})
}

pub(crate) fn guest(args: &[String], owner: &str, root: &Path) -> Result<(Vec<u8>, Value)> {
    ensure!(
        packages::valid_package(owner) && owner.len() <= 64,
        "无效的应用数据目录。"
    );
    let dir = tempfile::Builder::new().prefix("data-").tempdir_in(root)?;
    let files = stage(args, dir.path())?;
    let size: usize = files
        .iter()
        .map(|f| f.file.size as usize + f.name.len() + 5)
        .sum();
    let mut bytes = Vec::with_capacity(size + owner.len() + wire::MAGIC.len() + 2);
    bytes.extend(wire::MAGIC);
    bytes.push(owner.len() as u8);
    bytes.extend(owner.as_bytes());
    bytes.push(files.len() as u8);
    for item in &files {
        bytes.push(item.name.len() as u8);
        bytes.extend(item.name.as_bytes());
        bytes.extend((item.file.size as u32).to_le_bytes());
        let at = bytes.len();
        let n = fs::File::open(&item.file.path)?
            .take(item.file.size + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            n == item.file.size as usize && crate::digest(&bytes[at..]) == item.file.sha256,
            "暂存的离线数据发生变化。"
        );
    }
    Ok((bytes, receipt(&files)))
}
