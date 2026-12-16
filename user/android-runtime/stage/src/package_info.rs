//! Split the framework's PackageInfo at the four nullable component arrays.
//! Each array is self-contained so the manager can select any combination of
//! GET_ACTIVITIES, GET_RECEIVERS, GET_SERVICES and GET_PROVIDERS.
use super::*;
use installer::{MAX_PACKAGE_REPLY, PART};

fn array_offset(vm: &Vm, pkg: &Obj, base: &Wire) -> Result<i32> {
    // An empty array has the same extent as a null one. Compare two writes
    // instead of mirroring the private Android PackageInfo prefix in Rust.
    let sig = "[Landroid/content/pm/ActivityInfo;";
    let empty = vm.array("android/content/pm/ActivityInfo", &[])?;
    let probe = Wire::new(vm)?;
    vm.set(pkg, "activities", sig, o(&empty))?;
    probe.typed(pkg)?;
    vm.set(pkg, "activities", sig, nil())?;
    let (a, b) = (base.flat()?, probe.flat()?);
    let at = a
        .iter()
        .zip(&b)
        .position(|(x, y)| x != y)
        .context("no component slot")?;
    ensure!(
        at % 4 == 0
            && a.len() == b.len()
            && a.get(at..at + 16) == Some(&[0xff; 16])
            && b[at..at + 4] == [0; 4]
            && a[at + 4..] == b[at + 4..],
        "unexpected PackageInfo array layout"
    );
    Ok(at.try_into()?)
}

fn array(data: &Wire, items: &Obj, boundaries: &mut Vec<i32>) -> Result<()> {
    let vm = data.vm;
    let encoded = Wire::new(vm)?;
    // Squashed ApplicationInfo references are backwards-relative to this
    // array. Never let a reference depend on an omitted array or prefix.
    let prev = vm.boolean(&encoded.obj, "allowSquashing", "()Z", &[])?;
    vm.void(
        &encoded.obj,
        "writeTypedArray",
        "([Landroid/os/Parcelable;I)V",
        &[o(items), n(0)],
    )?;
    vm.void(&encoded.obj, "restoreAllowSquashing", "(Z)V", &[z(prev)])?;
    let len = encoded.size()?;
    ensure!(
        len >= 4 && len % 4 == 0 && !encoded.has_fds()?,
        "component array"
    );
    boundaries.push(data.pos()?);
    if len > MAX_PACKAGE_REPLY {
        // An oversized array must not prevent installation or make unrelated
        // queries fail. The manager reports a failed transaction if requested.
        return data.int(0);
    }
    data.int(len)?;
    let mut start = 0;
    while start < len {
        let size = (len - start).min(PART - 4);
        data.append(&encoded, start, size)?;
        start += size;
        if start != len {
            boundaries.push(data.pos()?);
        }
    }
    Ok(())
}

pub fn write(data: &Wire, pkg: &Installed, boundaries: &mut Vec<i32>) -> Result<()> {
    let base = Wire::new(data.vm)?;
    base.typed(&pkg.pkg)?;
    let at = array_offset(data.vm, &pkg.pkg, &base)?;
    data.int(base.size()?)?;
    data.append(&base, 0, base.size()?)?;
    data.int(at)?;
    for items in &pkg.arrays {
        array(data, items, boundaries)?
    }
    Ok(())
}
