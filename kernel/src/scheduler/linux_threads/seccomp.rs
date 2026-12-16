//! Per-task seccomp state. The single guest CPU serializes dispatch, clone,
//! exit and TSYNC with interrupts masked. No task runs between validation
//! of the sibling filter chains and publishing the new policy.
use super::*;
use bndroid_kernel::linux_seccomp::{self as bpf, Arena, Data, Policy, Program};

struct Filters(UnsafeCell<Arena>);
unsafe impl Sync for Filters {}
static FILTERS: Filters = Filters(UnsafeCell::new(Arena::new()));

fn with<R>(op: impl FnOnce(&mut Arena) -> R) -> R {
    assert!(crate::arch::aarch64::irq_is_masked());
    // SAFETY: accesses are serialized in this module. Never call into
    // usercopy, signal delivery or the scheduler with an arena borrow.
    op(unsafe { &mut *FILTERS.0.get() })
}

pub(super) fn release(policy: Policy) {
    if policy.filtered() {
        with(|a| a.release(policy));
    }
}
pub(super) fn inherit(policy: Policy) -> Policy {
    if policy.filtered() {
        with(|a| a.retain(policy))
    } else {
        policy
    }
}
pub(super) fn depth(policy: Policy) -> u32 {
    with(|a| a.depth(policy))
}

#[inline(never)]
fn install(flags: u32, ptr: u64) -> Result<u64, i64> {
    const LOG: u32 = 2;
    if flags & !(bpf::TSYNC | bpf::TSYNC_ESRCH | LOG) != 0
        || flags & bpf::TSYNC_ESRCH != 0 && flags & bpf::TSYNC == 0
    {
        return Err(22);
    }
    // sock_fprog is u16 length, six padding bytes and an AArch64 pointer.
    // Null programs are also the Android sandbox feature probe.
    if ptr == 0 {
        return Err(14);
    }
    let mut header = [0u8; 16];
    runtime::copy_in(ptr, &mut header)?;
    let count = u16::from_le_bytes([header[0], header[1]]) as usize;
    if !(1..=bpf::MAX_INSNS).contains(&count) {
        return Err(22);
    }
    let here = current_running_context();
    let process = owner(here);
    let old = local(here).filter;
    if !old.no_new_privs {
        return Err(13);
    }
    let address = u64::from_le_bytes(header[8..16].try_into().unwrap());
    let program = {
        let mut bytes = alloc::vec::Vec::new();
        bytes.try_reserve_exact(count * 8).map_err(|_| 12)?;
        bytes.resize(count * 8, 0);
        runtime::copy_in(address, &mut bytes)?;
        Program::decode(&bytes)?
    };
    let sync = flags & bpf::TSYNC != 0;
    let affected = |i| i == here || (sync && live_member(process, i));
    let result = with(|arena| {
        for i in DYNAMIC_USER_CONTEXT_START..CONTEXT_COUNT {
            if affected(i) && !arena.ancestor(local(i).filter, old) {
                if flags & bpf::TSYNC_ESRCH != 0 {
                    return Err(3);
                }
                let tid = local(i).tid;
                return Ok(if tid == 0 {
                    process & 0xffff_ffff
                } else {
                    u64::from(tid)
                });
            }
        }
        let policy = arena.extend(old, program, flags & LOG != 0)?;
        for i in DYNAMIC_USER_CONTEXT_START..CONTEXT_COUNT {
            if affected(i) {
                let previous = core::mem::replace(&mut local(i).filter, arena.retain(policy));
                arena.release(previous);
            }
        }
        arena.release(policy);
        Ok(0)
    });
    if result == Ok(0) {
        crate::kprintln!(
            "LINUX_SECCOMP_INSTALLED pid={} tid={} insns={} tsync={} depth={}",
            process,
            current_tid(),
            count,
            u8::from(sync),
            depth(local(here).filter)
        );
    }
    result
}

fn seccomp(r: &[u64; 31]) -> Result<u64, i64> {
    let flags = r[1] as u32;
    match r[0] as u32 {
        1 => install(flags, r[2]),
        2 if flags == 0 => {
            let mut action = [0; 4];
            runtime::copy_in(r[2], &mut action)?;
            match u32::from_le_bytes(action) {
                bpf::ALLOW
                | bpf::LOG
                | bpf::ERRNO
                | bpf::TRACE
                | bpf::TRAP
                | bpf::KILL_PROCESS
                | bpf::KILL_THREAD => Ok(0),
                _ => Err(95),
            }
        }
        _ => Err(22),
    }
}

fn prctl(r: &[u64; 31]) -> Result<u64, i64> {
    let i = current_running_context();
    match r[0] {
        21 => Ok(u64::from(local(i).filter.mode())),
        22 if r[1] == 2 => install(0, r[2]),
        38 if r[1..5] == [1, 0, 0, 0] => {
            local(i).filter.no_new_privs = true;
            Ok(0)
        }
        39 if r[1..5] == [0; 4] => Ok(u64::from(local(i).filter.no_new_privs)),
        _ => Err(22),
    }
}

#[inline(never)]
fn enforce(frame: *mut TrapFrame, r: &[u64; 31], policy: Policy) -> Option<*mut TrapFrame> {
    let pc = unsafe { (*frame).elr_el1 };
    let record = Data::new(r, pc);
    let decision = with(|a| a.decide(policy, &record));
    if decision.log
        || matches!(
            decision.action,
            bpf::KILL_PROCESS | bpf::KILL_THREAD | bpf::TRAP
        )
    {
        crate::kprintln!(
            "LINUX_SECCOMP_DECISION pid={} tid={} nr={} action={:#x} data={}",
            owner(current_running_context()),
            current_tid(),
            r[8] as u32,
            decision.action,
            decision.data
        );
    }
    Some(match decision.action {
        bpf::ALLOW | bpf::LOG => return None,
        bpf::ERRNO => runtime::complete(frame, errno(i64::from(decision.data.min(4095)))),
        bpf::TRACE => runtime::complete(frame, errno(38)), // no ptrace endpoint
        bpf::TRAP => signals::seccomp_trap(frame, decision.data, r[8] as u32),
        bpf::KILL_THREAD => exit(frame, 128 + 31, false),
        _ => exit(frame, 128 + 31, true),
    })
}

pub(super) fn dispatch(frame: *mut TrapFrame, r: &[u64; 31]) -> Option<*mut TrapFrame> {
    let policy = local(current_running_context()).filter;
    if policy.filtered()
        && let Some(result) = enforce(frame, r, policy)
    {
        return Some(result);
    }
    let result = match r[8] {
        167 if matches!(r[0], 21 | 22 | 38 | 39) => prctl(r),
        277 => seccomp(r),
        _ => return None,
    };
    Some(runtime::complete(frame, result.unwrap_or_else(errno)))
}
