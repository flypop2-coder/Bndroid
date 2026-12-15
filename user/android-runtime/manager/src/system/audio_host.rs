//! Native audio discovery for the single-user software display. Android 16
//! libaudioclient uses these endpoints independently of Java IAudioService.
//! The optional virtual output does not expose a capture endpoint.
use super::*;
use crate::endpoints::State;
use bndr_abi::android::audio::{FRAMES, RATE};

mod output;
const MIXER: i32 = 10;
const LATENCY_MS: i32 = 60;

struct Subscription {
    class: Class,
    client: Option<Handle>,
}
impl Subscription {
    fn new(descriptor: &'static CStr) -> Result<Self> {
        Ok(Self {
            class: Class::define(descriptor)?,
            client: None,
        })
    }

    fn register(&mut self, p: &Parcel, out: &mut Parcel) -> Result {
        let client = p.object()?;
        p.finish()?;
        if !client.remote() || client.associate(self.class).is_err() {
            return out.status(Security);
        }
        self.client = Some(client);
        out.success()
    }
}
pub(super) struct Audio {
    policy: Subscription,
    flinger: Subscription,
    pub(super) output: output::Output,
    next: i32,
    ports: bool,
    groups: bool,
}

fn empty_ports(p: &Parcel, out: &mut Parcel) -> Result {
    // android.media.audio.common.Int is a size-prefixed inout parcelable.
    // The generation cannot change while hardware attachment is unsupported.
    p.expect(1)?; // writeParcelable presence marker
    p.expect(8)?;
    bounded(p, 0, 65536)?;
    bounded(p, 0, 65536)?; // capacity of the out vector
    p.finish()?;
    answer(out, 1)?;
    out.put_int(1)?;
    out.put_int(8)?;
    out.put_int(0)?;
    out.put_int(0)
}

impl Audio {
    pub(super) fn new(state: &State, api: Platform) -> Result<Self> {
        Ok(Self {
            output: output::Output::new(state, api)?,
            policy: Subscription::new(c"android.media.IAudioPolicyServiceClient")?,
            flinger: Subscription::new(c"android.media.IAudioFlingerClient")?,
            next: 8,
            ports: false,
            groups: false,
        })
    }

    // Native transaction numbers in the shipped SDK 36.1
    // audiopolicy-aidl-cpp and audioflinger-aidl-cpp clients.
    pub(super) fn policy(
        &mut self,
        Query { code, p, out, .. }: Query<'_>,
        playing: bool,
    ) -> Result {
        const CONNECTION: u32 = 3;
        const GET_FORCE_USE: u32 = 7;
        const GET_OUTPUT: u32 = 8;
        const IS_ACTIVE: u32 = 39;
        const REMOTE_ACTIVE: u32 = 40;
        const SOURCE_ACTIVE: u32 = 41;
        const LIST_PORTS: u32 = 51;
        const DECLARED_PORTS: u32 = 52;
        const LIST_PATCHES: u32 = 56;
        const REGISTER: u32 = 58;
        const PORT_CALLBACKS: u32 = 59;
        const GROUP_CALLBACKS: u32 = 60;
        const PHONE_STATE: u32 = 63;
        match code {
            REGISTER => self.policy.register(p, out),
            CONNECTION => {
                p.expect(1)?;
                let size = bounded(p, 4, 4096)?;
                check(size - 4 == p.remaining())?;
                // An empty topology has the same state for every address.
                p.seek(p.size())?;
                answer(out, 0)
            }
            LIST_PORTS => {
                bounded(p, 0, 2)?;
                bounded(p, 0, 3)?;
                empty_ports(p, out)
            }
            LIST_PATCHES => empty_ports(p, out),
            PORT_CALLBACKS | GROUP_CALLBACKS => {
                let enabled = bit(p)?;
                p.finish()?;
                if self.policy.client.is_none() {
                    return out.status(IllegalState);
                }
                if code == PORT_CALLBACKS {
                    self.ports = enabled;
                } else {
                    self.groups = enabled;
                }
                out.success()
            }
            IS_ACTIVE | REMOTE_ACTIVE => {
                let stream = p.int()?;
                p.int()?;
                p.finish()?;
                answer(
                    out,
                    i32::from(
                        (playing || self.output.has_playing_track())
                            && code == IS_ACTIVE
                            && stream == 3,
                    ),
                )
            }
            87 => self.output.attributes(p, out),
            GET_OUTPUT => {
                bounded(p, -1, 32)?;
                p.finish()?;
                answer(out, if self.output.enabled() { MIXER } else { 0 })
            }
            GET_FORCE_USE | SOURCE_ACTIVE | PHONE_STATE | DECLARED_PORTS => {
                if code != PHONE_STATE {
                    p.int()?;
                }
                p.finish()?;
                answer(out, 0)
            }
            _ => Err(UNKNOWN),
        }
    }

    pub(super) fn flinger(&mut self, Query { code, p, out, pkg }: Query<'_>) -> Result {
        const CREATE: u32 = 1;
        const SAMPLE_RATE: u32 = 3;
        const FORMAT: u32 = 4;
        const FRAME_COUNT: u32 = 5;
        const LATENCY: u32 = 6;
        const HAL_FRAMES: u32 = 54;
        const MASTER_VOLUME: u32 = 9;
        const MASTER_MUTE: u32 = 10;
        const MIC_MUTE: u32 = 16;
        const SET_PARAMETERS: u32 = 18;
        const PARAMETERS: u32 = 19;
        const REGISTER: u32 = 20;
        const NEW_ID: u32 = 33;
        const ACQUIRE: u32 = 34;
        const RELEASE: u32 = 35;
        const LIST_PATCHES: u32 = 49;
        match code {
            REGISTER => self.flinger.register(p, out),
            39 if self.output.enabled() => self.output.create_effect(p, out, &mut self.next),
            CREATE if self.output.enabled() => {
                self.output.create(&pkg.id.name, p, out, &mut self.next)
            }
            SAMPLE_RATE | FORMAT | FRAME_COUNT | LATENCY | HAL_FRAMES if self.output.enabled() => {
                p.expect(MIXER)?;
                p.finish()?;
                out.success()?;
                match code {
                    SAMPLE_RATE => out.put_int(RATE as i32),
                    FORMAT => output::format(out),
                    LATENCY => out.put_int(LATENCY_MS),
                    _ => out.put_long(FRAMES as i64),
                }
            }
            NEW_ID => {
                let use_id = bounded(p, 0, 7)?;
                p.finish()?;
                let id = self.next | use_id;
                self.next = self.next.checked_add(8).ok_or(NO_MEMORY)?;
                answer(out, id)
            }
            MASTER_VOLUME | MASTER_MUTE | MIC_MUTE => {
                p.finish()?;
                if code == MASTER_VOLUME {
                    out.success()?;
                    out.put_float(1.)
                } else {
                    answer(out, i32::from(code == MIC_MUTE))
                }
            }
            PARAMETERS | SET_PARAMETERS => {
                p.int()?;
                p.read_string(2048)?;
                p.finish()?;
                if code == SET_PARAMETERS {
                    return out.status(Security);
                }
                out.success()?;
                out.put_string(Some(""))
            }
            ACQUIRE | RELEASE => {
                let session = p.int()?;
                let pid = p.int()?;
                let uid = if code == ACQUIRE { p.int()? } else { -1 };
                p.finish()?;
                if session & 7 != 1
                    || session <= 0
                    || session >= self.next
                    || pid != -1 && pid != calling_pid()
                    || uid != -1 && uid != calling_uid() as i32
                {
                    return out.status(Security);
                }
                // No global audio effects can be pinned by this runtime.
                out.success()
            }
            LIST_PATCHES => {
                bounded(p, 0, 65536)?;
                p.finish()?;
                answer(out, 0)
            }
            _ => Err(UNKNOWN),
        }
    }
}
