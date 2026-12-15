//! Android 16 arm64 streaming audio_track_cblk_t and interleaved data.
//! The service creates the memory file and seals both ends before handing
//! out a writable fd. No size, address or span is taken from client memory.
use super::*;
use crate::kernel::shared::Mapping;
use std::sync::atomic::Ordering;
const HEADER: usize = 0xe8;
const SERVER: usize = 0;
const FUTEX: usize = 8;
const VOLUME: usize = 0x10;
const SAMPLE_RATE: usize = 0x14;
const SIZE: usize = 0xa8;
const THRESHOLD: usize = 0xac;
const FLAGS: usize = 0xb0;
const STATE: usize = 0xb4;
const FRONT: usize = 0xb8;
const REAR: usize = 0xbc;
const FLUSH: usize = 0xc0;
const INVALID: u32 = 4;

pub(super) struct Ring {
    memory: Mapping,
    mask: u32,
    front: u32,
    flush: u32,
    phase: u32,
    pub position: u32,
    spec: Spec,
}
fn gain(value: u16) -> f32 {
    let exponent = value >> 13;
    let mantissa = u32::from(value & 8191);
    let numerator = if exponent == 0 {
        mantissa << 1
    } else {
        8192 | mantissa
    };
    ((numerator << exponent) as f32 / 1048576.).min(1.)
}
impl Ring {
    pub fn new(req: &wire::Request) -> Result<Self> {
        let spec = req.spec;
        let len = HEADER + req.count * spec.channels * spec.kind.size();
        let ring = Self {
            memory: Mapping::new(len)?,
            mask: req.count as u32 - 1,
            front: 0,
            flush: 0,
            phase: 0,
            position: 0,
            spec,
        };
        ring.store(VOLUME, 0xe000e000);
        ring.store(SAMPLE_RATE, spec.rate as u32);
        ring.store(SIZE, req.count as u32);
        ring.store(THRESHOLD, req.count as u32);
        Ok(ring)
    }
    pub fn channels(&self) -> usize {
        self.spec.channels
    }
    pub fn reply(&self, out: &mut Parcel) -> Result {
        wire::shared(out, self.memory.fd(), self.memory.len())
    }
    fn load(&self, offset: usize) -> u32 {
        self.memory.word(offset).load(Ordering::Acquire)
    }
    fn store(&self, offset: usize, v: u32) {
        self.memory.word(offset).store(v, Ordering::Release)
    }
    fn wake(&self) {
        if self.memory.word(FUTEX).fetch_or(1, Ordering::Release) & 1 == 0 {
            self.memory.wake(FUTEX);
        }
    }
    pub fn state(&self, active: bool) {
        self.store(STATE, if active { 6 } else { 0 });
        self.wake();
    }
    pub fn flush(&mut self) {
        self.front = self.load(REAR);
        self.flush = self.load(FLUSH);
        self.phase = 0;
        self.store(FRONT, self.front);
        self.wake();
    }
    pub fn invalidate(&self) {
        self.memory.word(FLAGS).fetch_or(INVALID, Ordering::Release);
        self.wake();
    }
    fn read(&self, frame: u32, ch: usize) -> f32 {
        let sample =
            (frame & self.mask) as usize * self.spec.channels + ch.min(self.spec.channels - 1);
        let offset = HEADER + sample * self.spec.kind.size();
        match self.spec.kind {
            Sample::Unsigned => (self.memory.u8(offset) as f32 - 128.) * 256.,
            Sample::Short => self.memory.i16(offset) as f32,
            Sample::Float => {
                let x = f32::from_bits(self.memory.word(offset).load(Ordering::Relaxed));
                if x.is_finite() {
                    x.clamp(-1., 1.) * 32767.
                } else {
                    0.
                }
            }
        }
    }
    pub fn mix(&mut self, samples: &mut [f32; FRAMES * 2], draining: bool) -> Result<usize> {
        let flush = self.load(FLUSH);
        if flush != self.flush {
            // The low bits contain the write position at flush. Preserve
            // any later data submitted before we observed the new epoch.
            let mask = self.mask * 2 + 1;
            let rear = self.load(REAR);
            let distance = rear.wrapping_sub(flush) & mask;
            check(distance <= self.mask + 1)?;
            self.flush = flush;
            self.front = rear.wrapping_sub(distance);
            self.phase = 0;
            self.store(FRONT, self.front);
            self.wake();
        }
        let rear = self.load(REAR);
        let pending = rear.wrapping_sub(self.front);
        check(pending <= self.mask + 1)?;
        let rate = self.load(SAMPLE_RATE).clamp(8000, 96000);
        let vol = self.load(VOLUME);
        let gains = [gain(vol as u16), gain((vol >> 16) as u16)];
        let mut used = 0;
        let mut n = 0;
        for stereo in samples.chunks_exact_mut(2) {
            if used >= pending {
                break;
            }
            let next = self.phase + rate;
            // At stop there may be one final odd input frame when
            // downsampling. Consume it without looking past the writer.
            if !draining && used + next / RATE as u32 > pending {
                break;
            }
            let i = self.front.wrapping_add(used);
            let j = if used + 1 < pending {
                i.wrapping_add(1)
            } else {
                i
            };
            let fraction = self.phase as f32 / RATE as f32;
            for ch in 0..2 {
                let a = self.read(i, ch);
                let v = if self.phase == 0 {
                    a
                } else {
                    a + (self.read(j, ch) - a) * fraction
                };
                stereo[ch] += v * gains[ch];
            }
            self.phase = next % RATE as u32;
            used = (used + next / RATE as u32).min(pending);
            n += 1;
        }
        if used != 0 {
            self.front = self.front.wrapping_add(used);
            self.position = self.position.wrapping_add(used);
            self.store(SERVER, self.position);
            self.store(FRONT, self.front);
            self.wake();
        }
        Ok(n)
    }
}
