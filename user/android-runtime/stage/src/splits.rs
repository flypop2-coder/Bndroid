//! Cluster consistency, feature dependency graph, and per-split ownership.
//! File names are derived from the installation index, never the manifest.
use super::*;
use std::fmt::Write;

fn dex_files(vm: &Vm, path: &str, code: bool) -> Result<()> {
    let archive = vm.construct(
        "java/util/zip/ZipFile",
        "(Ljava/lang/String;)V",
        &[o(&vm.string(path)?)],
    )?;
    let result = (|| -> Result<()> {
        let entries = vm.object(&archive, "entries", "()Ljava/util/Enumeration;", &[])?;
        let mut count = 0;
        while vm.boolean(&entries, "hasMoreElements", "()Z", &[])? {
            let file = vm.object(&entries, "nextElement", "()Ljava/lang/Object;", &[])?;
            if vm
                .name(&file, "getName")?
                .to_ascii_lowercase()
                .ends_with(".dex")
            {
                count += 1
            }
        }
        ensure!(code == (count > 0), "split code flag");
        for i in 1..=count {
            let name = if i == 1 {
                "classes.dex".into()
            } else {
                format!("classes{i}.dex")
            };
            let entry = vm.object(
                &archive,
                "getEntry",
                "(Ljava/lang/String;)Ljava/util/zip/ZipEntry;",
                &[o(&vm.string(&name)?)],
            )?;
            ensure!(!entry.is_null(), "nonstandard feature DEX");
            let dex = vm.object(
                &archive,
                "getInputStream",
                "(Ljava/util/zip/ZipEntry;)Ljava/io/InputStream;",
                &[o(&entry)],
            )?;
            let mut valid = true;
            for &byte in b"dex\n" {
                valid &= vm.int(&dex, "read", "()I", &[])? == i32::from(byte)
            }
            vm.void(&dex, "close", "()V", &[])?;
            ensure!(valid, "invalid DEX header");
        }
        Ok(())
    })();
    if !vm.pending() {
        vm.void(&archive, "close", "()V", &[])?
    }
    result
}

fn check_chain<'a>(
    mut owner: Option<&'a str>,
    names: &[String],
    features: &[bool],
    uses: &'a [Option<String>],
) -> Result<()> {
    let mut hops = 0;
    while let Some(name) = owner {
        let index = names
            .binary_search_by(|x| x.as_str().cmp(name))
            .ok()
            .context("missing feature dependency")?;
        ensure!(features[index], "non-feature dependency");
        hops += 1;
        ensure!(hops < names.len(), "cyclic split dependency");
        owner = uses[index].as_deref();
    }
    Ok(())
}
fn valid_word(s: &str, max: usize) -> bool {
    (1..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
pub fn install(
    vm: &Vm,
    spec: &Spec,
    parsed: &Obj,
    app: &Obj,
    dir: &str,
    count: usize,
) -> Result<String> {
    let paths = vm.strings_field(parsed, "splitCodePaths")?;
    let flags = vm.integers(&vm.field(parsed, "splitFlags", "[I")?)?;
    let names = vm.strings_field(app, "splitNames")?;
    ensure!(
        vm.label(parsed, "baseCodePath")? == format!("{dir}/base.apk")
            && names.len() == count
            && paths.len() == count
            && flags.len() == count
            && names.windows(2).all(|p| p[0] < p[1]),
        "unexpected cluster layout"
    );
    let file = vm.construct(
        "java/io/File",
        "(Ljava/lang/String;)V",
        &[o(&vm.string(dir)?)],
    )?;
    let lite = vm.factory(
        "android/content/pm/PackageParser",
        "parsePackageLite",
        "(Ljava/io/File;I)Landroid/content/pm/PackageParser$PackageLite;",
        &[o(&file), n(0)],
    )?;
    let features = vm.booleans(&vm.field(&lite, "isFeatureSplits", "[Z")?)?;
    let array = |key| {
        vm.entries(&lite, key, "java/lang/String")?
            .iter()
            .map(|s| vm.optional(s))
            .collect::<Result<Vec<Option<String>>>>()
    };
    let uses = array("usesSplitNames")?;
    let configs = array("configForSplit")?;
    let isolated = vm.flag(&lite, "isolatedSplits")?;
    let modules = spec.has("isolated_splits");
    ensure!(
        vm.strings_field(&lite, "splitNames")? == names
            && vm.strings_field(&lite, "splitCodePaths")? == paths
            && features.len() == count
            && uses.len() == count
            && configs.len() == count,
        "inconsistent parsed splits"
    );
    let mut receipt = format!("{}\n", spec.get("sha256")?);
    if modules {
        ensure!(
            spec.num("isolated_splits")? == i32::from(isolated)
                && vm.boolean(app, "requestsIsolatedSplitLoading", "()Z", &[])? == isolated
                && vm
                    .field(app, "splitDependencies", "Landroid/util/SparseArray;")?
                    .is_null()
                    != isolated,
            "split loading policy"
        );
        writeln!(receipt, "modules-v1={}", u8::from(isolated))?;
    }
    let has_code = vm.constant("android/content/pm/ApplicationInfo", "FLAG_HAS_CODE")?;
    for i in 0..count {
        let key = format!("split.{i}");
        let name = &names[i];
        let path = format!("{dir}/split_{i}.apk");
        ensure!(
            paths[i] == path && spec.get(&format!("{key}.name"))? == name,
            "split paths or order"
        );
        let hash = spec::hash(&path)?;
        ensure!(
            spec.get(&format!("{key}.sha256"))? == hash,
            "split digest mismatch"
        );
        let code = (flags[i] & has_code) != 0;
        let (kind, owner) = if features[i] {
            ensure!(
                modules
                    && configs[i].is_none()
                    && valid_word(name, 64)
                    && name.as_bytes()[0].is_ascii_alphabetic()
                    && !matches!(name.as_str(), "base" | "config"),
                "feature name"
            );
            (if code { "code" } else { "resources" }, uses[i].as_deref())
        } else {
            let owner = configs[i].as_deref();
            let prefix = owner.map_or_else(String::new, |x| format!("{x}."));
            ensure!(
                !code
                    && uses[i].is_none()
                    && name
                        .strip_prefix(&prefix)
                        .and_then(|x| x.strip_prefix("config."))
                        .is_some_and(|x| valid_word(x, 96)),
                "configuration split"
            );
            ("config", owner)
        };
        check_chain(owner, &names, &features, &uses)?;
        dex_files(vm, &path, code)?;
        write!(receipt, "{name}={hash}")?;
        if modules {
            let parent = owner.unwrap_or("");
            ensure!(
                spec.get(&format!("{key}.kind"))? == kind
                    && spec.get(&format!("{key}.parent"))? == parent,
                "split dependency mismatch"
            );
            write!(receipt, ":{kind}:{parent}")?;
        }
        receipt.push('\n');
    }
    let n = features.iter().filter(|&&f| f).count();
    ensure!(
        modules == (n > 0) && spec::digest(receipt.as_bytes()) == spec.get("install_sha256")?,
        "package set digest mismatch"
    );
    for key in ["splitSourceDirs", "splitPublicSourceDirs"] {
        vm.set(
            app,
            key,
            "[Ljava/lang/String;",
            o(&vm.strings(&paths.iter().map(String::as_str).collect::<Vec<_>>())?),
        )?;
    }
    Ok(if modules {
        format!(" modules={n} isolated={}", u8::from(isolated))
    } else {
        String::new()
    })
}

pub fn verify_components(
    vm: &Vm,
    spec: &Spec,
    app: &Obj,
    components: impl Iterator<Item = Obj>,
) -> Result<()> {
    let names = vm.strings_field(app, "splitNames")?;
    let dirs = vm.strings_field(app, "splitSourceDirs")?;
    for item in components {
        if !vm.flag(&item, "enabled")? {
            continue;
        }
        let Some(split) = vm.maybe(&item, "splitName")? else {
            continue;
        };
        let i = names
            .binary_search(&split)
            .ok()
            .context("missing component split")?;
        let owner = vm.field(
            &item,
            "applicationInfo",
            "Landroid/content/pm/ApplicationInfo;",
        )?;
        ensure!(
            spec.get(&format!("split.{i}.kind"))? == "code"
                && vm.label(&item, "packageName")? == spec.get("package")?
                && vm.num(&owner, "uid")? == vm.num(app, "uid")?
                && vm.strings_field(&owner, "splitNames")? == names
                && vm.strings_field(&owner, "splitSourceDirs")? == dirs,
            "invalid component split"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_cycles_and_missing_feature_dependencies() {
        let names = ["a".into(), "b".into(), "base.en".into()];
        let types = [true, true, false];
        let mut uses = [None, Some("a".into()), None];
        assert!(check_chain(Some("b"), &names, &types, &uses).is_ok());
        for bad in ["missing", "base.en"] {
            assert!(check_chain(Some(bad), &names, &types, &uses).is_err())
        }
        uses[0] = Some("b".into());
        assert!(check_chain(Some("a"), &names, &types, &uses).is_err());
    }
}
