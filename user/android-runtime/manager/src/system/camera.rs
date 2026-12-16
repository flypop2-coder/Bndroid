//! SDK 36.1 ICameraService. The standard virtual machine has no image
//! source. Return an empty inventory through the real Binder interface so
//! Camera1, Camera2 and their availability listeners can finish discovery.
use super::*;

const ALREADY_EXISTS: i32 = 2;
const ILLEGAL_ARGUMENT: i32 = 3;
const MAX_LISTENERS: usize = 32;

#[derive(Default)]
pub struct Cameras {
    listeners: Vec<Handle>,
}

// The Java and native clients send an AIDL AttributionSourceState followed by
// a device policy. No caller-provided attribution grants access to a device.
fn attribution(p: &Parcel) -> Result {
    p.expect(1)?;
    let start = p.pos();
    let size = bounded(p, 16, p.remaining())?;
    check(size % 4 == 0)?;
    p.seek(start + size)?;
    bounded(p, 0, 1)?;
    p.finish()
}

impl Cameras {
    fn listener(&mut self, p: &Parcel, out: &mut Parcel, add: bool) -> Result {
        let Ok(callback) = p.object() else {
            return out.service_error(ILLEGAL_ARGUMENT);
        };
        if !callback.remote() || !p.end() {
            return out.service_error(ILLEGAL_ARGUMENT);
        }
        self.listeners.retain(Handle::alive);
        let position = self
            .listeners
            .iter()
            .position(|listener| *listener == callback);
        if add {
            if position.is_some() {
                return out.service_error(ALREADY_EXISTS);
            }
            if self.listeners.len() >= MAX_LISTENERS {
                return out.status(IllegalState);
            }
            self.listeners.push(callback);
            if self.listeners.len() == 1 {
                println!("APK_CAMERA_INVENTORY cameras=0");
            }
            // CameraStatus[] is an array, not a nullable typed object.
            answer(out, 0)
        } else if let Some(index) = position {
            self.listeners.swap_remove(index);
            out.success()
        } else {
            out.service_error(ILLEGAL_ARGUMENT)
        }
    }
    pub fn query(&mut self, Query { code, p, out, .. }: Query<'_>) -> Result {
        match code {
            CAMERA_COUNT => {
                if bounded(p, 0, 1).is_err() || attribution(p).is_err() {
                    return out.service_error(ILLEGAL_ARGUMENT);
                }
                answer(out, 0)
            }
            CAMERA_LISTEN | CAMERA_REMOVE => self.listener(p, out, code == CAMERA_LISTEN),
            CAMERA_TAGS | CAMERA_CACHE => {
                p.finish()?;
                // Native parcelables: an object-present marker, then a zero
                // tag/descriptor count. An empty descriptor has no sections.
                answer(out, 1)?;
                out.put_int(0)
            }
            CAMERA_CONCURRENT => {
                p.finish()?;
                answer(out, 0)
            }
            CAMERA_HIDDEN => {
                p.name()?;
                p.finish()?;
                answer(out, 0)
            }
            CAMERA_CONCURRENT_SUPPORTED => {
                // A concurrent set cannot be formed with an empty inventory.
                if !(0..=64 * 1024).contains(&p.remaining()) {
                    return out.status(IllegalArgument);
                }
                answer(out, 0)
            }
            CAMERA_INFO
            | CAMERA_CHARACTERISTICS
            | CAMERA_REQUEST
            | CAMERA_LEGACY
            | CAMERA_CONNECT
            | CAMERA_OPEN
            | CAMERA_TORCH
            | CAMERA_STRENGTH
            | CAMERA_GET_STRENGTH => {
                // Every ID is invalid. Never manufacture metadata, a device
                // handle, a torch status, or a camera permission.
                out.service_error(ILLEGAL_ARGUMENT)
            }
            _ => Err(UNKNOWN),
        }
    }
}
