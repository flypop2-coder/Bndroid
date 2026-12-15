//! Coherent virtio-rng. Keep a single writable descriptor in flight and
//! consume only the number of bytes returned by the device.
use super::mmio::MmioTransport;
use crate::arch::aarch64::{dma, timer};
use bndroid_kernel::{
    memory::PAGE_SIZE,
    virtio::{
        AVAILABLE_FLAG_NO_INTERRUPT, DESCRIPTOR_FLAG_WRITE, Descriptor, FEATURE_VERSION_1,
        MMIO_MAGIC, MMIO_VERSION_MODERN, STATUS_ACKNOWLEDGE, STATUS_DEVICE_NEEDS_RESET,
        STATUS_DRIVER, STATUS_DRIVER_OK, STATUS_FAILED, STATUS_FEATURES_OK, SplitQueueLayout,
        UsedElement,
    },
};
use core::{
    cell::UnsafeCell,
    hint::spin_loop,
    ptr::{read_volatile, write_volatile},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

pub const DEVICE_ID: u32 = 4;
const SIZE: u16 = 8;
const BAD: u32 = STATUS_DEVICE_NEEDS_RESET | STATUS_FAILED;

#[repr(align(4096))]
struct Memory(UnsafeCell<[u8; 2 * PAGE_SIZE]>);
// The only CPU owner is Device. The DMA area is identity mapped and never
// freed, including on a timeout while the device may still be writing.
unsafe impl Sync for Memory {}
static DMA: Memory = Memory(UnsafeCell::new([0; 2 * PAGE_SIZE]));
struct Slot(UnsafeCell<Option<Device>>);
// Single writer at boot. After publication, BUSY protects all accesses.
unsafe impl Sync for Slot {}
static SLOT: Slot = Slot(UnsafeCell::new(None));
static BUSY: AtomicBool = AtomicBool::new(false);
static BASE: AtomicUsize = AtomicUsize::new(0);
static CONSUMED: AtomicUsize = AtomicUsize::new(0);

struct Device {
    io: MmioTransport,
    layout: SplitQueueLayout,
    seq: u16,
    next: usize,
    end: usize,
}

fn wait(mut pending: impl FnMut() -> bool) -> Result<(), &'static str> {
    let start = timer::counter_value();
    let timeout = timer::frequency_hz() / 4;
    while pending() {
        if timer::counter_value().wrapping_sub(start) >= timeout {
            return Err("virtio-rng timeout");
        }
        spin_loop();
    }
    Ok(())
}

fn ring() -> usize {
    DMA.0.get() as usize
}

impl Device {
    fn start(mut io: MmioTransport) -> Result<Self, &'static str> {
        let header = io.header();
        if header.device_id != DEVICE_ID
            || header.version != MMIO_VERSION_MODERN
            || header.magic != MMIO_MAGIC
        {
            return Err("unexpected virtio-rng header");
        }
        io.write_status(0);
        wait(|| io.status() != 0)?;
        io.add_status(STATUS_ACKNOWLEDGE);
        io.add_status(STATUS_DRIVER);
        if io.device_features() & FEATURE_VERSION_1 == 0 {
            return Err("virtio-rng requires modern transport");
        }
        io.set_driver_features(FEATURE_VERSION_1);
        if io.add_status(STATUS_FEATURES_OK) & (BAD | STATUS_FEATURES_OK) != STATUS_FEATURES_OK {
            return Err("virtio-rng features rejected");
        }
        io.select_queue(0);
        if io.queue_ready() || io.queue_size_max() < u32::from(SIZE) {
            return Err("virtio-rng queue unavailable");
        }
        let layout = SplitQueueLayout::new(SIZE, PAGE_SIZE).map_err(|_| "virtio-rng layout")?;
        let base = ring();
        let desc = layout.descriptor_offset(0).ok_or("virtio-rng descriptor")?;
        // SAFETY: static, zeroed DMA pages. The queue has not been enabled.
        unsafe {
            write_volatile(
                (base + desc) as *mut Descriptor,
                Descriptor {
                    address: ((base + PAGE_SIZE) as u64).to_le(),
                    length: (PAGE_SIZE as u32).to_le(),
                    flags: DESCRIPTOR_FLAG_WRITE.to_le(),
                    next: 0,
                },
            );
            write_volatile(
                (base + layout.available_flags_offset()) as *mut u16,
                AVAILABLE_FLAG_NO_INTERRUPT.to_le(),
            );
        }
        dma::publish_to_device();
        io.configure_queue(
            SIZE,
            (base + layout.descriptor_table) as u64,
            (base + layout.available_ring) as u64,
            (base + layout.used_ring) as u64,
        );
        if !io.queue_ready()
            || io.add_status(STATUS_DRIVER_OK) & (BAD | STATUS_DRIVER_OK) != STATUS_DRIVER_OK
        {
            return Err("virtio-rng initialization failed");
        }
        let mut dev = Self {
            io,
            layout,
            seq: 0,
            next: 0,
            end: 0,
        };
        dev.refill()?;
        Ok(dev)
    }

    fn refill(&mut self) -> Result<(), &'static str> {
        let base = ring();
        let slot = self.seq % SIZE;
        let head = self
            .layout
            .available_element_offset(slot)
            .ok_or("virtio-rng head")?;
        let used = self
            .layout
            .used_element_offset(slot)
            .ok_or("virtio-rng completion")?;
        let tail = (base + self.layout.used_index_offset()) as *const u16;
        let next = self.seq.wrapping_add(1);
        // SAFETY: only descriptor zero is submitted and the preceding request
        // has completed. The layout bounds and aligns both rings in page one.
        unsafe {
            write_volatile((base + head) as *mut u16, 0);
            dma::publish_to_device();
            write_volatile(
                (base + self.layout.available_index_offset()) as *mut u16,
                next.to_le(),
            );
        }
        dma::publish_to_device();
        self.io.notify_queue(0);
        wait(|| u16::from_le(unsafe { read_volatile(tail) }) == self.seq)?;
        if u16::from_le(unsafe { read_volatile(tail) }) != next || self.io.status() & BAD != 0 {
            return Err("virtio-rng bad completion");
        }
        dma::acquire_from_device();
        let element = unsafe { read_volatile((base + used) as *const UsedElement) };
        let bytes = u32::from_le(element.length) as usize;
        if element.id != 0 || !(1..=PAGE_SIZE).contains(&bytes) {
            return Err("virtio-rng invalid buffer");
        }
        let bits = self.io.interrupt_status() & 3;
        if bits != 0 {
            self.io.acknowledge_interrupt(bits);
        }
        self.seq = next;
        self.next = 0;
        self.end = bytes;
        Ok(())
    }

    fn fill(&mut self, output: &mut [u8]) -> Result<(), &'static str> {
        for byte in output {
            if self.next == self.end {
                self.refill()?;
            }
            let src = (ring() + PAGE_SIZE + self.next) as *mut u8;
            // SAFETY: a validated completion returned this byte to the CPU.
            unsafe {
                *byte = read_volatile(src);
                write_volatile(src, 0);
            }
            self.next += 1;
        }
        Ok(())
    }
}

/// # Safety
/// Called once during single-threaded boot with exclusive ownership of a
/// permanently mapped, coherent virtio-mmio region.
pub unsafe fn attach(base: usize, size: usize, coherent: bool) -> Result<(), &'static str> {
    if !coherent || base == 0 || BASE.load(Ordering::Relaxed) != 0 {
        return Err("invalid or duplicate virtio-rng");
    }
    let io = unsafe { MmioTransport::new(base, size) }.map_err(|err| err.as_str())?;
    let device = Device::start(io)?;
    unsafe { *SLOT.0.get() = Some(device) };
    BASE.store(base, Ordering::Release);
    crate::kprintln!(
        "LINUX_RNG_READY source=virtio-rng buffer={} reuse=0",
        PAGE_SIZE
    );
    Ok(())
}

#[cfg(feature = "apk-tcp")]
pub fn transport_base() -> Option<usize> {
    let base = BASE.load(Ordering::Acquire);
    (base != 0).then_some(base)
}

pub fn fill(output: &mut [u8]) -> Result<(), ()> {
    if BASE.load(Ordering::Acquire) == 0
        || BUSY
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
    {
        return Err(());
    }
    // SAFETY: a preempting user cannot take BUSY. Never spin on the owner.
    let slot = unsafe { &mut *SLOT.0.get() };
    let result = if let Some(device) = slot {
        if let Err(error) = device.fill(output) {
            device.io.add_status(STATUS_FAILED);
            *slot = None;
            crate::kprintln!("LINUX_RNG_FAILED reason={}", error);
            Err(())
        } else {
            CONSUMED.fetch_add(output.len(), Ordering::Relaxed);
            Ok(())
        }
    } else {
        Err(())
    };
    BUSY.store(false, Ordering::Release);
    result
}

pub fn consumed() -> usize {
    CONSUMED.load(Ordering::Relaxed)
}
