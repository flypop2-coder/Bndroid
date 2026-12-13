//! Immutable, explicitly supplied runtime files. The host archive is read once
//! before userspace; lookup never reaches host paths or a writable guest disk.
use crate::driver::fw_cfg::FwCfgMmio;
use bndroid_kernel::{
    fdt::FwCfgMmioRegion,
    fw_cfg::{
        FILE_DIRECTORY_HEADER_BYTES, FILE_DIRECTORY_SELECTOR, FILE_ENTRY_BYTES, directory_count,
        find_unique_file,
    },
};
use core::{
    cell::UnsafeCell,
    sync::atomic::{AtomicBool, Ordering},
};

use bndroid_kernel::linux_fs::{Archive, Kind, Node, Path};
const ROOTFS_BYTES: usize = if cfg!(feature = "apk-large-rootfs") {
    352 * 1024 * 1024
} else if cfg!(feature = "framework-runtime") {
    320 * 1024 * 1024
} else if cfg!(feature = "art-runtime") {
    96 * 1024 * 1024
} else {
    8 * 1024 * 1024
};
const DIRECTORY_BYTES: usize = FILE_DIRECTORY_HEADER_BYTES + 64 * FILE_ENTRY_BYTES;
#[repr(align(4096))]
struct Storage(UnsafeCell<[u8; ROOTFS_BYTES]>);
unsafe impl Sync for Storage {}
static STORAGE: Storage = Storage(UnsafeCell::new([0; ROOTFS_BYTES]));
struct Catalog(UnsafeCell<Archive<'static>>);
unsafe impl Sync for Catalog {}
static CATALOG: Catalog = Catalog(UnsafeCell::new(Archive::empty()));
static READY: AtomicBool = AtomicBool::new(false);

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

    pub(super) fn init(
        transport: &mut FwCfgMmio,
        directory: &[u8],
        catalog: &Archive<'_>,
    ) -> Result<(), &'static str> {
        let file = find_unique_file(directory, b"opt/bndroid/apk-identity")
            .map_err(|_| "ambiguous APK boot record")?;
        let profiles = crate::userboot::compiled_profiles();
        if !requires_record(profiles) {
            return if file.is_none() {
                Ok(())
            } else {
                Err("unexpected APK boot record")
            };
        }
        let file = file.ok_or("missing APK boot record")?;
        let length = file.size as usize;
        if !(1..=LIMIT).contains(&length) {
            return Err("bad APK boot record size");
        }
        transport
            .dma_read(
                file.selector,
                SESSION.record.get().cast::<u8>() as usize,
                length,
            )
            .map_err(|_| "APK boot record read failed")?;
        // SAFETY: this is the last write to the record, during single-threaded boot.
        let bytes =
            unsafe { core::slice::from_raw_parts(SESSION.record.get().cast::<u8>(), length) };
        let binding = Binding::parse(profiles, bytes)?;
        if !catalog.has_base_apk(binding.package()) {
            return Err("expected base APK missing from rootfs");
        }
        crate::kprintln!(
            "LINUX_APK_IDENTITY package={} sha256={} manager=1 profile=2",
            binding.package(),
            binding.digest()
        );
        // SAFETY: no profile is accessible until the catalog is published.
        unsafe {
            *SESSION.binding.get() = Some(binding);
        }
        Ok(())
    }

    pub(super) fn profile(index: usize, profile: Profile) -> Option<Profile> {
        if !READY.load(Ordering::Acquire) {
            return None;
        }
        // SAFETY: init published both immutable fields through READY.
        let binding = unsafe { &*SESSION.binding.get() };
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

pub fn init(region: Option<FwCfgMmioRegion>) -> Result<(), &'static str> {
    if READY.load(Ordering::Acquire) {
        return Err("rootfs already initialized");
    }
    let mut transport = unsafe { FwCfgMmio::probe(region.ok_or("rootfs requires fw_cfg")?) }
        .map_err(|_| "rootfs transport failed")?;
    let mut directory = [0; DIRECTORY_BYTES];
    transport
        .dma_read(
            FILE_DIRECTORY_SELECTOR,
            directory.as_mut_ptr() as usize,
            FILE_DIRECTORY_HEADER_BYTES,
        )
        .map_err(|_| "rootfs directory read failed")?;
    let count = directory_count(&directory[..FILE_DIRECTORY_HEADER_BYTES])
        .map_err(|_| "invalid directory")? as usize;
    if count > 64 {
        return Err("rootfs directory too large");
    }
    let length = FILE_DIRECTORY_HEADER_BYTES + count * FILE_ENTRY_BYTES;
    transport
        .dma_read(
            FILE_DIRECTORY_SELECTOR,
            directory.as_mut_ptr() as usize,
            length,
        )
        .map_err(|_| "rootfs directory read failed")?;
    let file = find_unique_file(&directory[..length], b"opt/bndroid/rootfs")
        .map_err(|_| "ambiguous rootfs input")?
        .ok_or("missing runtime rootfs input")?;
    if file.size as usize > ROOTFS_BYTES {
        return Err("runtime rootfs exceeds profile byte limit");
    }
    transport
        .dma_read(
            file.selector,
            STORAGE.0.get().cast::<u8>() as usize,
            file.size as usize,
        )
        .map_err(|_| "rootfs read failed")?;
    // Initialized exactly once before READY; the archive and file data are
    // immutable for all remaining kernel and guest lifetimes.
    let bytes =
        unsafe { core::slice::from_raw_parts(STORAGE.0.get().cast::<u8>(), file.size as usize) };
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
    for (index, path) in [
        "proc",
        "proc/self",
        "proc/self/stat",
        "proc/self/maps",
        "proc/self/cmdline",
    ]
    .into_iter()
    .enumerate()
    {
        catalog
            .insert(Node {
                path,
                data: &[],
                kind: if index < 2 {
                    Kind::Directory
                } else {
                    Kind::File
                },
                mode: if index < 2 { 0o555 } else { 0o444 },
                inode: 0x10000 + index as u64,
            })
            .map_err(|_| "reserved proc path")?;
    }
    #[cfg(feature = "linux-launch-runtime")]
    for node in crate::linux_security::nodes() {
        catalog
            .insert(node)
            .map_err(|_| "reserved security interface")?;
    }
    #[cfg(feature = "apk-runtime")]
    apk::init(&mut transport, &directory[..length], catalog)?;
    #[cfg(feature = "apk-checkpoint")]
    crate::linux_checkpoint::init(&mut transport, &directory[..length])?;
    #[cfg(feature = "apk-tcp")]
    crate::linux_tcp::configure(&mut transport, &directory[..length])?;
    let files = catalog.len();
    READY.store(true, Ordering::Release);
    crate::kprintln!(
        "LINUX_ROOTFS_OK files={} bytes={} writable=0 capacity={}",
        files,
        file.size,
        ROOTFS_BYTES
    );
    Ok(())
}

pub fn resolve(path: &Path, follow: bool) -> Result<Node<'static>, i64> {
    assert!(READY.load(Ordering::Acquire));
    unsafe { &*CATALOG.0.get() }.resolve(path, follow)
}

pub fn usage() -> (usize, usize) {
    assert!(READY.load(Ordering::Acquire));
    let catalog = unsafe { &*CATALOG.0.get() };
    (catalog.file_bytes(), catalog.len())
}

#[cfg(feature = "linux-launch-runtime")]
pub fn children(path: &str) -> Result<alloc::vec::Vec<(&'static str, Node<'static>)>, i64> {
    assert!(READY.load(Ordering::Acquire));
    unsafe { &*CATALOG.0.get() }.children(path)
}
