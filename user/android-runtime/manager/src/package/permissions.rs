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
            Some("INTERNET") => g.loopback,
            Some("WAKE_LOCK") => g.wake_lock,
            Some("READ_SYNC_SETTINGS") => g.sync_settings,
            Some("READ_SYNC_STATS") => g.sync_stats,
            _ => false,
        }
    }
}
impl Package {
    pub fn offline_permission(&self, name: &str) -> bool {
        self.id.screen
            && bndr_abi::android::installer::OFFLINE_REQUESTS
                .iter()
                .any(|items| items.contains(&name))
            && self.installed.as_ref().is_some_and(|i| {
                !i.catalog.granted(name)
                    && i.catalog.permissions.iter().any(|entry| entry.name == name)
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
            PERMISSION_REQUEST_STATE if visible && self.offline_permission(&perm) => out.put_int(1),
            PERMISSION_REQUEST_STATE => out.put_int(2),
            _ => out.put_int(-1),
        }
    }
}
