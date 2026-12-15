//! SDK 36.1 android.gui.ISurfaceComposer queries for the software display.
//! Native clients wait for this AIDL endpoint separately from the older
//! android.ui.ISurfaceComposer transaction endpoint. The host owns no
//! physical Android display handles, hardware vsync source or protected path.
mod vsync;
use bndr_binder::{IllegalArgument, Parcel, Platform, Result, UNKNOWN, time};
use bndr_sm::application_lifecycle::Peer;
pub use vsync::Vsync;

const PERIOD: i64 = 16_666_667;
fn now() -> Result<i64> {
    time::nanos(libc::CLOCK_MONOTONIC)
}
fn scheduling_policy(out: &mut Parcel) -> Result {
    out.put_int(1)?;
    out.put_int(12)?;
    out.put_int(0)?; // SCHED_OTHER
    out.put_int(0)
}

const EVENT_CONNECTION: u32 = 2;
const CONNECTION: u32 = 3;
const PHYSICAL_IDS: u32 = 6;
const PHYSICAL_TOKEN: u32 = 7;
const FRAME_TIMESTAMPS: u32 = 8;
const DISPLAY_STATS: u32 = 10;
const BOOT_MODE_SUPPORTED: u32 = 19;
const HDR_CONVERSION_SUPPORTED: u32 = 22;
const COMPOSITION_PREFERENCE: u32 = 34;
const PROTECTED_CONTENT: u32 = 38;
const MAX_ACQUIRED_BUFFERS: u32 = 67;
const SCHEDULING_POLICY: u32 = 72;

impl Vsync {
    pub fn query(
        &mut self,
        api: Platform,
        peer: Peer,
        code: u32,
        p: &Parcel,
        out: &mut Parcel,
    ) -> Result {
        match code {
            EVENT_CONNECTION => {
                let source = p.int()?;
                let events = p.int()?;
                p.binder()?;
                if !matches!(source, 0 | 1) || events < 0 {
                    return out.status(IllegalArgument);
                }
            }
            DISPLAY_STATS => {
                if p.binder()?.is_some() {
                    return out.status(IllegalArgument);
                }
            }
            PHYSICAL_TOKEN => {
                p.long()?;
            }
            CONNECTION
            | PHYSICAL_IDS
            | FRAME_TIMESTAMPS
            | BOOT_MODE_SUPPORTED
            | HDR_CONVERSION_SUPPORTED
            | COMPOSITION_PREFERENCE
            | PROTECTED_CONTENT
            | MAX_ACQUIRED_BUFFERS
            | SCHEDULING_POLICY => (),
            _ => {
                eprintln!("APK_COMPOSER_AIDL_UNSUPPORTED code={code}");
                return Err(UNKNOWN);
            }
        }
        p.finish()?;
        out.success()?;
        match code {
            EVENT_CONNECTION => self.open(api, peer, out),
            CONNECTION | PHYSICAL_TOKEN => out.put_binder(None),
            PHYSICAL_IDS | FRAME_TIMESTAMPS => out.put_int(0),
            BOOT_MODE_SUPPORTED | HDR_CONVERSION_SUPPORTED | PROTECTED_CONTENT => {
                out.put_bool(false)
            }
            DISPLAY_STATS => {
                // Use the same 60 Hz timebase as the framework Display.Mode.
                out.put_int(1)?;
                out.put_int(20)?;
                out.put_long((now()? / PERIOD + 1) * PERIOD)?;
                out.put_long(PERIOD)
            }
            COMPOSITION_PREFERENCE => {
                const SRGB: i32 = 0x0881_0000;
                const RGBA_8888: i32 = 1;
                out.put_int(1)?;
                out.put_int(20)?;
                for value in [SRGB, RGBA_8888, SRGB, RGBA_8888] {
                    out.put_int(value)?;
                }
                Ok(())
            }
            MAX_ACQUIRED_BUFFERS => out.put_int(1),
            SCHEDULING_POLICY => scheduling_policy(out),
            _ => unreachable!(),
        }
    }
}
