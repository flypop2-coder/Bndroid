//! Native Choreographer receives display events as individual BitTube
//! packets. A weak entry is sufficient: the exported Binder object owns
//! the connection and its descriptors for exactly its client's lifetime.
use super::{PERIOD, Peer, now, scheduling_policy};
use crate::kernel;
use bndr_binder::{
    Class, IllegalArgument, IllegalState, NO_MEMORY, PERMISSION_DENIED, Parcel, Platform, Result,
    UNKNOWN,
};
use std::{
    cell::RefCell,
    io::ErrorKind,
    os::{fd::OwnedFd, unix::net::UnixDatagram},
    rc::{Rc, Weak},
};

const STEAL_RECEIVE_CHANNEL: u32 = 1;
const SET_RATE: u32 = 2;
const REQUEST_NEXT: u32 = 3;
const LATEST: u32 = 4;
const SCHEDULING: u32 = 5;
const MAX_CONNECTIONS: usize = 16;

// DisplayEventReceiver::Event is a fixed-size native union. The header is
// 24 bytes, followed by count, padding and VsyncEventData. Exactly one of
// seven frame timelines is valid. All unused bytes remain zero.
struct Tick(i64);
impl Tick {
    fn id(&self) -> i64 {
        self.0 / PERIOD
    }
    fn timeline(&self) -> [i64; 3] {
        [self.id(), self.0 + PERIOD - 1_000_000, self.0 + PERIOD]
    }
    fn packet(&self) -> [u8; 224] {
        let mut event = [0u8; 224];
        event[0..4].copy_from_slice(&u32::from_be_bytes(*b"vsyn").to_le_bytes());
        event[16..24].copy_from_slice(&self.0.to_le_bytes());
        event[24..28].copy_from_slice(&(self.id() as u32).to_le_bytes());
        event[32..40].copy_from_slice(&PERIOD.to_le_bytes());
        event[44..48].copy_from_slice(&1u32.to_le_bytes());
        for (bytes, value) in event[56..80].chunks_exact_mut(8).zip(self.timeline()) {
            bytes.copy_from_slice(&value.to_le_bytes());
        }
        event
    }
    fn write(&self, out: &mut Parcel) -> Result {
        out.put_int(1)?;
        out.put_long(PERIOD)?;
        out.put_int(0)?;
        out.put_int(1)?;
        for n in self.timeline() {
            out.put_long(n)?;
        }
        Ok(())
    }
}

struct Channel {
    receive: Option<OwnedFd>,
    send: UnixDatagram,
    rate: u32,
    deadline: Option<i64>,
}
impl Channel {
    fn transact(&mut self, code: u32, input: &Parcel, out: &mut Parcel) -> Result {
        match code {
            STEAL_RECEIVE_CHANNEL => {
                input.finish()?;
                let Some(rx) = self.receive.as_ref() else {
                    return out.status(IllegalState);
                };
                out.success()?;
                out.put_int(1)?;
                out.put_native_fd(rx)?;
                out.put_native_fd(&self.send)?;
                self.receive.take();
                println!("APK_DISPLAY_CHANNEL period_ns={PERIOD}");
                Ok(())
            }
            SET_RATE => {
                let rate = input.int()?;
                input.finish()?;
                if rate < 0 {
                    return out.status(IllegalArgument);
                }
                self.rate = rate as u32;
                self.deadline = (rate != 0).then_some((now()? / PERIOD + 1) * PERIOD);
                out.success()
            }
            REQUEST_NEXT => {
                input.finish()?;
                if self.deadline.is_none() {
                    self.deadline = Some((now()? / PERIOD + 1) * PERIOD);
                }
                Ok(())
            }
            LATEST => {
                input.finish()?;
                out.success()?;
                Tick(now()? / PERIOD * PERIOD).write(out)
            }
            SCHEDULING => {
                input.finish()?;
                out.success()?;
                scheduling_policy(out)
            }
            _ => Err(UNKNOWN),
        }
    }

    fn dispatch(&mut self, current: i64) -> Option<i32> {
        let deadline = self.deadline?;
        if current >= deadline {
            let tick = Tick(current / PERIOD * PERIOD);
            // Never replay stale frames after a delayed poll or a full queue.
            match self.send.send(&tick.packet()) {
                Ok(224) if self.rate == 0 => self.deadline = None,
                Ok(224) => {
                    self.deadline = Some(tick.0.saturating_add(i64::from(self.rate) * PERIOD))
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                    self.deadline = Some(tick.0 + PERIOD);
                }
                _ => self.deadline = None,
            }
        }
        let ns = self.deadline?.saturating_sub(current).max(0) as u64;
        Some(ns.div_ceil(1_000_000).min(i32::MAX as u64) as i32)
    }
}

pub struct Vsync {
    class: Class,
    channels: Vec<Weak<RefCell<Channel>>>,
}
impl Vsync {
    pub fn new() -> Result<Self> {
        Ok(Self {
            class: Class::define(c"android.gui.IDisplayEventConnection")?,
            channels: Vec::new(),
        })
    }
    pub(super) fn open(&mut self, api: Platform, peer: Peer, out: &mut Parcel) -> Result {
        self.channels.retain(|c| c.strong_count() != 0);
        if self.channels.len() >= MAX_CONNECTIONS {
            return Err(NO_MEMORY);
        }
        let [rx, tx] = kernel::display_channel()?;
        let channel = Rc::new(RefCell::new(Channel {
            receive: Some(rx),
            send: UnixDatagram::from(tx),
            rate: 0,
            deadline: None,
        }));
        let weak = Rc::downgrade(&channel);
        let endpoint = self.class.endpoint(move |_, code, input, out| {
            let (pid, uid, profile) = api.caller()?;
            if uid != peer.uid
                || profile != peer.profile
                || !(pid == peer.pid || pid == 0 && code == REQUEST_NEXT)
            {
                return Err(PERMISSION_DENIED);
            }
            channel
                .try_borrow_mut()
                .map_err(|_| bndr_binder::INVALID_OPERATION)?
                .transact(code, input, out)
        })?;
        api.require_sid(&endpoint);
        out.put_binder(Some(&endpoint))?;
        self.channels.push(weak);
        Ok(())
    }

    pub fn poll(&mut self, mut timeout: i32) -> i32 {
        if self.channels.is_empty() {
            return timeout;
        }
        let Ok(current) = now() else { return timeout };
        self.channels.retain(|weak| {
            let Some(channel) = weak.upgrade() else {
                return false;
            };
            if let Some(ms) = channel.borrow_mut().dispatch(current)
                && (timeout < 0 || ms < timeout)
            {
                timeout = ms;
            }
            true
        });
        timeout
    }
}
