//! Private AndroidBox process ABI. No Android application sees service
//! internals. The kernel checks the active grant before dispatching each op.
pub const SET_APP_LOOPBACK: u64 = 0x424e4c50;
pub const GET_APP_TRAFFIC: u64 = 0x424e5453;
/// Manager-only process snapshot in KiB (PSS, RSS, private, shared).
pub const GET_PROCESS_MEMORY: u64 = 0x424e504d;
/// The caller's assigned Android volume, in bytes (total, available).
pub const GET_APP_STORAGE: u64 = 0x424e5354;
/// A fixed 10 ms packet or a null pointer to query outstanding periods.
pub mod audio {
    pub const PLAYBACK: u64 = 0x424e4155;
    pub const RATE: usize = 48_000;
    pub const FRAMES: usize = RATE / 100;
    pub const BYTES: usize = FRAMES * 2 * 2;
}

pub mod buffer;
pub mod clipboard {
    pub const TRANSFER: u64 = 0x424e434c;
    pub const VERSION: u64 = 0;
    pub const READ: u64 = 1;
    pub const WRITE: u64 = 2;
}
pub mod share {
    pub const TRANSFER: u64 = 0x424e5348;
    pub const REGISTER: u64 = 0;
    pub const QUERY: u64 = 1;
    pub const SEND: u64 = 2;
    pub const RECEIVE: u64 = 3;
    pub const CANCEL: u64 = 4;
    pub const SEND_FILE: u64 = 5;
    pub const RECEIVE_FILE: u64 = 6;
    pub const OPEN_FILE: u64 = 7;
    pub const FILE_SIZE: u64 = 8;
}
pub mod display {
    pub const WIDTH: i32 = 720;
    pub const HEIGHT: i32 = 1600;
    pub const DENSITY: i32 = 320;
    pub const STATUS_HEIGHT: i32 = 56;
    pub const HANDLE_HEIGHT: i32 = 48;

    /// The second task is composited by the kernel. No peer pixels cross
    /// the Binder boundary. Zero means the compositor has no second card.
    pub mod overview {
        pub const CARD_WIDTH: usize = 468;
        pub const CARD_HEIGHT: usize = 1040;
        pub const TOP: usize = 301;
        pub const RADIUS: usize = 45;
        pub const LEFT: usize = (super::WIDTH as usize - CARD_WIDTH) / 2;
        pub const PEEK: usize = 628;
        pub const MAX_DIM: u64 = 156;
        const _: () = assert!(
            TOP + CARD_HEIGHT <= super::HEIGHT as usize
                && LEFT < PEEK
                && PEEK < super::WIDTH as usize
        );
        pub const fn placement(arg: u64) -> Option<(usize, u32)> {
            let offset = arg & 1023;
            let dim = arg >> 10;
            if offset == 0 || offset > (PEEK - LEFT + 1) as u64 || dim > MAX_DIM {
                return None;
            }
            Some((PEEK + 1 - offset as usize, 255 - dim as u32))
        }
    }

    pub const PRESENT: u64 = 0xb740;
    pub const TOUCH: u64 = 0xb741;
    pub const KEY: u64 = 0xb742;
    pub const TASK: u64 = 0xb743;

    #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
    #[repr(C)]
    pub struct Event {
        pub kind: u16,
        pub code: u16,
        pub value: i32,
    }
    const _: () = assert!(core::mem::size_of::<Event>() == 8);
}

/// Private protocol between the one-shot package preparer and the manager.
pub mod installer {
    // A large APK may contribute hundreds of shared objects alongside
    // the framework, WebView provider and factory TLS certificates.
    pub const ROOTFS_NODES: usize = 1280;
    pub const CONTROL_SERVICE: &core::ffi::CStr = c"bndroid.application";
    pub const CONTROL_DESCRIPTOR: &core::ffi::CStr = c"org.bndroid.core.IApplicationControl";
    pub const VERSION: i32 = 41;
    pub mod workers {
        pub const REQUEST: u64 = 0x424e5750;
        // Two utility roles plus a small pool of concurrent tab/content
        // processes. Cloning and physical backing remain demand driven.
        pub const SLOTS: usize = 7;
        pub const MAX_GENERATIONS: u64 = 16;
        pub const fn first(webview: bool) -> usize {
            5 + webview as usize
        }
        pub const fn sequence(slot: usize) -> i64 {
            3 + slot as i64
        }
        pub const SEQUENCES: [&str; SLOTS] = [
            "seq=3", "seq=4", "seq=5", "seq=6", "seq=7", "seq=8", "seq=9",
        ];
        pub const NICE: &str = "--nice-name=bndroid.worker";
        pub fn private_name(package: &str, process: &str) -> bool {
            process.len() <= 255
                && process
                    .strip_prefix(package)
                    .and_then(|s| s.strip_prefix(':'))
                    .is_some_and(|s| {
                        !s.is_empty()
                            && s.bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b"_.$-".contains(&b))
                    })
        }
    }
    pub mod webview {
        pub const NAME: &str = "com.google.android.webview";
        pub const LIBRARY: &str = "com.google.android.trichromelibrary";
        pub const UID: i32 = 10980;
        pub const PROVIDER: &str = "/system/app/WebViewGoogle/WebViewGoogle.apk";
        pub const RENDERER: &str = "org.chromium.content.app.SandboxedProcessService0";
        pub const ISOLATED_UID: u32 = 99000;
        pub const PROFILE: u32 = 5;
        /// Manager-only request for the next isolated renderer generation.
        pub const REQUEST: u64 = 0x424e5752;
        pub const SEQUENCE: i64 = 2;

        // A separate renderer only needs the small VM budget. Both the
        // launch compiler and the kernel derive its argument from the app.
        pub fn renderer_arg(argument: &[u8]) -> &[u8] {
            match argument {
                b"-Xmx192m" | b"-Xmx224m" => b"-Xmx128m",
                _ => argument,
            }
        }
        // Bound the total number of renderer generations during this
        // temporary session. At most one is alive at any time.
        pub const MAX_GENERATIONS: u64 = super::workers::MAX_GENERATIONS;
    }
    pub const MAX_PROPERTIES: i32 = 512;
    // Keep room for concurrent Binder transactions in an app's 1 MiB mapping.
    pub const MAX_PACKAGE_REPLY: i32 = 768 * 1024;
    pub const MAX_INLINE_COMPONENTS: i32 = 128;
    pub const MAX_COMPONENTS: i32 = 4096;
    pub const MAX_SERVICES: i32 = 512;
    pub const MAX_RECEIVERS: i32 = 256;
    pub const MAX_PROVIDERS: i32 = 96;
    pub const MAX_PERMISSIONS: i32 = 512;
    pub const MAX_PARTS: u8 = 32;
    pub const MAX_INSTALL: i32 = 8 * 1024 * 1024;
    /// Activity.requestPermissions targets the local permission broker.
    pub const PERMISSION_CONTROLLER: &str = "org.bndroid.permissioncontroller";
    pub const PERMISSION_WHO: &str = "@android:requestPermissions:";
    pub const PART: i32 = 512 * 1024;
    pub const STATUS: u32 = 1;
    pub const PUBLISH: u32 = 2;
    pub const ENDPOINTS: u32 = 3;
    pub const GRANT: u32 = 4;
    pub const PUBLISH_PART: u32 = 5;
}
