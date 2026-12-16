//! Single-window display broker. Frame sequence and input focus are local
//! to one admitted app. Peer access is limited to the kernel's task ops.
use super::{
    device::{Device, KEYBOARD, POINTER},
    input::{HEIGHT, Key, Keyboard, Pointer, WIDTH},
};
use bndr_binder::*;
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use super::focus::{Focus, placement_valid};
// A desktop session can stay open while the user reads or edits.
// Short capture and startup deadlines remain independent.
pub const WINDOW_SECONDS: u32 = 6 * 60 * 60;

pub struct Surface {
    device: Device,
    opening: super::opening::Opening,
    api: Platform,
    focus: Focus,
    pid: i32,
    pub uid: u32,
    attached: bool,
    closed: bool,
    sequence: i32,
    pointer: Pointer,
    keyboard: Keyboard,
    drawn_keys: u32,
}

impl Surface {
    fn open(api: Platform) -> Result<Self> {
        let device = Device::new()?;
        let state = match device.task(0) {
            Ok(n) => Some(n),
            Err(n) if n == -libc::ENOTTY => None,
            Err(e) => return Err(e),
        };
        let foreground = state.is_none_or(|n| n & 2 != 0);
        let uid = 10000 + (state.unwrap_or(0) & 1) as u32;
        Ok(Self {
            device,
            opening: Default::default(),
            api,
            uid,
            pid: 0,
            attached: false,
            closed: false,
            sequence: 0,
            focus: Focus {
                paired: state.is_some(),
                foreground,
                initial_park: !foreground,
                ..Focus::default()
            },
            pointer: Pointer::default(),
            keyboard: Keyboard::default(),
            drawn_keys: 0,
        })
    }
    fn request(&mut self, code: u32, input: &Parcel, out: &mut Parcel) -> Result {
        if self.pid <= 0
            || calling_pid() != self.pid
            || calling_uid() != self.uid
            || self.api.profile() != Some(2)
        {
            return out.status(Security);
        }
        let seq = if matches!(code, 2 | 4) {
            input.int()?
        } else {
            0
        };
        let (placement, preferences) = if self.focus.paired && code == 2 {
            let pair = (input.int()?, input.int()?);
            if !placement_valid(pair.0) || !(0..=4095).contains(&pair.1) {
                return Err(BAD_VALUE);
            }
            pair
        } else {
            (0, 0)
        };
        input.finish()?;
        match code {
            1 => {
                if self.attached {
                    return out.status(IllegalState);
                }
                out.success()?;
                out.put_int(WIDTH)?;
                out.put_int(HEIGHT)?;
                out.put_fd(&self.device.0)?;
                self.attached = true;
                Ok(())
            }
            _ if !self.attached || self.closed => out.status(IllegalState),
            2 => self.present(seq, placement, preferences, out),
            3 => self.events(out),
            4 => {
                if seq != self.sequence {
                    return out.status(IllegalArgument);
                }
                self.opening.cancel();
                self.closed = true;
                out.success()
            }
            5..=7 if self.focus.paired => {
                let changed = self.device.task(match code {
                    5 => 1,
                    6 => 4,
                    _ => 5,
                })?;
                if code == 5 && changed != 0 {
                    self.focus.foreground = false;
                    self.keyboard.clear_held()
                }
                out.success()?;
                if code == 5 {
                    out.put_int(changed)?
                }
                Ok(())
            }
            // The single-window client stages its current launcher, then
            // the same bounded preview format used by overview. Never share
            // this path between task owners, including during handoff.
            11..=13
                if !self.focus.paired
                    && self.focus.foreground
                    && !self.focus.stopping
                    && self.sequence > 0 =>
            {
                let accepted = if code == 11 {
                    self.opening.prepare(&self.device)
                } else {
                    self.opening.begin(&self.device, code == 12)
                };
                out.success()?;
                out.put_int(i32::from(accepted))
            }
            // 8 preview + icon, 9 protected icon only, 10 peer icon only.
            8..=10 if self.focus.paired => {
                let Ok(value) = self.device.task(code as i32 - 2) else {
                    return out.status(IllegalState);
                };
                out.success()?;
                out.put_int(value)
            }
            _ => Err(UNKNOWN),
        }
    }
    fn present(&mut self, seq: i32, placement: i32, preferences: i32, out: &mut Parcel) -> Result {
        if self.sequence.checked_add(1) != Some(seq) {
            return out.status(IllegalArgument);
        }
        if self.focus.paired
            && self.focus.foreground
            && self.focus.preferences != preferences | 4096
        {
            self.device.acknowledge(preferences | 4096)?;
            self.focus.preferences = preferences | 4096;
        }
        self.opening.cancel();
        self.device.present(placement)?;
        self.sequence = seq;
        if seq <= 3 || self.pointer.touches != 0 || self.keyboard.count != self.drawn_keys {
            println!("APK_FRAME seq={seq} touches={}", self.pointer.touches);
        }
        if self.keyboard.count != self.drawn_keys {
            self.drawn_keys = self.keyboard.count;
            println!("APK_KEY_FRAME seq={seq} events={}", self.drawn_keys)
        }
        out.success()?;
        out.put_int(seq)
    }
    fn events(&mut self, out: &mut Parcel) -> Result {
        let change = if self.focus.paired {
            self.focus.change(self.device.task(0)?, self.sequence > 0)
        } else {
            None
        };
        out.success()?;
        if self.focus.stopping {
            return out.put_int(-2);
        }
        if let Some(action) = change {
            out.put_int(action)?;
            if action == -3 {
                self.focus.preferences = self.device.task(9)?;
                out.put_int(self.focus.preferences)?;
            }
            return Ok(());
        }
        if !self.focus.foreground {
            return out.put_int(-1);
        }
        if let Some((action, x, y)) = self.pointer.sample(|| self.device.next(POINTER))? {
            self.opening.cancel();
            // Interactive pointer locations can reveal typed characters.
            #[cfg(feature = "capture-pointers")]
            if action != 2 {
                println!("APK_POINTER action={action} x={x} y={y}")
            }
            out.put_int(action)?;
            out.put_int(x)?;
            return out.put_int(y);
        }
        for _ in 0..32 {
            let Some(event) = self.device.next(KEYBOARD)? else {
                break;
            };
            match self.keyboard.update(event) {
                Some(Key::Close) => {
                    self.opening.cancel();
                    if self.focus.paired {
                        self.device.acknowledge(3)?
                    }
                    self.focus.stopping = true;
                    return out.put_int(-2);
                }
                Some(Key::Press(code, meta, value)) => {
                    self.opening.cancel();
                    out.put_int(3)?;
                    out.put_int(code)?;
                    out.put_int(meta)?;
                    return out.put_int(value);
                }
                None => (),
            }
        }
        out.put_int(-1)
    }
}

pub struct Broker {
    state: Rc<RefCell<Surface>>,
    service: Handle,
    poll: i32,
}
impl Broker {
    pub fn start(api: Platform) -> Result<Self> {
        api.single_thread()?;
        let state = Rc::new(RefCell::new(Surface::open(api)?));
        let handler = Rc::downgrade(&state);
        let service = Class::define(PREVIEW_DESCRIPTOR)?.endpoint(move |_, code, input, out| {
            handler
                .upgrade()
                .ok_or(DEAD)?
                .try_borrow_mut()
                .map_err(|_| INVALID_OPERATION)?
                .request(code, input, out)
        })?;
        api.require_sid(&service);
        let poll = api.start_poll()?;
        api.register(&service, PREVIEW_SERVICE)?;
        Ok(Self {
            state,
            service,
            poll,
        })
    }
    pub fn uid(&self) -> u32 {
        self.state.borrow().uid
    }
    pub fn run(self, app: i32, interactive: bool) -> Result {
        self.state.borrow_mut().pid = app;
        let api = self.state.borrow().api;
        let start = Instant::now();
        let mut closing = None;
        loop {
            {
                let s = self.state.borrow();
                if s.closed || (!s.attached && properties::get(READY) == b"finished") {
                    break;
                }
            }
            let timeout = self.state.borrow().opening.timeout();
            api.dispatch(self.poll, timeout)?;
            let mut s = self.state.borrow_mut();
            s.opening.draw();
            let limit = match (s.sequence, interactive) {
                (0, _) => 480,
                (_, true) => u64::from(WINDOW_SECONDS),
                _ => 600,
            };
            if start.elapsed().as_secs() >= limit {
                s.focus.stopping = true
            }
            // F12 is delivered to the main looper. Interpreted applications
            // can spend tens of seconds in service shutdown, onStop and
            // onDestroy under GC pressure. Keep servicing Binder throughout.
            let drain = if interactive { 90 } else { 15 };
            if s.focus.stopping
                && closing.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(drain)
            {
                return Err(-libc::ETIMEDOUT);
            }
        }
        let s = self.state.borrow();
        if s.sequence != 0 && (!s.attached || !s.closed) {
            return Err(FAILED);
        }
        if s.keyboard.count > 0 {
            println!("APK_KEYBOARD events={} display=0", s.keyboard.count)
        }
        if s.sequence == 0 {
            println!(
                "APK_BEFORE_FRAME pid={} app_pid={app} attached={}",
                pid(),
                u8::from(s.attached)
            )
        } else {
            println!(
                "APK_SCREEN_CLOSED pid={} app_pid={app} frames={} touches={}",
                pid(),
                s.sequence,
                s.pointer.touches
            )
        }
        drop(self.service);
        if s.focus.paired {
            s.device.acknowledge(2)?
        }
        Ok(())
    }
}
