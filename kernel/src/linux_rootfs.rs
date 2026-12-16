//! Immutable, explicitly supplied runtime files. The host archive is read once
//! before userspace; lookup never reaches host paths or a writable guest disk.
use crate::platform::inputs::BootInputs;
use bndroid_kernel::fdt::{BootMemory, MapCoverage};
use core::{
    cell::UnsafeCell,
    sync::atomic::{AtomicBool, Ordering},
};

use bndroid_kernel::linux_fs::{Archive, Kind, Node, Path};
const ROOTFS_BYTES: usize = if cfg!(feature = "apk-webview-large-rootfs") {
    1216 * 1024 * 1024
} else if cfg!(feature = "apk-extended-rootfs") {
    960 * 1024 * 1024
} else if cfg!(feature = "apk-expanded-rootfs") {
    640 * 1024 * 1024
} else if cfg!(feature = "apk-large-rootfs") {
    352 * 1024 * 1024
} else if cfg!(feature = "framework-runtime") {
    320 * 1024 * 1024
} else if cfg!(feature = "art-runtime") {
    96 * 1024 * 1024
} else {
    8 * 1024 * 1024
};
struct Catalog(UnsafeCell<Archive<'static>>);
unsafe impl Sync for Catalog {}
static CATALOG: Catalog = Catalog(UnsafeCell::new(Archive::empty()));
#[cfg(feature = "art-runtime")]
struct BootId(UnsafeCell<[u8; 37]>);
#[cfg(feature = "art-runtime")]
// SAFETY: The boot CPU writes this once before publishing the catalog.
unsafe impl Sync for BootId {}
#[cfg(feature = "art-runtime")]
static BOOT_ID: BootId = BootId(UnsafeCell::new([0; 37]));
static READY: AtomicBool = AtomicBool::new(false);

#[cfg(feature = "apk-runtime")]
static INITRD_START: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
#[cfg(feature = "apk-runtime")]
static INITRD_SIZE: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// Partial pages and synthetic files must be copied. Only a complete
/// page of a single immutable file in the reserved direct map can be
/// borrowed into a userspace translation.
#[cfg(feature = "apk-runtime")]
pub fn immutable_page(bytes: &'static [u8]) -> Option<usize> {
    use bndroid_kernel::memory::PAGE_SIZE;
    let address = bytes.as_ptr() as usize;
    if bytes.len() != PAGE_SIZE
        || !address.is_multiple_of(PAGE_SIZE)
        || !READY.load(Ordering::Acquire)
    {
        return None;
    }
    let offset = address.checked_sub(INITRD_START.load(Ordering::Relaxed))?;
    (offset.checked_add(PAGE_SIZE)? <= INITRD_SIZE.load(Ordering::Relaxed)).then_some(address)
}

#[cfg(feature = "apk-runtime")]
mod apk {
    use super::*;
    use bndroid_kernel::linux_apk::{Binding, LIMIT, requires_record};
    use bndroid_kernel::linux_launch::Profile;

    struct Session {
        record: UnsafeCell<[u8; LIMIT]>,
        binding: UnsafeCell<Option<Binding<'static>>>,
    }
    // Boot owns both fields exclusively until the rootfs READY release.
    // Once published, all slices are immutable until the VM terminates.
    unsafe impl Sync for Session {}
    static SESSION: Session = Session {
        record: UnsafeCell::new([0; LIMIT]),
        binding: UnsafeCell::new(None),
    };

    #[cfg(feature = "apk-pair")]
    static PEER: Session = Session {
        record: UnsafeCell::new([0; LIMIT]),
        binding: UnsafeCell::new(None),
    };

    pub(super) fn init(
        inputs: &mut BootInputs,
        catalog: &mut Archive<'_>,
    ) -> Result<(), &'static str> {
        load(inputs, catalog, &SESSION, b"opt/bndroid/apk-identity", 0)?;
        #[cfg(feature = "apk-pair")]
        {
            load(inputs, catalog, &PEER, b"opt/bndroid/peer-identity", 5)?;
            // Both records have just been validated, before publication.
            unsafe {
                let first = (*SESSION.binding.get()).as_ref().ok_or("missing APK")?;
                let second = (*PEER.binding.get()).as_mut().ok_or("missing peer APK")?;
                if second.package() == first.package() {
                    return Err("duplicate paired APK");
                }
                second.assign_second_uid();
            }
        }
        Ok(())
    }

    fn load(
        inputs: &mut BootInputs,
        catalog: &mut Archive<'_>,
        session: &'static Session,
        key: &[u8],
        offset: usize,
    ) -> Result<(), &'static str> {
        let profiles = crate::userboot::compiled_profiles();
        // SAFETY: the session has not yet been published to a process.
        let record = unsafe { &mut *session.record.get() };
        let length = inputs.read(key, record, 1)?;
        if !requires_record(profiles) {
            return if length.is_none() {
                Ok(())
            } else {
                Err("unexpected APK boot record")
            };
        }
        let bytes = &record[..length.ok_or("missing APK boot record")?];
        let binding = Binding::parse(profiles, bytes)?;
        if !catalog.has_base_apk(binding.package()) {
            return Err("expected base APK missing from rootfs");
        }
        if offset == 0 {
            let (count, bytes) = catalog
                .mount_expansions(binding.package(), binding.version())
                .map_err(|_| "invalid expansion file or mount")?;
            if count != 0 {
                crate::kprintln!("LINUX_APK_OBB count={} bytes={} readonly=1", count, bytes);
            }
        }
        crate::kprintln!(
            "LINUX_APK_IDENTITY package={} sha256={} manager={} profile={}",
            binding.package(),
            binding.digest(),
            offset + 1,
            offset + 2
        );
        // SAFETY: no profile is accessible until the catalog is published.
        unsafe {
            *session.binding.get() = Some(binding);
        }
        Ok(())
    }

    pub(super) fn profile(index: usize, profile: Profile) -> Option<Profile> {
        if !READY.load(Ordering::Acquire) {
            return None;
        }
        // SAFETY: init published both immutable fields through READY.
        let session = &SESSION;
        #[cfg(feature = "apk-pair")]
        let session = if index >= 5 { &PEER } else { session };
        let index = bndroid_kernel::linux_launch::role(index);
        let binding = unsafe { &*session.binding.get() };
        Some(
            binding
                .as_ref()
                .map_or(profile, |session| session.apply(index, profile)),
        )
    }
}

#[cfg(feature = "apk-runtime")]
pub(crate) fn session_profile(
    index: usize,
    profile: bndroid_kernel::linux_launch::Profile,
) -> Option<bndroid_kernel::linux_launch::Profile> {
    apk::profile(index, profile)
}

/// # Safety
/// Called once with the active boot layout after enabling its direct map.
/// The initrd pages remain reserved and read-only for the kernel lifetime.
pub unsafe fn init(
    #[cfg_attr(not(feature = "apk-runtime"), allow(unused_variables))] inputs: &mut BootInputs,
    layout: &BootMemory,
) -> Result<(), &'static str> {
    if READY.load(Ordering::Acquire) {
        return Err("rootfs already initialized");
    }
    let image = layout.initrd().ok_or("missing runtime initrd")?;
    if image.size > ROOTFS_BYTES
        || image.size < 1024
        || layout.coverage(image.start, image.size) != MapCoverage::Full
    {
        return Err("invalid runtime initrd bounds");
    }
    let bytes = unsafe { core::slice::from_raw_parts(image.start as *const u8, image.size) };
    // The APK catalog has up to 896 entries. Returning/copying several such values
    // crossed the fixed boot stack before the heap/scheduler were initialized.
    let catalog = unsafe { &mut *CATALOG.0.get() };
    catalog
        .parse_into(bytes)
        .map_err(|_| "invalid runtime USTAR archive")?;
    catalog
        .insert(Node {
            path: "apex/com.android.runtime/bin/linker64",
            data: crate::user_images::get(bndr_abi::UserImageId::LinuxApp).bytes,
            kind: Kind::File,
            mode: 0o555,
            inode: 2,
        })
        .map_err(|_| "duplicate interpreter")?;
    for (index, path) in ["dev/null", "dev/urandom"].into_iter().enumerate() {
        catalog
            .insert(Node {
                path,
                data: &[],
                kind: Kind::File,
                mode: 0o666,
                inode: 3 + index as u64,
            })
            .map_err(|_| "reserved device path")?;
    }
    #[cfg(feature = "art-runtime")]
    for domain in bndroid_kernel::linux_binder::Domain::ALL {
        catalog
            .insert(Node {
                path: &domain.path()[1..],
                data: &[],
                kind: Kind::File,
                mode: 0o666,
                inode: 7 + domain as u64,
            })
            .map_err(|_| "reserved Binder device path")?;
    }
    #[cfg(feature = "art-runtime")]
    {
        let mut seed = [0; 16];
        crate::linux_entropy::fill(&mut seed).map_err(|_| "missing boot ID entropy")?;
        // SAFETY: no process can resolve this immutable file before READY.
        let id = unsafe { &mut *BOOT_ID.0.get() };
        *id = bndroid_kernel::linux_proc::boot_id(seed);
        catalog
            .insert(Node {
                path: "proc/sys/kernel/random/boot_id",
                data: id,
                kind: Kind::File,
                mode: 0o444,
                inode: 0x10080,
            })
            .map_err(|_| "reserved boot ID path")?;
    }
    #[cfg(feature = "art-runtime")]
    for (index, path) in [
        "proc",
        "proc/self",
        "proc/self/stat",
        "proc/self/maps",
        "proc/self/cmdline",
        "proc/self/status",
        "proc/self/statm",
        "proc/meminfo",
        "proc/cpuinfo",
        "proc/self/comm",
        "proc/self/task",
        "proc/self/smaps",
        "proc/self/smaps_rollup",
    ]
    .into_iter()
    .enumerate()
    {
        catalog
            .insert(Node {
                path,
                data: &[],
                kind: if index < 2 || path == "proc/self/task" {
                    Kind::Directory
                } else {
                    Kind::File
                },
                mode: if index < 2 || path == "proc/self/task" {
                    0o555
                } else {
                    0o444
                },
                inode: 0x10000 + index as u64,
            })
            .map_err(|_| "reserved proc path")?;
    }
    #[cfg(feature = "art-runtime")]
    for (index, path) in [
        "sys/devices/system/cpu/possible",
        "sys/devices/system/cpu/present",
        "sys/devices/system/cpu/online",
        "sys/devices/system/cpu/cpu0",
    ]
    .into_iter()
    .enumerate()
    {
        let directory = path.ends_with("/cpu0");
        catalog
            .insert(Node {
                path,
                data: if directory { b"" } else { b"0\n" },
                kind: if directory {
                    Kind::Directory
                } else {
                    Kind::File
                },
                mode: if directory { 0o555 } else { 0o444 },
                inode: 0x10100 + index as u64,
            })
            .map_err(|_| "reserved processor path")?;
    }
    #[cfg(feature = "linux-launch-runtime")]
    for node in crate::linux_security::nodes() {
        catalog
            .insert(node)
            .map_err(|_| "reserved security interface")?;
    }
    #[cfg(feature = "apk-runtime")]
    apk::init(inputs, catalog)?;
    #[cfg(feature = "apk-checkpoint")]
    crate::linux_checkpoint::init(inputs)?;
    #[cfg(feature = "apk-tcp")]
    crate::linux_tcp::configure(inputs)?;
    let files = catalog.len();
    #[cfg(feature = "apk-runtime")]
    {
        INITRD_START.store(image.start, Ordering::Relaxed);
        INITRD_SIZE.store(image.size, Ordering::Relaxed);
    }
    READY.store(true, Ordering::Release);
    crate::kprintln!(
        "LINUX_ROOTFS_OK files={} bytes={} writable=0 capacity={}",
        files,
        image.size,
        ROOTFS_BYTES
    );
    Ok(())
}

#[cfg(feature = "apk-runtime")]
pub fn pictures_inode() -> Option<u64> {
    mount_inode(Path::normalize("", bndroid_kernel::linux_private::PICTURES).ok()?)
}

#[cfg(feature = "apk-runtime")]
pub fn expansion_inode(package: &str) -> Option<u64> {
    mount_inode(Path::normalize(bndroid_kernel::linux_private::OBB, package).ok()?)
}

#[cfg(feature = "apk-runtime")]
fn mount_inode(path: Path) -> Option<u64> {
    if !READY.load(Ordering::Acquire) {
        return None;
    }
    // SAFETY: the catalog is frozen before READY is published.
    let catalog = unsafe { &*CATALOG.0.get() };
    let node = catalog.resolve(&path, false).ok()?;
    (node.kind == Kind::Directory).then_some(node.inode)
}

#[cfg(all(
    feature = "apk-runtime",
    not(feature = "apk-checkpoint"),
    not(feature = "apk-pair")
))]
pub fn app_data(package: &'static str) -> Result<bndroid_kernel::linux_private::Volume, i64> {
    use bndroid_kernel::linux_private::Volume;
    assert!(READY.load(Ordering::Acquire));
    let path = Path::normalize("", bndr_sm::android_files::IMAGE)?;
    // SAFETY: the catalog is immutable after publication during boot.
    let catalog = unsafe { &*CATALOG.0.get() };
    match catalog.resolve(&path, false) {
        Ok(node) if node.kind == Kind::File && node.path == path.as_str() => {
            let (volume, files, bytes) = Volume::seeded(package, node.data)?;
            crate::kprintln!("LINUX_APK_DATA files={} bytes={} private=1", files, bytes);
            Ok(volume)
        }
        Ok(_) => Err(22),
        Err(2) => Volume::new(package),
        Err(e) => Err(e),
    }
}

pub fn resolve(path: &Path, follow: bool) -> Result<Node<'static>, i64> {
    assert!(READY.load(Ordering::Acquire));
    let node = unsafe { &*CATALOG.0.get() }.resolve(path, follow)?;
    #[cfg(feature = "apk-runtime")]
    if !candidate_visible(node.path) {
        return Err(2);
    }
    #[cfg(feature = "apk-pair")]
    let node = visible(node)?;
    Ok(node)
}

// Picker backing files are parsed by PackageStage (4) and reopened by
// the primary application manager (1). The APK cannot bypass the provider
// by looking up the staging path directly or enumerating its directory.
#[cfg(feature = "apk-runtime")]
fn candidate_visible(path: &str) -> bool {
    #[cfg(feature = "apk-webview")]
    if crate::process::linux_security_profile(None) == Some(bndr_sm::webview::PROFILE as usize)
        && (path.starts_with("data/app/")
            || path.starts_with("system/etc/bndroid-")
            || path.starts_with("system/peer/")
            || path == "system/preview.apk")
    {
        return false;
    }

    if matches!(path, "system/p.dex" | "system/lib64/libbndroid_stage.so") {
        return matches!(crate::process::linux_security_profile(None), Some(4 | 9));
    }
    if path == bndr_sm::android_files::IMAGE || path.starts_with("system/etc/bndroid-obb-") {
        return false;
    }
    if path.starts_with(bndroid_kernel::linux_private::OBB) {
        return crate::process::linux_security_profile(None) == Some(2);
    }
    if path.starts_with(bndroid_kernel::linux_private::PICTURES) {
        return matches!(crate::process::linux_security_profile(None), Some(2 | 4));
    }
    !path.starts_with("system/etc/bndroid-pick-")
        || matches!(crate::process::linux_security_profile(None), Some(1 | 4))
}

#[cfg(feature = "apk-pair")]
fn visible(mut node: Node<'static>) -> Result<Node<'static>, i64> {
    // A document selected for the primary APK belongs only to that lane.
    // The second task may receive an explicit sealed copy via ACTION_SEND.
    if node.path == "system/etc/bndroid-document.bin"
        && crate::process::linux_security_profile(None).ok_or(2)? >= 5
    {
        return Err(2);
    }
    if node.path == "system/peer" || node.path.starts_with("system/peer/") {
        return Err(2);
    }
    if node.path.starts_with("data/app/")
        || matches!(
            node.path,
            "system/preview.apk" | "system/etc/bndroid-package.properties"
        )
    {
        let second = crate::process::linux_security_profile(None).ok_or(2)? >= 5;
        if let Some(rest) = node.path.strip_prefix("data/app/") {
            let app = crate::userboot::linux_launch(if second { 7 } else { 2 }).ok_or(2)?;
            if rest.split('/').next() != app.data_package {
                return Err(2);
            }
        } else if second {
            let path = if node.path == "system/preview.apk" {
                "/system/peer/preview.apk"
            } else {
                "/system/peer/bndroid-package.properties"
            };
            let peer = unsafe { &*CATALOG.0.get() }.resolve(&Path::normalize("", path)?, true)?;
            node = Node {
                path: node.path,
                ..peer
            };
        }
    }
    Ok(node)
}

pub fn usage() -> (usize, usize) {
    assert!(READY.load(Ordering::Acquire));
    let catalog = unsafe { &*CATALOG.0.get() };
    (catalog.file_bytes(), catalog.len())
}

#[cfg(feature = "linux-launch-runtime")]
pub fn children(path: &str) -> Result<alloc::vec::Vec<(&'static str, Node<'static>)>, i64> {
    assert!(READY.load(Ordering::Acquire));
    let entries = unsafe { &*CATALOG.0.get() }.children(path)?;
    #[cfg(feature = "apk-runtime")]
    let entries = {
        let mut entries = entries;
        entries.retain(|(_, node)| candidate_visible(node.path));
        entries
    };
    #[cfg(feature = "apk-pair")]
    let entries = {
        let mut entries = entries;
        entries.retain_mut(|(_, node)| match visible(*node) {
            Ok(mapped) => {
                *node = mapped;
                true
            }
            Err(_) => false,
        });
        entries
    };
    Ok(entries)
}
