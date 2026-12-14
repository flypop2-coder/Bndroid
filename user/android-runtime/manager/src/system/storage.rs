//! The kernel mounts and authorizes directories. These endpoints only
//! describe the admitted volume and existing process-local grant state.
use super::*;

pub fn volumes(Query { code, p, out, pkg }: Query<'_>) -> Result {
    let catalog = &pkg.data()?.catalog;
    let item = match code {
        STORAGE_LIST => {
            if p.int() != Ok(0) || !owner(p, pkg) {
                return out.status(Security);
            }
            Some(&catalog.storage)
        }
        STORAGE_VOLUMES => Some(&catalog.volume),
        STORAGE_RECORDS => None,
        STORAGE_DISKS => {
            p.finish()?;
            return answer(out, 0);
        }
        STORAGE_UNLOCKED => {
            return if p.int() == Ok(0) && p.end() {
                answer(out, 1)
            } else {
                out.status(Security)
            };
        }
        STORAGE_REGISTER | STORAGE_UNREGISTER => {
            check(p.object()?.remote())?;
            p.finish()?;
            return out.success();
        }
        STORAGE_FIXUP => {
            let path = format!("/storage/emulated/0/Android/obb/{}", pkg.id.name);
            return if path.len() < 128 && p.name() == Ok(path) && p.end() {
                out.success()
            } else {
                out.status(Security)
            };
        }
        STORAGE_MKDIRS => return out.status(Security),
        _ => return Err(UNKNOWN),
    };
    if !p.int().is_ok_and(|n| n & !0x1f00 == 0) || !p.end() {
        return out.status(IllegalArgument);
    }
    let Some(item) = item else {
        return answer(out, 0);
    };
    answer(out, 1)?;
    println!(
        "APK_STORAGE_VOLUME primary=1 info={}",
        u8::from(code == STORAGE_VOLUMES)
    );
    out.copy(item)
}
pub fn uri(Query { code, p, out, pkg }: Query<'_>) -> Result {
    if code != URI_PERMISSIONS {
        return Err(UNKNOWN);
    }
    if !owner(p, pkg) {
        return out.status(Security);
    }
    let (Ok(incoming), Ok(persisted), true) = (bounded(p, 0, 1), bounded(p, 0, 1), p.end()) else {
        return out.status(IllegalArgument);
    };
    println!("APK_URI_PERMISSIONS incoming={incoming} persisted={persisted} count=0");
    empty(out)
}
