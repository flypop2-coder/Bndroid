//! Android PIE driven by the upstream dynamic linker and shared Bionic.
#![no_std]
#[macro_use]
#[path = "../support/bionic.rs"]
mod abi;
use core::{
    arch::asm,
    ffi::CStr,
    mem::{MaybeUninit, transmute},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};
use libc::*;
unsafe extern "C" {
    fn dprintf(fd: i32, fmt: *const c_char, ...) -> i32;
    fn cos(value: f64) -> f64;
}
macro_rules! check {
    ($expr:expr) => {
        if !$expr {
            crate::dprintf(
                2,
                c"DYNAMIC_CHECK_FAILED line=%d errno=%d\n".as_ptr(),
                line!() as i32,
                *libc::__errno(),
            );
            libc::exit(1);
        }
    };
}

mod files;
#[cfg(feature = "threads")]
mod threads;

tls_word!(local, ".tdata", 17);
static CONSTRUCTED: AtomicBool = AtomicBool::new(false);
extern "C" fn init() {
    CONSTRUCTED.store(true, Relaxed);
}
extern "C" fn fini() {
    say(c"DYNAMIC_DESTRUCTOR_OK");
}
extern "C" fn on_exit() {
    say(c"DYNAMIC_ATEXIT_OK");
}
hooks!(init, fini);

fn say(message: &CStr) {
    // SAFETY: puts consumes the provided NUL-terminated message immediately.
    unsafe {
        puts(message.as_ptr());
    }
}
type Compute = unsafe extern "C" fn(i32) -> i32;
struct Plugin {
    handle: *mut c_void,
    compute: Compute,
}
impl Plugin {
    fn load() -> Self {
        // SAFETY: Bndroid's packaged plugin defines the specified function
        // with this type. Keep the linker handle live for the call sites.
        unsafe {
            let handle = dlopen(c"libbndroidplugin.so".as_ptr(), RTLD_NOW | RTLD_LOCAL);
            if handle.is_null() {
                dprintf(2, c"DYNAMIC_DLOPEN_ERROR %s\n".as_ptr(), dlerror());
            }
            check!(!handle.is_null());
            let symbol = dlsym(handle, c"bndroid_plugin_compute".as_ptr());
            check!(!symbol.is_null());
            Self {
                handle,
                compute: transmute::<*mut c_void, Compute>(symbol),
            }
        }
    }
    fn unload(self) {
        // SAFETY: all calls using this plugin have completed.
        unsafe {
            check!(dlclose(self.handle) == 0);
        }
    }
}

#[unsafe(no_mangle)]
extern "C" fn main(argc: i32, argv: *const *const c_char) -> i32 {
    // SAFETY: Bionic provides argc valid argv strings. All foreign calls
    // operate on static C strings or live local data.
    unsafe {
        check!(argc == 2 && strcmp(*argv.add(1), c"--verify".as_ptr()) == 0);
        check!(CONSTRUCTED.load(Relaxed) && local().read_volatile() == 17);
        local().write_volatile(39);
        check!(atexit(on_exit) == 0);
        say(c"DYNAMIC_MAIN_ENTERED");
        let plugin = Plugin::load();
        check!((plugin.compute)(6) == 42 && (plugin.compute)(7) == 44);
        check!(dlsym(plugin.handle, c"no_such_export".as_ptr()).is_null() && !dlerror().is_null());
        check!(dlopen(c"no-such-library.so".as_ptr(), RTLD_NOW).is_null() && !dlerror().is_null());
        check!(local().read_volatile() == 39);
        for _ in 0..3 {
            asm!("wfi", options(nostack));
        }
        check!(local().read_volatile() == 39 && (plugin.compute)(11) == 49);
        let mut location = MaybeUninit::<Dl_info>::uninit();
        check!(dladdr(malloc as *const c_void, location.as_mut_ptr()) != 0);
        let name = location.assume_init().dli_fname;
        check!(!name.is_null() && !strstr(name, c"libc.so".as_ptr()).is_null());
        check!(cos(core::hint::black_box(0.0)) == 1.0);
        plugin.unload();
        #[cfg(feature = "threads")]
        threads::run();
        files::run();
        let heap = calloc(1, 65536).cast::<u8>();
        check!(!heap.is_null() && heap.add(65535).read_volatile() == 0);
        heap.add(65535).write_volatile(9);
        free(heap.cast());
        say(c"DYNAMIC_PROBE_OK linker=android shared_libc=1 dlopen=1 tls=1 files=1 private_mmap=1");
    }
    0
}
