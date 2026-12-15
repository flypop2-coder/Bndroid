//! The Android service loop is the sole mixer. Device backpressure limits
//! work per dispatch. Endpoints retain only their own sealed stream buffer.
use super::*;
use crate::{
    endpoints::{Factory, Route},
    kernel,
};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};
mod dynamics;
mod ring;
mod wire;
use ring::Ring;
const TRANSIENT: i32 = -libc::EAGAIN;
pub(super) use wire::format;

#[derive(Clone, Copy, Debug)]
enum Sample {
    Unsigned,
    Short,
    Float,
}
impl Sample {
    fn size(self) -> usize {
        match self {
            Self::Unsigned => 1,
            Self::Short => 2,
            Self::Float => 4,
        }
    }
}
#[derive(Clone, Copy)]
struct Spec {
    rate: usize,
    channels: usize,
    kind: Sample,
}
struct Track {
    ring: Ring,
    session: i32,
    effect: Weak<RefCell<dynamics::Effect>>,
    playing: bool,
    draining: bool,
}
impl Track {
    fn request(&mut self, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        if code == 6 {
            let effect = p.int()?;
            p.finish()?;
            return answer(out, if effect == 0 { 0 } else { -libc::ENOSYS });
        }
        if !matches!(code, 1..=5 | 9 | 10) {
            return Err(UNKNOWN);
        }
        p.finish()?;
        match code {
            1 => return self.ring.reply(out),
            2 => {
                self.playing = true;
                self.draining = false;
                self.ring.state(true);
                println!("APK_TRACK_START");
                return answer(out, 0);
            }
            3 => {
                self.draining = self.playing;
                println!("APK_TRACK_STOP frames={}", self.ring.position);
            }
            4 => {
                self.ring.flush();
                self.draining = false;
                self.playing = false;
                self.ring.state(false);
            }
            5 => {
                self.playing = false;
                self.draining = false;
                self.ring.state(false);
            }
            9 => return wire::timestamp(out, self.ring.position),
            _ => (),
        }
        out.success()
    }
}

pub(in crate::system) struct Output {
    factory: Factory,
    effects: Factory,
    active: Vec<(u64, Weak<RefCell<dynamics::Effect>>)>,
    enabled: bool,
    streams: Vec<(u64, Weak<RefCell<Track>>)>,
}
impl Output {
    pub fn new(state: &State, api: Platform) -> Result<Self> {
        Ok(Self {
            factory: Factory::new(state, api, c"android.media.IAudioTrack", Route::AudioTrack)?,
            effects: Factory::new(state, api, c"android.media.IEffect", Route::AudioEffect)?,
            active: Vec::new(),
            enabled: matches!(kernel::playback(None), Ok(_) | Err(TRANSIENT)),
            streams: Vec::new(),
        })
    }
    pub fn enabled(&self) -> bool {
        self.enabled
    }
    pub fn create(&mut self, pkg: &str, p: &Parcel, out: &mut Parcel, next: &mut i32) -> Result {
        self.streams.retain(|(_, t)| t.strong_count() != 0);
        if self.streams.len() >= 8 {
            return Err(NO_MEMORY);
        }
        let mut req = match wire::Request::read(pkg, p) {
            Ok(r) => r,
            Err(e) => {
                eprintln!(
                    "APK_AUDIO_FORMAT_REJECTED offset={} size={} status={}",
                    p.pos(),
                    p.size(),
                    e
                );
                return out.status(IllegalArgument);
            }
        };
        if req.session == 0 {
            req.session = *next | 1;
            *next = next.checked_add(8).ok_or(NO_MEMORY)?;
        }
        let port = *next | 5;
        *next = next.checked_add(8).ok_or(NO_MEMORY)?;
        let track = Rc::new(RefCell::new(Track {
            ring: Ring::new(&req)?,
            session: req.session,
            effect: Weak::new(),
            playing: false,
            draining: false,
        }));
        let token = self.factory.holding(track.clone())?;
        req.reply(out, &token, port)?;
        self.streams.push((token.id(), Rc::downgrade(&track)));
        println!(
            "APK_TRACK_CREATED rate={} channels={} format={:?} frames={} session={}",
            req.spec.rate, req.spec.channels, req.spec.kind, req.count, req.session
        );
        Ok(())
    }
    pub fn track(&mut self, id: u64, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        let state = self
            .streams
            .iter()
            .find(|(token, _)| *token == id)
            .and_then(|(_, stream)| stream.upgrade())
            .ok_or(DEAD)?;
        let mut stream = state.try_borrow_mut().map_err(|_| INVALID_OPERATION)?;
        let result = stream.request(code, p, out);
        if result.is_err() {
            eprintln!("APK_TRACK_REJECTED code={code} status={result:?}");
        }
        result
    }
    pub fn has_playing_track(&self) -> bool {
        self.enabled
            && self
                .streams
                .iter()
                .any(|(_, t)| t.upgrade().is_some_and(|s| s.borrow().playing))
    }
    pub fn mix(&mut self, timeout: i32) -> i32 {
        if !self.enabled || self.streams.is_empty() {
            return timeout;
        }
        self.streams.retain(|(_, t)| t.strong_count() != 0);
        if !self.has_playing_track() {
            return timeout;
        }
        if let Err(e) = self.submit()
            && e != TRANSIENT
        {
            self.enabled = false;
            for (_, t) in &self.streams {
                if let Some(t) = t.upgrade() {
                    t.borrow().ring.invalidate();
                }
            }
            eprintln!("APK_AUDIO_STOPPED status={e}");
            return timeout;
        }
        if timeout < 0 { 5 } else { timeout.min(5) }
    }
    fn submit(&self) -> Result {
        let queued = kernel::playback(None)?;
        // Keep at most 60 ms in the device, pacing by completed periods
        // rather than by the wall clock or application callback count.
        // Bound the work even when the device consumes a period faster
        // than the mixer can render one.
        for _ in queued..LATENCY_MS / 10 {
            let mut mix = [0.; FRAMES * 2];
            let mut n = 0;
            for (_, t) in &self.streams {
                let Some(t) = t.upgrade() else {
                    continue;
                };
                let mut track = t.borrow_mut();
                if !track.playing {
                    continue;
                }
                let mut track_buffer = [0.; FRAMES * 2];
                let draining = track.draining;
                match track.ring.mix(&mut track_buffer, draining) {
                    Ok(0) if track.draining => {
                        track.playing = false;
                        track.draining = false;
                        track.ring.state(false);
                    }
                    Ok(count) => {
                        n = n.max(count);
                        let data = &mut track_buffer[..count * 2];
                        if let Some(effect) = track.effect.upgrade() {
                            effect.borrow_mut().process(data);
                        }
                        for (out, v) in mix.iter_mut().zip(data) {
                            *out += *v;
                        }
                    }
                    Err(_) => {
                        track.playing = false;
                        track.ring.invalidate();
                        eprintln!("APK_TRACK_INVALID");
                    }
                }
            }
            if n == 0 {
                break;
            }
            let pcm = mix.map(|s| s.round() as i16);
            kernel::playback(Some(&pcm))?;
        }
        Ok(())
    }
}
