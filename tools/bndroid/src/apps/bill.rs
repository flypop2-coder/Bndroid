//! Build the split demo with isolated resource and code modules.
use super::{assemble, files, root, run, sign};
use anyhow::Result;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

pub fn bill(sdk: &Path, out: &Path, expanded: bool) -> Result<PathBuf> {
    let tools = sdk.join("build-tools/36.1.0");
    let android = sdk.join("platforms/android-36/android.jar");
    let source = root().join("fixtures/art-runtime/bill");
    let temp = tempfile::tempdir_in(out)?;
    let work = temp.path();
    let packages = out.join("packages");
    fs::create_dir(&packages)?;
    let res = work.join("ids.zip");
    run(Command::new(tools.join("aapt2"))
        .args(["compile", "--dir"])
        .arg(source.join("base/res"))
        .arg("-o")
        .arg(&res))?;
    for name in ["base", "amount", "bill", "zh"] {
        let src = source.join(name);
        let dir = work.join(name);
        let classes = dir.join("classes");
        let generated = dir.join("generated");
        let dex = dir.join("dex");
        let unsigned = dir.join("unsigned.apk");
        fs::create_dir(&dir)?;
        for sub in [&classes, &generated, &dex] {
            fs::create_dir(sub)?
        }
        let mut link = Command::new(tools.join("aapt2"));
        link.args(["link", "-o"])
            .arg(&unsigned)
            .args(["--version-code", "2", "--manifest"])
            .arg(src.join("AndroidManifest.xml"))
            .arg("-I")
            .arg(&android);
        if name == "base" {
            link.arg(&res).arg("--java").arg(&generated);
        }
        if name == "zh" {
            link.arg("-A").arg(src.join("assets"));
        }
        run(&mut link)?;
        if name != "zh" {
            let mut sources = files(&src, "java")?;
            if name == "base" {
                sources.push(generated.join("org/bndroid/bill/R.java"));
            }
            let base = work.join("base/classes");
            let amount = work.join("amount/classes");
            let cp = env::join_paths([&android, &base, &amount])?;
            run(Command::new("javac")
                .args(["--release", "8", "-encoding", "UTF-8", "-classpath"])
                .arg(cp)
                .arg("-d")
                .arg(&classes)
                .args(sources))?;
            let mut d8 = Command::new(tools.join("d8"));
            d8.args(["--min-api", "28", "--lib"]).arg(&android);
            if name == "bill" {
                d8.arg("--classpath")
                    .arg(base)
                    .arg("--classpath")
                    .arg(amount);
            }
            run(d8
                .arg("--output")
                .arg(&dex)
                .args(files(&classes.join("org/bndroid/bill"), "class")?))?;
        }
        assemble(
            &unsigned,
            &dir.join("assembled.apk"),
            (name != "zh").then_some(dex.as_path()),
            None,
            expanded && name == "zh",
        )?;
        sign(&tools, &dir, &packages.join(format!("{name}.apk")))?;
    }
    Ok(packages)
}
