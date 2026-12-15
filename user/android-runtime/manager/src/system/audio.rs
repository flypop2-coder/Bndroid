//! Process-local Android PlayerBase registry. Identity comes from the
//! manager's authenticated Binder endpoint, never a client-provided UID.
//! Tracking a player does not grant microphone access or produce PCM.
use super::*;
use std::collections::BTreeMap;
mod focus;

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
    routes: Class,
    observer: Option<Handle>,
    focus: focus::Focus,
    ids: BTreeMap<i32, Player>,
    next: i32,
}

/// AudioAttributes written without a Bundle. Validate all tag and flag
/// words before touching the following player reference.
pub(crate) fn attributes(p: &Parcel) -> Result {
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
            routes: Class::define(c"android.media.IAudioRoutesObserver")?,
            observer: None,
            focus: focus::Focus::new()?,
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
    pub(super) fn active(&self) -> bool {
        self.ids.values().any(|p| p.state == 2)
    }
    pub fn query(&mut self, Query { code, p, out, pkg }: Query<'_>) -> Result {
        match code {
            AUDIO_TRACK => return self.track(p, out),
            AUDIO_FOCUS | AUDIO_ABANDON | AUDIO_FORGET | AUDIO_CURRENT => {
                return self.focus.query(Query { code, p, out, pkg });
            }
            AUDIO_MODE | AUDIO_MASTER_MUTE | AUDIO_BLUETOOTH | AUDIO_FIXED | AUDIO_SCO => {
                p.finish()?;
                return answer(out, 0);
            }
            AUDIO_RINGER_EXTERNAL | AUDIO_RINGER_INTERNAL => {
                p.finish()?;
                return answer(out, 2); // RINGER_MODE_NORMAL on the local output
            }
            AUDIO_RINGER_VALID => {
                let mode = p.int()?;
                p.finish()?;
                return answer(out, i32::from((0..=2).contains(&mode)));
            }
            AUDIO_MUSIC_ACTIVE => {
                let remote = bit(p)?;
                p.finish()?;
                return answer(out, i32::from(!remote && self.active()));
            }
            AUDIO_WATCH_ROUTES => {
                let binder = p.object()?;
                p.finish()?;
                if !binder.remote() || binder.associate(self.routes).is_err() {
                    return out.status(Security);
                }
                // One local route, with no Bluetooth device name. Retain
                // the observer only for this application's lifetime.
                self.observer = Some(binder);
                answer(out, 1)?;
                out.put_int(1)?; // TextUtils null CharSequence
                out.put_string(None)?;
                return out.put_int(0); // AudioRoutesInfo.MAIN_SPEAKER
            }
            AUDIO_STREAM_VOLUME | AUDIO_STREAM_MIN | AUDIO_STREAM_MAX | AUDIO_STREAM_MUTE => {
                // QEMU has a software-only fixed-gain output. Queries
                // must agree even if a client normalizes by max volume.
                let stream = bounded(p, 0, 11)?;
                p.finish()?;
                let max = [5, 7, 7, 15, 7, 7, 15, 7, 15, 15, 15, 15][stream as usize];
                return answer(
                    out,
                    match code {
                        AUDIO_STREAM_VOLUME | AUDIO_STREAM_MAX => max,
                        AUDIO_STREAM_MIN if matches!(stream, 0 | 4 | 6) => 1,
                        _ => 0,
                    },
                );
            }
            _ if oneway(code) => (),
            _ => return Err(UNKNOWN),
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
