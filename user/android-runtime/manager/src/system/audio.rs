//! Process-local Android PlayerBase registry. Identity comes from the
//! manager's authenticated Binder endpoint, never a client-provided UID.
//! Tracking a player does not grant microphone access or produce PCM.
use super::*;
use std::collections::BTreeMap;

pub fn oneway(code: u32) -> bool {
    matches!(
        code,
        AUDIO_ATTRIBUTES | AUDIO_SESSION | AUDIO_EVENT | AUDIO_RELEASE
    )
}

struct Player {
    binder: Handle,
    session: i32,
    state: i32,
}

pub struct Players {
    player: Class,
    ids: BTreeMap<i32, Player>,
    next: i32,
}

/// AudioAttributes written without a Bundle. Validate all tag and flag
/// words before touching the following player reference.
fn attributes(p: &Parcel) -> Result {
    bounded(p, 0, 1004)?; // usage including system usages
    bounded(p, 0, 5)?;
    bounded(p, -1, 2000)?;
    p.int()?;
    p.expect(0)?;
    for _ in 0..bounded(p, 0, 16)? {
        check(p.read_string(192)?.is_some())?;
    }
    p.expect(-1977)
}

impl Players {
    pub fn new() -> Result<Self> {
        Ok(Self {
            player: Class::define(c"android.media.IPlayer")?,
            ids: BTreeMap::new(),
            next: 1,
        })
    }
    fn track(&mut self, p: &Parcel, out: &mut Parcel) -> Result {
        if self.ids.len() >= 32 || self.next == i32::MAX {
            return out.status(IllegalState);
        }
        p.expect(1)?;
        let kind = bounded(p, 1, 3)?;
        attributes(p)?;
        let binder = p.object()?;
        let session = bounded(p, 0, i32::MAX)?;
        p.finish()?;
        if !binder.remote()
            || binder.associate(self.player).is_err()
            || self.ids.values().any(|v| v.binder == binder)
        {
            return out.status(Security);
        }
        let id = self.next;
        let result = answer(out, id);
        if result.is_ok() {
            self.next += 1;
            self.ids.insert(
                id,
                Player {
                    binder,
                    session,
                    state: 1,
                },
            );
            println!("APK_AUDIO_TRACK type={kind} live={}", self.ids.len());
        }
        result
    }
    pub fn query(&mut self, Query { code, p, out, .. }: Query<'_>) -> Result {
        if code == AUDIO_TRACK {
            return self.track(p, out);
        }
        if !oneway(code) {
            return Err(UNKNOWN);
        }
        let id = p.int()?;
        let player = self.ids.get_mut(&id).ok_or(PERMISSION_DENIED)?;
        match code {
            AUDIO_RELEASE => {
                p.finish()?;
                self.ids.remove(&id);
                println!("APK_AUDIO_RELEASE live={}", self.ids.len());
            }
            AUDIO_ATTRIBUTES => {
                p.expect(1)?;
                attributes(p)?;
                p.finish()?;
            }
            AUDIO_SESSION => {
                let session = bounded(p, 0, i32::MAX)?;
                p.finish()?;
                player.session = session;
            }
            AUDIO_EVENT => {
                let state = bounded(p, -1, 5)?;
                for _ in 0..bounded(p, -1, 32)? {
                    p.int()?;
                }
                p.finish()?;
                player.state = state;
            }
            _ => return Err(UNKNOWN),
        }
        Ok(())
    }
}
