//! Session-local DynamicsProcessing. Effect commands are bounded AIDL
//! byte vectors; neither the descriptor nor the command carries a native
//! pointer. Parameter processing and playback run on the same Binder loop.
use super::*;
use std::{collections::BTreeMap, os::fd::OwnedFd};

mod processor;
use processor::Processor;
const TYPE: [u32; 4] = [0x7261676f, 0x6d75, 0x7369, 0x6364];
const NODE: [u8; 6] = [0x28, 0xe2, 0xfd, 0x3a, 0xc3, 0x9e];
const IMPL: [u32; 4] = [0xa54dca28, 0x16a4, 0x4fe8, 0x8ef7];
const IMPLEMENTOR: [u8; 6] = [0xb3, 0x12, 0xd0, 0xfe, 0x44, 0x02];
const CHANNELS: i32 = 0x10;
const GAIN: i32 = 0x20;
const CONFIG: i32 = 0x30;
const PRE: i32 = 0x40;
const PRE_BAND: i32 = 0x45;
const MBC: i32 = 0x50;
const MBC_BAND: i32 = 0x55;
const POST: i32 = 0x60;
const POST_BAND: i32 = 0x65;
const LIMITER: i32 = 0x70;
const BANDS: i32 = 16;
const SET: i32 = 5;
const GET: i32 = 8;
const SHARED: usize = 8192;
const MAX_BYTES: i32 = 128;
type Params = BTreeMap<Vec<i32>, Vec<i32>>;

type Uuid = ([u32; 4], [u8; 6]);
const DEFAULT_EFFECT: Uuid = (
    [0xec7178ec, 0xe5e1, 0x4432, 0xa3f4],
    [0x46, 0x57, 0xe6, 0x79, 0x52, 0x10],
);
fn uuid(p: &Parcel) -> Result<Uuid> {
    let end = wire::parcelable(p)?;
    let words = [
        p.int()? as u32,
        p.int()? as u32,
        p.int()? as u32,
        p.int()? as u32,
    ];
    let actual = p.bytes(6)?.ok_or(BAD_VALUE)?;
    check(actual.len() == 6 && p.pos() == end)?;
    Ok((words, actual.as_slice().try_into().map_err(|_| BAD_VALUE)?))
}
fn write_uuid(p: &mut Parcel, words: &[u32; 4], node: &[u8; 6]) -> Result {
    wire::write(p, |p| {
        for v in words {
            p.put_int(*v as i32)?;
        }
        p.put_int(6)?;
        p.put_int(i32::from_le_bytes(
            node[..4].try_into().map_err(|_| BAD_VALUE)?,
        ))?;
        p.put_int(i32::from_le_bytes([node[4], node[5], 0, 0]))
    })
}
fn descriptor(p: &mut Parcel) -> Result {
    wire::write(p, |p| {
        write_uuid(p, &TYPE, &NODE)?;
        write_uuid(p, &IMPL, &IMPLEMENTOR)?;
        for v in [0x0002_0000, 0, 0, 0] {
            p.put_int(v)?;
        }
        p.put_name("Bndroid Dynamics")?;
        p.put_name("Bndroid")
    })
}

fn request(p: &Parcel) -> Result<i32> {
    let end = wire::parcelable(p)?;
    let desc = wire::parcelable(p)?;
    let kind = uuid(p)?;
    let implementation = uuid(p)?;
    let requested = (TYPE, NODE);
    let supported = (IMPL, IMPLEMENTOR);
    if !((kind == requested && (implementation == DEFAULT_EFFECT || implementation == supported))
        || (kind == DEFAULT_EFFECT && implementation == supported))
    {
        return Err(INVALID_OPERATION);
    }
    wire::skip(p, desc)?;
    check(p.object()?.remote())?;
    p.int()?; // priority
    check(matches!(p.int()?, 0 | MIXER))?;
    let session = bounded(p, 1, i32::MAX)?;
    let device = wire::parcelable(p)?;
    wire::skip(p, device)?;
    let attribution = wire::parcelable(p)?;
    wire::skip(p, attribution)?;
    p.expect(0)?; // no global probe
    p.expect(0)?; // no frame notifications
    check(p.pos() == end)?;
    p.finish()?;
    Ok(session)
}

impl Output {
    pub fn attributes(&self, p: &Parcel, out: &mut Parcel) -> Result {
        let stream = bounded(p, -1, 12)?;
        p.finish()?;
        let (usage, content) = match stream {
            0 | 6 => (2, 1),
            1 | 7 => (13, 4),
            2 => (6, 4),
            4 => (4, 4),
            5 => (5, 4),
            8 => (3, 4),
            10 => (11, 1),
            11 => (16, 1),
            _ => (1, 2),
        };
        out.success()?;
        wire::write(out, |p| {
            for word in [content, usage, -1, 0, 0] {
                p.put_int(word)?;
            }
            Ok(())
        })
    }
    pub fn create_effect(&mut self, p: &Parcel, out: &mut Parcel, next: &mut i32) -> Result {
        let session = match request(p) {
            Ok(n) => n,
            Err(status) => {
                eprintln!(
                    "APK_EFFECT_REJECTED offset={} size={} status={status}",
                    p.pos(),
                    p.size()
                );
                return Err(status);
            }
        };
        let track = self
            .streams
            .iter()
            .filter_map(|(_, t)| t.upgrade())
            .find(|t| t.borrow().session == session)
            .ok_or(PERMISSION_DENIED)?;
        let mut track = track.borrow_mut();
        self.active.retain(|(_, t)| t.strong_count() != 0);
        if self.active.len() >= 8 || track.effect.upgrade().is_some_and(|s| s.borrow().connected) {
            return Err(INVALID_OPERATION);
        }
        let id = *next | 2;
        *next = next.checked_add(8).ok_or(NO_MEMORY)?;
        let channels = track.ring.channels();
        let effect = Rc::new(RefCell::new(Effect {
            memory: kernel::image_file(SHARED)?,
            channels,
            enabled: false,
            connected: true,
            params: Params::new(),
            processor: Processor::default(),
        }));
        let handle = self.effects.holding(effect.clone())?;
        out.success()?;
        wire::write(out, |p| {
            p.put_int(id)?;
            p.put_bool(false)?;
            p.put_binder(Some(&handle))?;
            descriptor(p)?;
            p.put_bool(false)
        })?;
        track.effect = Rc::downgrade(&effect);
        self.active.push((handle.id(), Rc::downgrade(&effect)));
        println!("APK_EFFECT_CREATED session={session} channels={channels}");
        Ok(())
    }
    pub fn effect(&mut self, id: u64, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        let effect = self
            .active
            .iter()
            .find(|(k, _)| *k == id)
            .and_then(|(_, t)| t.upgrade())
            .ok_or(DEAD)?;
        let mut effect = effect.try_borrow_mut().map_err(|_| INVALID_OPERATION)?;
        if !effect.connected {
            return Err(DEAD);
        }
        if code == 3 {
            let status = effect.command(p, out);
            if let Err(e) = status {
                eprintln!(
                    "APK_EFFECT_COMMAND_REJECTED status={e} pos={} size={}",
                    p.pos(),
                    p.size()
                );
            }
            return status;
        }
        p.finish()?;
        match code {
            1 | 2 => {
                effect.enabled = code == 1;
                println!("APK_EFFECT_ENABLED enabled={}", u8::from(effect.enabled));
                answer(out, 0)
            }
            4 => {
                effect.enabled = false;
                effect.connected = false;
                out.success()
            }
            5 => wire::shared(out, &effect.memory, SHARED),
            _ => Err(UNKNOWN),
        }
    }
}

pub(super) struct Effect {
    memory: OwnedFd,
    channels: usize,
    enabled: bool,
    connected: bool,
    params: Params,
    processor: Processor,
}

impl Effect {
    pub fn process(&mut self, samples: &mut [f32]) {
        if self.enabled && self.connected {
            self.processor.apply(samples, self.channels);
        }
    }
    fn command(&mut self, p: &Parcel, out: &mut Parcel) -> Result {
        let cmd = p.int()?;
        check(matches!(cmd, SET | GET))?;
        let bytes = p.bytes(MAX_BYTES as usize)?.ok_or(BAD_VALUE)?;
        let capacity = bounded(p, 4, MAX_BYTES)?;
        bounded(p, 0, MAX_BYTES)?;
        p.finish()?;
        check(bytes.len() >= 16 && bytes.len() % 4 == 0)?;
        let words = bytes
            .chunks_exact(4)
            .map(|w| i32::from_le_bytes([w[0], w[1], w[2], w[3]]))
            .collect::<Vec<_>>();
        let [_, psize, vsize] = [words[0], words[1], words[2]];
        check(matches!(psize, 4 | 8 | 12) && (4..=44).contains(&vsize) && vsize % 4 == 0)?;
        let split = 3 + (psize / 4) as usize;
        check(split <= words.len())?;
        let key = &words[3..split];
        let count = match key {
            [CHANNELS] if cmd == GET => 1,
            [CONFIG] => 9,
            [k, ch] if (0..self.channels as i32).contains(ch) => match *k {
                GAIN => 1,
                PRE | MBC | POST => 3,
                LIMITER => 8,
                _ => return Err(BAD_VALUE),
            },
            [k, ch, band]
                if (0..self.channels as i32).contains(ch) && (0..BANDS).contains(band) =>
            {
                match *k {
                    PRE_BAND | POST_BAND => 3,
                    MBC_BAND => 11,
                    _ => return Err(BAD_VALUE),
                }
            }
            _ => return Err(BAD_VALUE),
        };
        check(vsize == count * 4)?;
        if cmd == SET {
            let values = &words[split..];
            check(values.len() == count as usize)?;
            if key == [CONFIG] {
                check(
                    matches!(values[0], 0 | 1)
                        && [3, 5, 7]
                            .into_iter()
                            .all(|i| (0..=BANDS).contains(&values[i])),
                )?;
            }
            // Integer flags, band counts and link groups are not floats.
            let floats = match key[0] {
                CONFIG => &values[1..2],
                PRE | MBC | POST => &values[..0],
                LIMITER => &values[3..],
                GAIN => values,
                _ => &values[1..],
            };
            check(floats.iter().all(|n| f32::from_bits(*n as u32).is_finite()))?;
            if key == [CONFIG] {
                self.params.clear();
            }
            self.params.insert(key.to_vec(), values.to_vec());
            self.processor.configure(&self.params);
            answer(out, 0)?;
            out.put_int(4)?;
            return out.put_int(0);
        }
        check(words.len() == split && capacity >= 12 + psize + vsize)?;
        let channels = [self.channels as i32];
        let values = if key == [CHANNELS] {
            &channels[..]
        } else {
            self.params.get(key).ok_or(BAD_VALUE)?.as_slice()
        };
        answer(out, 0)?;
        out.put_int(12 + psize + vsize)?;
        for word in [0, psize, vsize].iter().chain(key).chain(values) {
            out.put_int(*word)?;
        }
        Ok(())
    }
}
