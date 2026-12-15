//! All Android permission consumers consult one session grant set.
use super::*;
impl Catalog {
    pub fn granted(&self, permission: &str) -> bool {
        let g = &self.grants;
        match permission.strip_prefix("android.permission.") {
            Some("POST_NOTIFICATIONS") => g.notifications,
            Some("READ_MEDIA_IMAGES") => g.media & 1 != 0,
            Some("READ_MEDIA_VIDEO") => g.media & 2 != 0,
            Some("ACCESS_MEDIA_LOCATION") => g.media & 4 != 0,
            Some("READ_CONTACTS") => g.contacts & 1 != 0,
            Some("WRITE_CONTACTS") => g.contacts & 2 != 0,
            Some("GET_ACCOUNTS") => g.contacts & 4 != 0,
            Some("ACCESS_NETWORK_STATE") => self.network.is_some(),
            Some("CHANGE_NETWORK_STATE") => g.change_network,
            Some("DETECT_SCREEN_RECORDING") => g.detect_recording,
            Some("INTERNET") => g.loopback,
            Some("WAKE_LOCK") => g.wake_lock,
            Some("FOREGROUND_SERVICE") => g.foreground,
            Some("FOREGROUND_SERVICE_MEDIA_PLAYBACK") => g.media_playback,
            Some("READ_SYNC_SETTINGS") => g.sync_settings,
            Some("READ_SYNC_STATS") => g.sync_stats,
            _ => false,
        }
    }
}
impl Package {
    fn requestable(&self, name: &str) -> bool {
        self.id.screen
            && self.installed.as_ref().is_some_and(|i| {
                let catalog = &i.catalog;
                catalog
                    .runtime_permissions
                    .iter()
                    .any(|&slot| catalog.permissions[slot].name == name)
            })
    }
    fn granted(&self, permission: &str) -> bool {
        self.installed
            .as_ref()
            .is_some_and(|i| i.catalog.granted(permission))
    }
    pub fn check_permission(&self, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        let (Ok(perm), Ok(pid), Ok(uid)) = (p.name(), p.int(), p.int()) else {
            return out.status(IllegalArgument);
        };
        let device = if code == ACTIVITY_CHECK_DEVICE {
            p.int()
        } else {
            Ok(0)
        };
        if device.is_err() || !p.end() {
            return out.status(IllegalArgument);
        }
        let own =
            uid == calling_uid() as i32 && (pid == -1 || pid == calling_pid()) && device == Ok(0);
        out.success()?;
        out.put_int(if own && self.granted(&perm) { 0 } else { -1 })
    }
    pub fn permissions(&self, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        if code == PERMISSION_SPLITS {
            if !p.end() {
                return out.status(IllegalArgument);
            }
            out.success()?;
            return out.copy(&self.id.splits);
        }
        let request = (|| -> Result<(String, bool)> {
            let value = match code {
                PERMISSION_INFO => {
                    let perm = p.name()?;
                    check(p.name()? == self.id.name)?;
                    p.int()?;
                    (perm, true)
                }
                PERMISSION_REQUEST_STATE => {
                    let (name, perm, user) = (p.name()?, p.name()?, p.int()?);
                    (perm, user == 0 && name == self.id.name)
                }
                PERMISSION_CHECK_UID => {
                    let (uid, perm, user) = (p.int()?, p.name()?, p.int()?);
                    (perm, uid == calling_uid() as i32 && user == 0)
                }
                PERMISSION_CHECK | PERMISSION_FLAGS => {
                    let (name, perm, device, user) = (p.name()?, p.name()?, p.name()?, p.int()?);
                    (
                        perm,
                        user == 0 && name == self.id.name && device == "default:0",
                    )
                }
                PERMISSION_RATIONALE | PERMISSION_REVOKED => {
                    p.name()?;
                    let perm = p.name()?;
                    p.int()?;
                    p.int()?;
                    (perm, false)
                }
                _ => return Err(UNKNOWN),
            };
            p.finish()?;
            Ok(value)
        })();
        let (perm, visible) = match request {
            Ok(v) => v,
            Err(UNKNOWN) => return Err(UNKNOWN),
            Err(_) => return out.status(IllegalArgument),
        };
        out.success()?;
        match code {
            PERMISSION_INFO => {
                if let Some(entry) = self.installed.as_ref().and_then(|data| {
                    data.catalog
                        .permissions
                        .iter()
                        .find(|item| item.name == perm)
                }) {
                    return out.copy(&entry.info);
                }
                out.put_int(0)
            }
            PERMISSION_RATIONALE | PERMISSION_REVOKED => out.put_bool(false),
            PERMISSION_FLAGS => out.put_int(0),
            _ if visible && self.granted(&perm) => out.put_int(0),
            PERMISSION_REQUEST_STATE if visible && self.requestable(&perm) => out.put_int(1),
            PERMISSION_REQUEST_STATE => out.put_int(2),
            _ => out.put_int(-1),
        }
    }
}

const NAMES: &str = "android.content.pm.extra.REQUEST_PERMISSIONS_NAMES";
const DEVICE: &str = "android.content.pm.extra.REQUEST_PERMISSIONS_DEVICE_ID";
const RESULTS: &str = "android.content.pm.extra.REQUEST_PERMISSIONS_RESULTS";
const JAVA_BUNDLE: i32 = 0x4c44_4e42;
const STRING_ARRAY: i32 = 14;
const INT_ARRAY: i32 = 18;

impl Catalog {
    /// Decode only two object-free fields in Android ArrayMap order.
    /// The caller has no control over the result code or returned grants.
    pub(super) fn permission_result(&self, bytes: &[u8]) -> Result<(Vec<u8>, usize, usize)> {
        let p = Frame::from_flat(bytes)?;
        p.seek(0)?;
        p.expect(p.size() - 12)?;
        p.expect(JAVA_BUNDLE)?;
        p.expect(2)?;
        check(p.name()? == NAMES)?;
        p.expect(STRING_ARRAY)?;
        let count = bounded(&p, 1, 64)?;
        let mut names = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let name = p.name()?;
            check(
                name.len() <= 255
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'$')),
            )?;
            names.push(name);
        }
        check(p.name()? == DEVICE)?;
        p.expect(1)?; // VAL_INTEGER
        p.expect(0)?; // default virtual device
        p.expect(0)?; // no nested Intent
        p.finish()?;

        // Construct a new flat Bundle, never copy unvalidated caller fields.
        // ArrayMap puts RESULTS before NAMES by signed Java String.hashCode.
        let mut out = Frame::new()?;
        out.put_int(0)?;
        out.put_int(JAVA_BUNDLE)?;
        out.put_int(2)?;
        out.put_name(RESULTS)?;
        out.put_int(INT_ARRAY)?;
        out.put_int(count)?;
        let mut granted = 0;
        for name in &names {
            let allowed =
                self.permissions.iter().any(|item| item.name == *name) && self.granted(name);
            granted += usize::from(allowed);
            out.put_int(if allowed { 0 } else { -1 })?;
        }
        out.put_name(NAMES)?;
        out.put_int(STRING_ARRAY)?;
        out.put_int(count)?;
        for name in &names {
            out.put_name(name)?;
        }
        let size = out.size() - 8;
        out.put_int(0)?;
        out.seek(0)?;
        out.put_int(size)?;
        Ok((out.flat(0, out.size())?, names.len(), granted))
    }
}
