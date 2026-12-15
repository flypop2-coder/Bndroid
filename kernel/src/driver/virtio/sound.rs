//! Output-only virtio-snd. The two active rings and all samples live in
//! kernel-owned coherent DMA storage. User addresses never reach a device.
//! Stream 0 carries interleaved 48 kHz stereo signed 16-bit little-endian PCM.
use super::mmio::MmioTransport;
use crate::arch::aarch64::{dma, timer};
use bndr_abi::android::audio;
use bndroid_kernel::{
    memory::PAGE_SIZE,
    virtio::{
        AVAILABLE_FLAG_NO_INTERRUPT, DESCRIPTOR_FLAG_NEXT, DESCRIPTOR_FLAG_WRITE, Descriptor,
        FEATURE_VERSION_1, MMIO_MAGIC, MMIO_VERSION_MODERN, STATUS_ACKNOWLEDGE,
        STATUS_DEVICE_NEEDS_RESET, STATUS_DRIVER, STATUS_DRIVER_OK, STATUS_FAILED,
        STATUS_FEATURES_OK, SplitQueueLayout, UsedElement,
    },
};
use core::{
    cell::UnsafeCell,
    hint::spin_loop,
    ptr::{read_volatile, write_volatile},
    sync::atomic::{AtomicUsize, Ordering},
};

pub const DEVICE_ID: u32 = 25;
const EPERM: i64 = 1;
const EIO: i64 = 5;
const EAGAIN: i64 = 11;
const ENODEV: i64 = 19;
const Q: u16 = 32;
const SLOTS: usize = Q as usize / 2;
const CONTROL: u32 = 0;
const PLAYBACK: u32 = 2;
const BAD: u32 = STATUS_DEVICE_NEEDS_RESET | STATUS_FAILED;
const PCM_INFO: u32 = 0x100;
const SET_PARAMS: u32 = 0x101;
const PREPARE: u32 = 0x102;
const START: u32 = 0x104;
const OK: u32 = 0x8000;
const FORMAT_S16: u8 = 5;
const RATE_48000: u8 = 7;
const RESPONSE: usize = PAGE_SIZE - 64;
const _: () = assert!(audio::BYTES + 4 <= RESPONSE);
const RINGS: usize = 4;
const PAGES: usize = RINGS + 1 + SLOTS;
#[repr(align(4096))]
struct Memory(UnsafeCell<[u8; PAGE_SIZE * PAGES]>);
// The boot CPU is the sole driver. Storage survives failed or timed out I/O.
unsafe impl Sync for Memory {}
static DMA: Memory = Memory(UnsafeCell::new([0; PAGE_SIZE * PAGES]));
static BASE: AtomicUsize = AtomicUsize::new(0);
struct Slot(UnsafeCell<Option<Output>>);
// Only accessed at boot or under the scheduler's IRQ-masked syscall boundary.
unsafe impl Sync for Slot {}
static SOUND: Slot = Slot(UnsafeCell::new(None));

fn page(index: usize) -> usize {
    debug_assert!(index < PAGES);
    DMA.0.get() as usize + PAGE_SIZE * index
}
fn wait(mut pending: impl FnMut() -> bool) -> Result<(), &'static str> {
    let start = timer::counter_value();
    let timeout = timer::frequency_hz() / 4;
    while pending() {
        if timer::counter_value().wrapping_sub(start) >= timeout {
            return Err("virtio-snd timeout");
        }
        spin_loop();
    }
    Ok(())
}

struct Queue {
    layout: SplitQueueLayout,
    index: u32,
    ring: usize,
    sent: u16,
    seen: u16,
    busy: u16,
}
impl Queue {
    fn setup(io: &mut MmioTransport, index: u32) -> Result<Self, &'static str> {
        io.select_queue(index);
        if io.queue_ready() || io.queue_size_max() < u32::from(Q) {
            return Err("virtio-snd queue unavailable");
        }
        let layout = SplitQueueLayout::new(Q, PAGE_SIZE).map_err(|_| "virtio-snd layout")?;
        let ring = page(index as usize);
        unsafe {
            write_volatile(
                (ring + layout.available_flags_offset()) as *mut u16,
                AVAILABLE_FLAG_NO_INTERRUPT.to_le(),
            );
        }
        dma::publish_to_device();
        io.configure_queue(
            Q,
            (ring + layout.descriptor_table) as u64,
            (ring + layout.available_ring) as u64,
            (ring + layout.used_ring) as u64,
        );
        if !io.queue_ready() {
            return Err("virtio-snd queue setup failed");
        }
        Ok(Self {
            layout,
            index,
            ring,
            sent: 0,
            seen: 0,
            busy: 0,
        })
    }
    fn buffer(&self, slot: usize) -> usize {
        page(RINGS + if self.index == CONTROL { 0 } else { 1 + slot })
    }
    fn submit(
        &mut self,
        io: &mut MmioTransport,
        slot: usize,
        request: usize,
        response: usize,
    ) -> Result<(), &'static str> {
        if slot >= SLOTS || self.busy & (1 << slot) != 0 || request > RESPONSE || response > 64 {
            return Err("virtio-snd invalid submission");
        }
        let head = (slot * 2) as u16;
        let base = self.buffer(slot);
        let d = self
            .layout
            .descriptor_offset(head)
            .ok_or("virtio-snd descriptor")?;
        let a = self
            .layout
            .available_element_offset(self.sent % Q)
            .ok_or("virtio-snd available")?;
        self.busy |= 1 << slot;
        self.sent = self.sent.wrapping_add(1);
        // Each slot has a separate read-only request and writable response.
        // Neither may be reused until its matching used element is consumed.
        unsafe {
            write_volatile((base + RESPONSE) as *mut u32, 0);
            let desc = (self.ring + d) as *mut Descriptor;
            write_volatile(
                desc,
                Descriptor {
                    address: (base as u64).to_le(),
                    length: (request as u32).to_le(),
                    flags: DESCRIPTOR_FLAG_NEXT.to_le(),
                    next: (head + 1).to_le(),
                },
            );
            write_volatile(
                desc.add(1),
                Descriptor {
                    address: ((base + RESPONSE) as u64).to_le(),
                    length: (response as u32).to_le(),
                    flags: DESCRIPTOR_FLAG_WRITE.to_le(),
                    next: 0,
                },
            );
            write_volatile((self.ring + a) as *mut u16, head.to_le());
            dma::publish_to_device();
            write_volatile(
                (self.ring + self.layout.available_index_offset()) as *mut u16,
                self.sent.to_le(),
            );
        }
        dma::publish_to_device();
        io.notify_queue(self.index);
        Ok(())
    }
    fn pending(&self) -> u16 {
        let idx =
            unsafe { read_volatile((self.ring + self.layout.used_index_offset()) as *const u16) };
        u16::from_le(idx).wrapping_sub(self.seen)
    }
    fn reap(&mut self, io: &mut MmioTransport, response: u32) -> Result<(), &'static str> {
        let pending = self.pending();
        if u32::from(pending) > self.busy.count_ones() || io.status() & BAD != 0 {
            return Err("virtio-snd unexpected completion");
        }
        dma::acquire_from_device();
        for _ in 0..pending {
            let offset = self
                .layout
                .used_element_offset(self.seen % Q)
                .ok_or("virtio-snd completion")?;
            let used = unsafe { read_volatile((self.ring + offset) as *const UsedElement) };
            let id = u32::from_le(used.id) as usize;
            let slot = id / 2;
            if !id.is_multiple_of(2)
                || slot >= SLOTS
                || self.busy & (1 << slot) == 0
                || u32::from_le(used.length) != response
            {
                return Err("virtio-snd invalid descriptor");
            }
            let status = unsafe { read_volatile((self.buffer(slot) + RESPONSE) as *const u32) };
            if u32::from_le(status) != OK {
                return Err("virtio-snd command failed");
            }
            self.seen = self.seen.wrapping_add(1);
            self.busy &= !(1 << slot);
        }
        let bits = io.interrupt_status() & 3;
        if bits != 0 {
            io.acknowledge_interrupt(bits);
        }
        Ok(())
    }
}

struct Output {
    io: MmioTransport,
    control: Queue,
    tx: Queue,
    submitted: u64,
}
impl Output {
    fn control(&mut self, command: u32, words: &[u32], response: u32) -> Result<(), &'static str> {
        let base = self.control.buffer(0);
        if self.control.busy != 0 || words.len() > 5 {
            return Err("virtio-snd control busy");
        }
        for (i, word) in core::iter::once(command)
            .chain(words.iter().copied())
            .enumerate()
        {
            unsafe { write_volatile((base + 4 * i) as *mut u32, word.to_le()) }
        }
        self.control
            .submit(&mut self.io, 0, 4 * (1 + words.len()), response as usize)?;
        wait(|| self.control.pending() == 0)?;
        self.control.reap(&mut self.io, response)
    }
    fn new(mut io: MmioTransport) -> Result<Self, &'static str> {
        let h = io.header();
        if h.device_id != DEVICE_ID || h.version != MMIO_VERSION_MODERN || h.magic != MMIO_MAGIC {
            return Err("virtio-snd unexpected header");
        }
        io.write_status(0);
        wait(|| io.status() != 0)?;
        io.add_status(STATUS_ACKNOWLEDGE);
        io.add_status(STATUS_DRIVER);
        if io.device_features() & FEATURE_VERSION_1 == 0 {
            return Err("virtio-snd requires version 1");
        }
        io.set_driver_features(FEATURE_VERSION_1);
        if io.add_status(STATUS_FEATURES_OK) & (BAD | STATUS_FEATURES_OK) != STATUS_FEATURES_OK {
            return Err("virtio-snd features rejected");
        }
        let control = Queue::setup(&mut io, CONTROL)?;
        // No capture or event descriptor is ever exposed to the host.
        Queue::setup(&mut io, 1)?;
        let tx = Queue::setup(&mut io, PLAYBACK)?;
        Queue::setup(&mut io, 3)?;
        if io.add_status(STATUS_DRIVER_OK) & (BAD | STATUS_DRIVER_OK) != STATUS_DRIVER_OK {
            return Err("virtio-snd startup failed");
        }
        let mut dev = Self {
            io,
            control,
            tx,
            submitted: 0,
        };
        dev.control(PCM_INFO, &[0, 1, 32], 36)?;
        let info = dev.control.buffer(0) + RESPONSE + 4;
        let read = |offset: usize| unsafe { read_volatile((info + offset) as *const u8) };
        if read(24) != 0
            || read(25) > 2
            || read(26) < 2
            || read(8) & (1 << FORMAT_S16) == 0
            || read(16) & (1 << RATE_48000) == 0
        {
            return Err("virtio-snd requires stereo pcm16 at 48 kHz");
        }
        let params = u32::from_le_bytes([2, FORMAT_S16, RATE_48000, 0]);
        dev.control(
            SET_PARAMS,
            &[
                0,
                (audio::BYTES * SLOTS) as u32,
                audio::BYTES as u32,
                0,
                params,
            ],
            4,
        )?;
        dev.control(PREPARE, &[0], 4)?;
        dev.control(START, &[0], 4)?;
        Ok(dev)
    }
    fn queue(&mut self, address: u64) -> Result<u64, i64> {
        self.tx.reap(&mut self.io, 8).map_err(|_| EIO)?;
        if address == 0 {
            return Ok(u64::from(self.tx.busy.count_ones()));
        }
        let slot = self.tx.busy.trailing_ones() as usize;
        if slot >= SLOTS {
            return Err(EAGAIN);
        }
        let base = self.tx.buffer(slot);
        // The descriptor is free. It stays private until copy_in validates
        // the complete user range and submit publishes the available index.
        let bytes = unsafe {
            write_volatile(base as *mut u32, 0);
            core::slice::from_raw_parts_mut((base + 4) as *mut u8, audio::BYTES)
        };
        crate::linux_runtime::copy_in(address, bytes)?;
        self.tx
            .submit(&mut self.io, slot, audio::BYTES + 4, 8)
            .map_err(|_| EIO)?;
        self.submitted += 1;
        if self.submitted == 1 || self.submitted.is_multiple_of(500) {
            crate::kprintln!(
                "APK_AUDIO_TX periods={} frames={} outstanding={}",
                self.submitted,
                self.submitted * audio::FRAMES as u64,
                self.tx.busy.count_ones()
            );
        }
        Ok(u64::from(self.tx.busy.count_ones()))
    }
}

/// # Safety
/// Called once for an unclaimed coherent virtio-mmio range on the boot CPU.
pub unsafe fn attach(base: usize, size: usize, coherent: bool) -> Result<(), &'static str> {
    if !coherent
        || base == 0
        || BASE
            .compare_exchange(0, base, Ordering::AcqRel, Ordering::Relaxed)
            .is_err()
    {
        return Err("invalid or duplicate virtio-snd");
    }
    let io = unsafe { MmioTransport::new(base, size) }.map_err(|e| e.as_str())?;
    let device = Output::new(io)?;
    unsafe {
        *SOUND.0.get() = Some(device);
    }
    crate::kprintln!(
        "APK_AUDIO_READY rate=48000 channels=2 period={} capture=0",
        audio::FRAMES
    );
    Ok(())
}

#[cfg(feature = "apk-tcp")]
pub fn transport_base() -> Option<usize> {
    let address = BASE.load(Ordering::Acquire);
    (address != 0).then_some(address)
}

pub fn request(address: u64) -> Result<u64, i64> {
    let profile = crate::process::linux_security_profile(None).ok_or(EPERM)?;
    if !bndroid_kernel::linux_apk::is_manager((
        profile,
        crate::process::linux_current_credentials(),
    )) {
        return Err(EPERM);
    }
    #[cfg(feature = "apk-pair")]
    // Never advance the background mixer on a query it cannot submit.
    if !crate::linux_display::foreground(profile / 5) {
        return Err(EAGAIN);
    }
    assert!(crate::arch::aarch64::irq_is_masked());
    // SAFETY: the boot CPU owns device state; no audio IRQ or nested
    // syscall can re-enter the driver while a mutable reference is live.
    let device = unsafe { &mut *SOUND.0.get() };
    let result = device.as_mut().ok_or(ENODEV)?.queue(address);
    if result == Err(EIO) {
        *device = None;
        crate::kprintln!("APK_AUDIO_ERROR reason=transport");
    }
    result
}
