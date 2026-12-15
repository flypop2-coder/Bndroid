//! Bound serial traffic from very chatty applications. Never throttle
//! warnings, errors, boot evidence or different messages sharing a hash.
use crate::arch::aarch64::{irq_is_masked, timer};
use core::cell::UnsafeCell;

const BYTES: usize = 192;
const BUCKETS: usize = 64;

#[derive(Clone, Copy)]
struct Entry {
    owner: u64,
    since: u64,
    count: u32,
    len: usize,
    packet: [u8; BYTES],
}
impl Entry {
    const EMPTY: Self = Self {
        owner: 0,
        since: 0,
        count: 0,
        len: 0,
        packet: [0; BYTES],
    };
}

struct Cache(UnsafeCell<[Entry; BUCKETS]>);
// Only accessed by the non-preemptible log syscall on the single guest CPU.
unsafe impl Sync for Cache {}
static CACHE: Cache = Cache(UnsafeCell::new([Entry::EMPTY; BUCKETS]));

pub(super) fn skip(pid: u64, id: u8, packet: &[u8], tag: &[u8]) -> bool {
    if id != 0
        || !matches!(packet[0], 2..=4)
        || packet.len() > BYTES
        || tag.starts_with(b"bndroid-")
        || tag == b"AndroidRuntime"
    {
        return false;
    }
    assert!(irq_is_masked());
    let mut hash = pid;
    for &byte in packet {
        hash = hash.wrapping_mul(16777619) ^ u64::from(byte);
    }
    let slot = (hash ^ (hash >> 32)) as usize % BUCKETS;
    // SAFETY: syscall dispatch masks IRQs. No allocation, queue operation
    // or call that can reschedule the current context occurs here.
    let entry = unsafe { &mut (*CACHE.0.get())[slot] };
    let now = timer::counter_value();
    if entry.owner != pid
        || now.wrapping_sub(entry.since) >= timer::frequency_hz() * 5
        || &entry.packet[..entry.len] != packet
    {
        entry.packet[..packet.len()].copy_from_slice(packet);
        entry.owner = pid;
        entry.len = packet.len();
        entry.since = now;
        entry.count = 1;
        return false;
    }
    entry.count = entry.count.saturating_add(1);
    if entry.count.is_power_of_two() && entry.count >= 16 {
        crate::kprintln!("ANDROID_LOG_REPEAT pid={} count={}", pid, entry.count);
        false
    } else {
        entry.count > 8
    }
}
