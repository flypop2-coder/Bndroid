//! Derive Intent extras offsets from the installed Framework. Query and
//! delivery have different prefix flags even when actions are identical.
use super::*;

pub fn filter(target: &Wire, plain: &Obj, external: Option<bool>) -> Result<()> {
    let vm = target.vm;
    let sample = clone_intent(vm, plain)?;
    vm.object(
        &sample,
        "putExtra",
        "(Ljava/lang/String;I)Landroid/content/Intent;",
        &[o(&vm.string("bndroid.template")?), n(0x519ac47b)],
    )?;
    // PackageManager queries do not call prepareToLeaveProcess.
    if let Some(outside) = external {
        for intent in [plain, &sample] {
            vm.void(intent, "prepareToLeaveProcess", "(Z)V", &[z(outside)])?;
        }
    }
    encode(target, plain, &sample)
}
fn slot(all: &[u8], field: &[u8]) -> Result<usize> {
    ensure!(
        field.len() >= 4 && field.len().is_multiple_of(4),
        "malformed extras"
    );
    let mut offsets = all
        .windows(field.len())
        .enumerate()
        .step_by(4)
        .skip(1)
        .filter_map(|(at, bytes)| (bytes == field).then_some(at));
    let first = offsets.next().context("missing extras slot")?;
    ensure!(offsets.next().is_none(), "ambiguous extras slot");
    Ok(first)
}

pub fn encode(target: &Wire, plain: &Obj, sample: &Obj) -> Result<()> {
    let vm = target.vm;
    let intent = Wire::new(vm)?;
    let extras = Wire::new(vm)?;
    intent.typed(sample)?;
    let bundle = vm.object(sample, "getExtras", "()Landroid/os/Bundle;", &[])?;
    vm.void(
        &extras.obj,
        "writeBundle",
        "(Landroid/os/Bundle;)V",
        &[o(&bundle)],
    )?;
    let read = |wire: &Wire| vm.bytes(&vm.object(&wire.obj, "marshall", "()[B", &[])?);
    let field = read(&extras)?;
    let at = slot(&read(&intent)?, &field)?;
    target.item(plain)?;
    target.item(sample)?;
    target.count(at)?;
    target.count(field.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slot_must_be_aligned_and_unique() {
        assert_eq!(slot(b"0000DATA", b"DATA").unwrap(), 4);
        for invalid in [b"_DATA___".as_slice(), b"0000DATADATA", b"DATA"] {
            assert!(slot(invalid, b"DATA").is_err());
        }
    }
}
