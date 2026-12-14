//! Certificate material for the two ephemeral, local-only relay fixtures.
//! Emit exactly one public resource, outside all private signing material.
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

fn openssl(folder: &Path, args: &[&str]) -> Result<()> {
    let mut cmd = Command::new("openssl");
    cmd.current_dir(folder).args(args);
    let result = crate::command::run(cmd, folder, Stdio::null(), Duration::from_secs(20), || {
        Ok(())
    })
    .context("留言板需要 OpenSSL 生成临时测试证书。")?
    .context("留言板测试证书生成超时。")?;
    ensure!(result.status.success(), "无法生成留言板测试证书。");
    Ok(())
}
fn copy_new(from: &Path, to: &Path) -> Result<()> {
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(to)?;
    file.write_all(&fs::read(from)?)?;
    Ok(())
}
pub fn relay_material(out: &Path) -> Result<()> {
    let temp = tempfile::Builder::new().prefix("bndroid-ca-").tempdir()?;
    let base = temp.path();
    fs::write(base.join("config.cnf"), include_str!("relay.cnf"))?;
    openssl(
        base,
        &[
            "req",
            "-config",
            "config.cnf",
            "-x509",
            "-extensions",
            "ca_ext",
            "-sha256",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-days",
            "2",
            "-keyout",
            "root.key",
            "-out",
            "root.pem",
        ],
    )?;
    openssl(
        base,
        &[
            "req",
            "-config",
            "config.cnf",
            "-new",
            "-sha256",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-subj",
            "/CN=board.bndroid.test",
            "-keyout",
            "server.key",
            "-out",
            "server.csr",
        ],
    )?;
    openssl(
        base,
        &[
            "x509",
            "-req",
            "-in",
            "server.csr",
            "-CA",
            "root.pem",
            "-CAkey",
            "root.key",
            "-CAcreateserial",
            "-days",
            "1",
            "-sha256",
            "-extfile",
            "config.cnf",
            "-extensions",
            "server_ext",
            "-out",
            "server.pem",
        ],
    )?;
    let raw = out.join("relay-res");
    fs::create_dir(&raw)?;
    fs::create_dir(raw.join("raw"))?;
    copy_new(&base.join("root.pem"), &raw.join("raw/board_ca.pem"))?;
    copy_new(&base.join("server.pem"), &out.join("server.pem"))?;
    copy_new(&base.join("server.key"), &out.join("server.key"))
}
