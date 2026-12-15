//! Immutable software display, window metrics and session input devices.
//! Dispatch never has access to scanout or the physical input grants.
use crate::package::{Package, bounded, check};
use bndr_binder::{codes::*, *};

pub struct Display {
    pub seen: bool,
    listener: Option<(Handle, i64)>,
    touch_mode: bool,
    inputs: [bool; 2],
    input_listener: Option<Handle>,
    recording_observers: Vec<Handle>,
    contexts: Vec<Handle>,
    ime: Option<(Handle, Handle)>,
}
impl Default for Display {
    fn default() -> Self {
        Self {
            seen: false,
            listener: None,
            touch_mode: true,
            inputs: [false; 2],
            input_listener: None,
            recording_observers: Vec::new(),
            contexts: Vec::new(),
            ime: None,
        }
    }
}
impl Display {
    pub fn display(&mut self, pkg: &Package, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        match code {
            DISPLAY_GAMUT | DISPLAY_OVERLAY => {
                p.finish()?;
                out.success()?;
                out.put_int(0)
            }
            DISPLAY_INFO => {
                let id = p.int()?;
                p.finish()?;
                out.success()?;
                if id != 0 {
                    return out.put_int(0);
                }
                out.copy(&pkg.data()?.display()?.info)?;
                if !self.seen {
                    use bndr_abi::android::display::{DENSITY, HEIGHT, WIDTH};
                    println!(
                        "APK_DISPLAY_INFO id=0 width={WIDTH} height={HEIGHT} density={DENSITY}"
                    );
                    self.seen = true
                }
                Ok(())
            }
            DISPLAY_WIFI_STATUS => {
                // A present WifiDisplayStatus with no feature, scan, active
                // device or remembered displays, and a default client session.
                p.finish()?;
                out.success()?;
                out.put_int(1)?;
                for _ in 0..5 {
                    out.put_int(0)?;
                }
                out.put_bool(true)?;
                out.put_int(0)?;
                for _ in 0..3 {
                    out.put_name("")?;
                }
                Ok(())
            }
            DISPLAY_IDS => {
                p.boolean()?;
                p.finish()?;
                out.success()?;
                out.put_int(1)?;
                out.put_int(0)
            }
            DISPLAY_UID => {
                let (uid, id) = (p.int()?, p.int()?);
                p.finish()?;
                out.success()?;
                out.put_bool(id == 0 && uid == calling_uid() as i32)
            }
            DISPLAY_MASK | DISPLAY_REGISTER => {
                let Some(listener) = p.binder()? else {
                    return out.status(IllegalArgument);
                };
                let events = if code == DISPLAY_MASK { p.long()? } else { 7 };
                p.finish()?;
                self.listener = Some((listener, events));
                out.success()
            }
            _ => {
                eprintln!("APK_DISPLAY_UNSUPPORTED code={code}");
                Err(UNKNOWN)
            }
        }
    }
    pub fn window(
        &mut self,
        pkg: &Package,
        app: &Handle,
        tokens: &[&Handle],
        code: u32,
        p: &Parcel,
        out: &mut Parcel,
    ) -> Result {
        let d = pkg.data()?.display()?;
        match code {
            WINDOW_KEYGUARD_LOCKED | WINDOW_KEYGUARD_SECURE => {
                if code == WINDOW_KEYGUARD_SECURE && p.int()? != 0 {
                    return out.status(Security);
                }
                p.finish()?;
                out.success()?;
                return out.put_bool(false);
            }
            WINDOW_ANIMATOR_SCALE | WINDOW_ROTATION => (),
            WINDOW_RECORDING_REGISTER | WINDOW_RECORDING_UNREGISTER => {
                if !pkg.data()?.catalog.grants.detect_recording {
                    return out.status(Security);
                }
                let observer = p.object()?;
                p.finish()?;
                if !observer.remote() {
                    return out.status(IllegalArgument);
                }
                if code == WINDOW_RECORDING_UNREGISTER {
                    self.recording_observers.retain(|h| h != &observer);
                    return out.success();
                }
                if !self.recording_observers.contains(&observer) {
                    if self.recording_observers.len() >= 8 {
                        return out.status(IllegalState);
                    }
                    observer
                        .associate(Class::define(c"android.window.IScreenRecordingCallback")?)?;
                    self.recording_observers.push(observer);
                }
                // This broker never projects a window to another display.
                out.success()?;
                return out.put_bool(false);
            }
            WINDOW_SET_TOUCH_MODE => {
                let (value, id) = (p.int()?, p.int()?);
                if !p.end() || id != 0 || !matches!(value, 0 | 1) || !pkg.id.screen {
                    return out.status(IllegalArgument);
                }
                if self.touch_mode != (value == 1) {
                    println!("APK_TOUCH_MODE display=0 enabled={value}")
                }
                self.touch_mode = value == 1;
                return out.success();
            }
            WINDOW_AREA | WINDOW_CONTENT | WINDOW_TOKEN => {
                crate::package::application(p, app)?;
                let client = p.object()?;
                if !client.remote() || &client == app || tokens.contains(&&client) {
                    return out.status(Security);
                }
                match code {
                    WINDOW_AREA => {
                        bounded(p, 1, 2999)?;
                        p.expect(0)?; // only the default display
                        if p.boolean()? {
                            p.expect(0)?;
                        } // no untrusted Bundle options
                    }
                    WINDOW_CONTENT => p.expect(0)?,
                    _ => {
                        let parent = p.object()?;
                        if !tokens.contains(&&parent) || !self.contexts.contains(&client) {
                            return out.status(Security);
                        }
                    }
                }
                p.finish()?;
                if !self.contexts.contains(&client) {
                    if self.contexts.len() >= 32 {
                        return out.status(IllegalState);
                    }
                    self.contexts.push(client);
                }
                out.success()?;
                out.put_int(1)?;
                out.copy(&d.config)?;
                return out.put_int(0);
            }
            WINDOW_DETACH => {
                let client = p.object()?;
                p.finish()?;
                self.contexts.retain(|c| c != &client);
                return out.success();
            }
            WINDOW_INSETS => {
                let id = p.int()?;
                if let Some(token) = p.binder()?
                    && !tokens.contains(&&token)
                    && !self.contexts.contains(&token)
                {
                    return out.status(Security);
                }
                if id != 0 {
                    return out.status(IllegalArgument);
                }
            }
            WINDOW_INITIAL_SIZE
            | WINDOW_BASE_SIZE
            | WINDOW_STABLE
            | WINDOW_POSSIBLE
            | WINDOW_SCALE
            | WINDOW_BASE_DENSITY
            | WINDOW_INITIAL_DENSITY
            | WINDOW_NAVIGATION
            | WINDOW_TOUCH_MODE => {
                if bounded(p, 0, if code == WINDOW_SCALE { 2 } else { 0 }).is_err() {
                    return out.status(IllegalArgument);
                }
            }
            _ => {
                eprintln!("APK_WINDOW_UNSUPPORTED code={code}");
                return Err(UNKNOWN);
            }
        }
        p.finish()?;
        out.success()?;
        match code {
            WINDOW_INSETS => out.copy(&d.insets),
            WINDOW_INITIAL_SIZE | WINDOW_BASE_SIZE => out.copy(&d.size),
            WINDOW_STABLE => out.copy(&d.stable),
            WINDOW_POSSIBLE => {
                out.put_int(1)?;
                out.copy(&d.info)
            }
            WINDOW_ROTATION => out.put_int(0),
            WINDOW_TOUCH_MODE => out.put_bool(self.touch_mode),
            WINDOW_NAVIGATION => out.put_bool(false),
            WINDOW_ANIMATOR_SCALE | WINDOW_SCALE => out.put_float(1.0),
            _ => out.put_int(320),
        }
    }
    pub fn input(&mut self, pkg: &Package, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        let devices = pkg.data()?.preview()?;
        match code {
            INPUT_VELOCITY => {
                p.finish()?;
                out.success()?;
                out.put_string(None)
            }
            INPUT_IDS => {
                p.finish()?;
                out.success()?;
                out.put_int(2)?;
                out.put_int(-1)?;
                out.put_int(0)
            }
            INPUT_DEVICE => {
                let id = p.int()?;
                p.finish()?;
                out.success()?;
                match id {
                    -1 => out.copy(&devices.keyboard)?,
                    0 => out.copy(&devices.touch)?,
                    _ => return out.put_int(0),
                }
                if !std::mem::replace(&mut self.inputs[(id + 1) as usize], true) {
                    println!("APK_INPUT_DEVICE id={id} display=0")
                }
                Ok(())
            }
            INPUT_LISTENER => {
                let Ok(target) = p.object() else {
                    return out.status(IllegalArgument);
                };
                if !target.remote() || !p.end() || self.input_listener.is_some() {
                    return out.status(IllegalArgument);
                }
                self.input_listener = Some(target);
                out.success()
            }
            INPUT_KEY_LOCATION => {
                let (id, key) = (p.int()?, p.int()?);
                p.finish()?;
                out.success()?;
                out.put_int(if id == -1 && devices.keys.binary_search(&key).is_ok() {
                    key
                } else {
                    0
                })
            }
            INPUT_HAS_KEYS => {
                let (id, mask, count) = (p.int()?, p.int()?, bounded(p, 0, 512)?);
                let mut supported = Vec::new();
                for _ in 0..count {
                    let key = p.int()?;
                    supported.push(
                        id == -1 && mask & 0x100 != 0 && devices.keys.binary_search(&key).is_ok(),
                    )
                }
                check(p.int()? == count)?;
                p.finish()?;
                out.success()?;
                out.put_bool(true)?;
                out.put_int(count)?;
                for value in supported {
                    out.put_bool(value)?
                }
                Ok(())
            }
            _ => {
                eprintln!("APK_INPUT_UNSUPPORTED code={code}");
                Err(UNKNOWN)
            }
        }
    }
    pub fn ime(&mut self, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        match code {
            IME_ADD => {
                if self.ime.is_some() {
                    return out.status(IllegalState);
                }
                let (Ok(client), Ok(connection), Ok(0), true) =
                    (p.object(), p.object(), p.int(), p.end())
                else {
                    return out.status(IllegalArgument);
                };
                if !client.remote() || !connection.remote() || client == connection {
                    return out.status(IllegalArgument);
                }
                self.ime = Some((client, connection));
                println!("APK_INPUT_CLIENT pid={} display=0", calling_pid());
                return out.success();
            }
            IME_SUBTYPES => {
                p.optional()?;
                p.boolean()?;
                if p.int()? != 0 {
                    return out.status(Security);
                }
            }
            IME_LIST | IME_ENABLED | IME_LIST_LEGACY | IME_ENABLED_LEGACY | IME_CURRENT
            | IME_HANDWRITING => {
                if p.int()? != 0 {
                    return out.status(Security);
                }
                if matches!(code, IME_LIST | IME_LIST_LEGACY) && !(0..=2).contains(&p.int()?) {
                    return out.status(IllegalArgument);
                }
                if code == IME_HANDWRITING {
                    p.boolean()?;
                }
            }
            IME_TRACE | IME_TRACKER | IME_PICKER => (),
            _ => {
                eprintln!("APK_INPUT_METHOD_UNSUPPORTED code={code}");
                return Err(UNKNOWN);
            }
        }
        if !p.end() {
            return out.status(IllegalArgument);
        }
        out.success()?;
        match code {
            IME_TRACKER => out.put_binder(None),
            // The built-in touch keyboard is a view, not a package IME.
            // SafeList.empty() is a present object with a null writeBlob.
            IME_LIST | IME_ENABLED => {
                out.put_int(1)?;
                out.put_int(-1)
            }
            IME_CURRENT | IME_LIST_LEGACY | IME_ENABLED_LEGACY | IME_SUBTYPES => out.put_int(0),
            _ => out.put_bool(false),
        }
    }
}

/// Android 16's SurfaceView releases its layers through ISurfaceComposer
/// even when this software root has never supplied a display surface.
/// An empty transaction completes immediately. Never acknowledge layer,
/// buffer, focus or display changes which require a real producer.
pub fn compose_empty(code: u32, p: &Parcel) -> Result {
    const SET_TRANSACTION_STATE: u32 = 8;
    if code != SET_TRANSACTION_STATE {
        return Err(UNKNOWN);
    }
    let start = p.pos();
    let result = (|| {
        p.long()?; // transaction id
        p.expect(0)?; // no privileged, synchronization or wakeup flags
        p.long()?; // desired present time
        p.boolean()?;
        // FrameTimelineInfo is a size-prefixed parcelable. It carries only
        // timing metadata and has no effect when there are no layers.
        p.expect(1)?;
        let at = p.pos();
        let size = bounded(p, 4, 128)?;
        check(size % 4 == 0 && size <= p.size() - at)?;
        p.flat(at, size)?;
        p.seek(at + size)?;
        // The SDK 36.1 transport writes the complete state before its
        // apply token. Reject nonempty cache, callback, input, wakeup,
        // layer, display and frame-rate collections. A strong Binder
        // includes the 24-byte object and its 4-byte stability field.
        const EMPTY_FIELDS: i32 = 10;
        check(p.remaining() == EMPTY_FIELDS * 4 + 28)?;
        for _ in 0..EMPTY_FIELDS {
            p.expect(0)?;
        }
        check(p.object()?.remote())?;
        p.finish()
    })();
    if result.is_err() {
        eprintln!(
            "APK_COMPOSER_UNSUPPORTED offset={} length={}",
            p.pos() - start,
            p.size() - start
        );
    }
    result
}
