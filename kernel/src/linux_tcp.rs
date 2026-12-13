//! A dedicated polled virtio console for the opt-in TCP broker. Its two
//! coherent rings are private to the kernel. No guest-provided DMA addresses.
use crate::arch::aarch64::{dma, irq_is_masked, timer};
use crate::driver::{fw_cfg::FwCfgMmio, virtio::mmio::MmioTransport};
use bndroid_kernel::{
    fdt::VirtioMmioRegions,
    fw_cfg::find_unique_file,
    linux_dns::{self, Answer, MAX_POLICY_BYTES, Routes},
    linux_poll::{
        self,
        bridge::{FRAME, HEADER, frame_size},
    },
    virtio::{
        AVAILABLE_FLAG_NO_INTERRUPT, DESCRIPTOR_FLAG_WRITE, Descriptor, FEATURE_VERSION_1,
        MMIO_MAGIC, MMIO_VERSION_MODERN, STATUS_ACKNOWLEDGE, STATUS_DRIVER, STATUS_DRIVER_OK,
        STATUS_FEATURES_OK, SplitQueueLayout, UsedElement,
    },
};
use core::sync::atomic::{AtomicU64, Ordering};
use core::{
    cell::UnsafeCell,
    ptr::{read_volatile, write_volatile},
};

const N: u16 = 8;
const PAGE: usize = 4096;
const AREA: usize = (N as usize + 1) * PAGE;
const ACTIVE: u32 = STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_FEATURES_OK | STATUS_DRIVER_OK;
#[repr(align(4096))]
struct Memory(UnsafeCell<[u8; AREA * 2]>);
// SAFETY: statically reserved, coherent, physically contiguous kernel BSS.
// Only queue owners access a buffer between descriptor ownership changes.
unsafe impl Sync for Memory {}
static DMA: Memory = Memory(UnsafeCell::new([0; AREA * 2]));
static MAPPED: AtomicU64 = AtomicU64::new(0);
static LOCAL: AtomicU64 = AtomicU64::new(0);
static REJECTED: AtomicU64 = AtomicU64::new(0);

struct Device {
    route: UnsafeCell<[u8; MAX_POLICY_BYTES]>,
    port: UnsafeCell<Option<Port>>,
    partial: UnsafeCell<[u8; FRAME]>,
}
// SAFETY: one CPU. Boot and all subsequent accesses run with IRQs masked.
// Only the immutable route bytes survive a borrow. Boot writes those
// bytes exactly once, before publishing the routes to the polling hub.
unsafe impl Sync for Device {}
static DEVICE: Device = Device {
    route: UnsafeCell::new([0; MAX_POLICY_BYTES]),
    port: UnsafeCell::new(None),
    partial: UnsafeCell::new([0; FRAME]),
};

pub fn configure(fw: &mut FwCfgMmio, directory: &[u8]) -> Result<(), &'static str> {
    let file = find_unique_file(directory, b"opt/bndroid/tcp")
        .map_err(|_| "duplicate TCP policy")?
        .ok_or("missing TCP policy")?;
    if !(6..=MAX_POLICY_BYTES).contains(&(file.size as usize)) {
        return Err("bad TCP policy length");
    }
    fw.dma_read(
        file.selector,
        DEVICE.route.get() as usize,
        file.size as usize,
    )
    .map_err(|_| "TCP policy read failed")?;
    // SAFETY: the sole boot-time DMA write is complete. Names are
    // borrowed from these immutable bytes for the remaining guest lifetime.
    let bytes = unsafe { &*DEVICE.route.get() };
    let routes = Routes::parse(&bytes[..file.size as usize]).map_err(|_| "invalid TCP policy")?;
    linux_poll::with(|h| h.bridge_install(routes)).map_err(|_| "duplicate TCP policy")
}

pub fn resolve(state: &mut bndroid_kernel::linux_control::State, bytes: &[u8]) -> Result<(), i64> {
    if let Some(result) = linux_poll::with(|h| linux_dns::write(state, bytes, h.bridge_routes()))? {
        let counter = match result {
            Answer::Mapped => &MAPPED,
            Answer::Local => &LOCAL,
            Answer::Rejected => &REJECTED,
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }
    Ok(())
}

struct Queue {
    base: usize,
    layout: SplitQueueLayout,
    rx: bool,
    head: u16,
    tail: u16,
    busy: u16,
}
impl Queue {
    fn setup(dev: &mut MmioTransport, index: u32) -> Result<Self, &'static str> {
        dev.select_queue(index);
        if dev.queue_ready() || dev.queue_size_max() < N as u32 {
            return Err("invalid console queue");
        }
        let base = DMA.0.get() as usize + index as usize * AREA;
        let layout = SplitQueueLayout::new(N, PAGE).map_err(|_| "console ring layout")?;
        unsafe {
            write_volatile(
                (base + layout.available_flags_offset()) as *mut u16,
                AVAILABLE_FLAG_NO_INTERRUPT,
            );
        }
        dev.configure_queue(
            N,
            base as u64,
            (base + layout.available_ring) as u64,
            (base + layout.used_ring) as u64,
        );
        if !dev.queue_ready() {
            return Err("console queue not ready");
        }
        Ok(Self {
            base,
            layout,
            rx: index == 0,
            head: 0,
            tail: 0,
            busy: 0,
        })
    }
    fn address(&self, id: u16) -> usize {
        self.base + PAGE * (1 + id as usize)
    }
    fn submit(&mut self, id: u16, length: usize) {
        let desc = Descriptor {
            address: self.address(id) as u64,
            length: length as u32,
            flags: if self.rx { DESCRIPTOR_FLAG_WRITE } else { 0 },
            next: 0,
        };
        // SAFETY: callers own this id. The split layout fits the first page
        // and each of the N fixed ids has a distinct following page.
        unsafe {
            write_volatile(
                (self.base + self.layout.descriptor_offset(id).unwrap()) as *mut Descriptor,
                desc,
            );
            write_volatile(
                (self.base + self.layout.available_element_offset(self.head % N).unwrap())
                    as *mut u16,
                id,
            );
            self.busy |= 1 << id;
            self.head = self.head.wrapping_add(1);
            dma::publish_to_device();
            write_volatile(
                (self.base + self.layout.available_index_offset()) as *mut u16,
                self.head,
            );
        }
    }
    fn take(&mut self) -> Result<Option<(u16, usize)>, i64> {
        let index =
            unsafe { read_volatile((self.base + self.layout.used_index_offset()) as *const u16) };
        if index == self.tail {
            return Ok(None);
        }
        dma::acquire_from_device();
        if index.wrapping_sub(self.tail) > N {
            return Err(71);
        }
        let addr = self.base + self.layout.used_element_offset(self.tail % N).unwrap();
        let UsedElement { id, length } = unsafe { read_volatile(addr as *const UsedElement) };
        if id >= N as u32 || self.busy & (1 << id) == 0 || length > FRAME as u32 {
            return Err(71);
        }
        self.tail = self.tail.wrapping_add(1);
        self.busy &= !(1 << id);
        Ok(Some((id as u16, length as usize)))
    }
}
struct Port {
    dev: MmioTransport,
    rx: Queue,
    tx: Queue,
    filled: usize,
}
impl Port {
    fn receive(&mut self, mut bytes: &[u8]) -> Result<(), i64> {
        // Chardev delivery may fragment or coalesce arbitrary stream records.
        let partial = unsafe { &mut *DEVICE.partial.get() };
        while !bytes.is_empty() {
            let need = if self.filled < HEADER {
                HEADER
            } else {
                frame_size(partial)?
            };
            let n = (need - self.filled).min(bytes.len());
            partial[self.filled..self.filled + n].copy_from_slice(&bytes[..n]);
            self.filled += n;
            bytes = &bytes[n..];
            if self.filled >= HEADER && self.filled == frame_size(partial)? {
                linux_poll::with(|h| h.bridge_receive(&partial[..self.filled]))?;
                self.filled = 0;
            }
        }
        Ok(())
    }
    fn pump(&mut self) -> Result<(), i64> {
        let irq = self.dev.interrupt_status();
        if irq != 0 {
            self.dev.acknowledge_interrupt(irq);
        }
        if self.dev.status() != ACTIVE {
            return Err(5);
        }
        let mut recycled = false;
        for _ in 0..N {
            let Some((id, length)) = self.rx.take()? else {
                break;
            };
            // SAFETY: completion returned this buffer, length was checked.
            let bytes =
                unsafe { core::slice::from_raw_parts(self.rx.address(id) as *const u8, length) };
            self.receive(bytes)?;
            self.rx.submit(id, FRAME);
            recycled = true;
        }
        if recycled {
            dma::publish_to_device();
            self.dev.notify_queue(0);
        }
        for _ in 0..N {
            if self.tx.take()?.is_none() {
                break;
            }
        }
        let mut published = false;
        for id in 0..N {
            if self.tx.busy & (1 << id) != 0 {
                continue;
            }
            let buf =
                unsafe { core::slice::from_raw_parts_mut(self.tx.address(id) as *mut u8, FRAME) };
            let Some(n) = linux_poll::with(|h| h.bridge_transmit(buf)) else {
                break;
            };
            self.tx.submit(id, n);
            published = true;
        }
        if published {
            dma::publish_to_device();
            self.dev.notify_queue(1);
        }
        Ok(())
    }
}

pub fn init(regions: &VirtioMmioRegions, owned: [Option<usize>; 3]) -> Result<(), &'static str> {
    assert!(irq_is_masked());
    let mut selected = None;
    for r in regions {
        if owned.contains(&Some(r.start)) {
            continue;
        }
        // The input and storage scans have checked these Device ranges.
        // Their three live drivers were excluded above.
        let dev = unsafe { MmioTransport::new(r.start, r.size) }.map_err(|e| e.as_str())?;
        let header = dev.header();
        if header.device_id != 3 {
            continue;
        }
        if selected.is_some()
            || !r.dma_coherent
            || header.version != MMIO_VERSION_MODERN
            || header.magic != MMIO_MAGIC
        {
            return Err("bad TCP console");
        }
        selected = Some(dev);
    }
    let mut dev = selected.ok_or("missing TCP console")?;
    dev.write_status(0);
    let start = timer::counter_value();
    while dev.status() != 0 {
        if timer::counter_value().wrapping_sub(start) > timer::frequency_hz() {
            return Err("console reset timeout");
        }
    }
    dev.write_status(STATUS_ACKNOWLEDGE);
    dev.add_status(STATUS_DRIVER);
    if dev.device_features() & FEATURE_VERSION_1 == 0 {
        return Err("legacy console");
    }
    // Only port zero, no control ports, no private configuration interrupts.
    dev.set_driver_features(FEATURE_VERSION_1);
    dev.add_status(STATUS_FEATURES_OK);
    if dev.status() & STATUS_FEATURES_OK == 0 {
        return Err("console negotiation");
    }
    let mut rx = Queue::setup(&mut dev, 0)?;
    let tx = Queue::setup(&mut dev, 1)?;
    for id in 0..N {
        rx.submit(id, FRAME);
    }
    dev.add_status(STATUS_DRIVER_OK);
    if dev.status() != ACTIVE {
        return Err("console startup");
    }
    dev.notify_queue(0);
    unsafe {
        *DEVICE.port.get() = Some(Port {
            dev,
            rx,
            tx,
            filled: 0,
        });
    }
    linux_poll::with(|hub| {
        let routes = hub.bridge_routes().entries();
        if routes.len() == 1 {
            let [a, b, c, d] = routes[0].ip;
            crate::kprintln!(
                "APK_TCP_READY address={}.{}.{}.{} port={} queues=2",
                a,
                b,
                c,
                d,
                routes[0].port
            );
        } else {
            crate::kprintln!("APK_TCP_READY routes={} queues=2", routes.len());
            for (i, r) in routes.iter().enumerate() {
                let [a, b, c, d] = r.ip;
                let name = if r.name.is_empty() {
                    "-"
                } else {
                    core::str::from_utf8(r.name).unwrap()
                };
                crate::kprintln!(
                    "APK_TCP_ROUTE index={} address={}.{}.{}.{} port={} name={}",
                    i,
                    a,
                    b,
                    c,
                    d,
                    r.port,
                    name
                );
            }
        }
    });
    Ok(())
}
#[inline(never)]
pub fn pump() {
    assert!(irq_is_masked());
    let slot = unsafe { &mut *DEVICE.port.get() };
    if let Some(port) = slot
        && port.pump().is_err()
    {
        port.dev.write_status(0);
        *slot = None;
        linux_poll::with(|h| h.bridge_abort());
        crate::kprintln!("APK_TCP_FAILED");
    }
}
pub fn evidence() {
    pump();
    linux_poll::with(|hub| {
        let routes = hub.bridge_routes().entries();
        if routes.iter().any(|r| !r.name.is_empty()) {
            let name = if routes.len() == 1 {
                core::str::from_utf8(routes[0].name).unwrap()
            } else {
                "*"
            };
            crate::kprintln!(
                "APK_RESOLVER name={} mapped={} local={} rejected={}",
                name,
                MAPPED.load(Ordering::Relaxed),
                LOCAL.load(Ordering::Relaxed),
                REJECTED.load(Ordering::Relaxed)
            );
        }
        if routes.len() > 1 {
            for (i, c) in hub.bridge_totals().iter().enumerate() {
                crate::kprintln!(
                    "APK_TCP_USAGE index={} attempts={} connected={} failed={} sent={} received={} closed={}",
                    i,
                    c.attempts,
                    c.connected,
                    c.failed,
                    c.sent,
                    c.received,
                    c.closed
                );
            }
        }
    });
    let s = linux_poll::with(|h| h.bridge_counts());
    crate::kprintln!(
        "APK_TCP_END attempts={} connected={} failed={} sent={} received={} closed={}",
        s.attempts,
        s.connected,
        s.failed,
        s.sent,
        s.received,
        s.closed
    );
}
