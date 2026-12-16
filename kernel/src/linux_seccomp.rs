//! Classic seccomp filters for AArch64 Linux tasks. No guest pointers survive
//! installation. The interpreter only sees the 64-byte seccomp_data record.
use alloc::vec::Vec;

pub const MAX_INSNS: usize = 4096;
const MAX_PATH: usize = 32768;
const MAX_FILTERS: usize = 512;
const MAX_STORED: usize = 128 * 1024;
pub const ARCH: u32 = 0xc000_00b7;
pub const KILL_PROCESS: u32 = 0x8000_0000;
pub const KILL_THREAD: u32 = 0;
pub const TRAP: u32 = 0x0003_0000;
pub const ERRNO: u32 = 0x0005_0000;
pub const TRACE: u32 = 0x7ff0_0000;
pub const LOG: u32 = 0x7ffc_0000;
pub const ALLOW: u32 = 0x7fff_0000;
pub const ACTION: u32 = 0xffff_0000;
pub const TSYNC: u32 = 1;
pub const TSYNC_ESRCH: u32 = 16;

pub struct Data([u32; 16]);
impl Data {
    pub fn new(registers: &[u64; 31], ip: u64) -> Self {
        let mut data = [0_u32; 16];
        data[0] = registers[8] as u32;
        data[1] = ARCH;
        for (pair, word) in data[2..]
            .chunks_exact_mut(2)
            .zip(core::iter::once(ip).chain(registers[..6].iter().copied()))
        {
            pair[0] = word as u32;
            pair[1] = (word >> 32) as u32;
        }
        Self(data)
    }
}

#[derive(Clone, Copy)]
struct Insn {
    code: u16,
    jt: u8,
    jf: u8,
    k: u32,
}
impl Insn {
    fn parse(raw: &[u8]) -> Self {
        Self {
            code: u16::from_le_bytes([raw[0], raw[1]]),
            jt: raw[2],
            jf: raw[3],
            k: u32::from_le_bytes(raw[4..8].try_into().unwrap()),
        }
    }
}

pub struct Program(Vec<Insn>);
impl Program {
    /// Validate all branch targets, opcodes, operands and scratch reads.
    /// Since all jumps go forward, incoming initialized words can be
    /// intersected at joins in one pass, with no work queue on the stack.
    pub fn decode(raw: &[u8]) -> Result<Self, i64> {
        let count = raw.len() / 8;
        if !(1..=MAX_INSNS).contains(&count) || !raw.len().is_multiple_of(8) {
            return Err(22);
        }
        let mut code = Vec::new();
        code.try_reserve_exact(count).map_err(|_| 12)?;
        let mut incoming = Vec::new();
        incoming.try_reserve_exact(count).map_err(|_| 12)?;
        incoming.resize(count, u16::MAX);
        incoming[0] = 0;
        for (i, bytes) in raw.chunks_exact(8).enumerate() {
            let ins = Insn::parse(bytes);
            code.push(ins);
            let mut initialized = incoming[i];
            let mut branch = |distance: u32, words: u16| -> Result<(), i64> {
                let dest = (i + 1).checked_add(distance as usize).ok_or(22)?;
                *incoming.get_mut(dest).ok_or(22)? &= words;
                Ok(())
            };
            match ins.code {
                0x06 | 0x16 => continue, // RET K/A
                0x05 => {
                    branch(ins.k, initialized)?;
                    continue;
                }
                0x15 | 0x1d | 0x25 | 0x2d | 0x35 | 0x3d | 0x45 | 0x4d => {
                    branch(u32::from(ins.jt), initialized)?;
                    branch(u32::from(ins.jf), initialized)?;
                    continue;
                }
                0x20 if ins.k < 64 && ins.k.is_multiple_of(4) => {} // LD W ABS
                0x02 | 0x03 if ins.k < 16 => initialized |= 1 << ins.k,
                0x60 | 0x61 if ins.k < 16 && initialized & (1 << ins.k) != 0 => {}
                0x00 | 0x01 | 0x80 | 0x81 | 0x07 | 0x87 => {} // IMM, LEN, TAX, TXA
                0x34 if ins.k != 0 => {}
                0x64 | 0x74 if ins.k < 32 => {}
                0x04 | 0x0c | 0x14 | 0x1c | 0x24 | 0x2c | 0x3c | 0x44 | 0x4c | 0x54 | 0x5c
                | 0x6c | 0x7c | 0x84 | 0xa4 | 0xac => {}
                _ => return Err(22),
            }
            branch(0, initialized)?;
        }
        Ok(Self(code))
    }

    fn run(&self, data: &Data) -> u32 {
        let (mut a, mut x) = (0u32, 0u32);
        let mut memory = [0u32; 16];
        let mut pc = 0;
        while let Some(ins) = self.0.get(pc) {
            pc += 1;
            let operand = if ins.code & 8 != 0 { x } else { ins.k };
            match ins.code {
                0x00 => a = ins.k,
                0x01 => x = ins.k,
                0x02 => memory[ins.k as usize] = a,
                0x03 => memory[ins.k as usize] = x,
                0x20 => a = data.0[(ins.k / 4) as usize],
                0x60 => a = memory[ins.k as usize],
                0x61 => x = memory[ins.k as usize],
                0x80 => a = 64,
                0x81 => x = 64,
                0x07 => x = a,
                0x87 => a = x,
                0x04 | 0x0c => a = a.wrapping_add(operand),
                0x14 | 0x1c => a = a.wrapping_sub(operand),
                0x24 | 0x2c => a = a.wrapping_mul(operand),
                0x34 | 0x3c => {
                    if operand == 0 {
                        return KILL_THREAD;
                    } else {
                        a /= operand;
                    }
                }
                0x44 | 0x4c => a |= operand,
                0x54 | 0x5c => a &= operand,
                0x64 | 0x6c => a = a.wrapping_shl(operand),
                0x74 | 0x7c => a = a.wrapping_shr(operand),
                0x84 => a = a.wrapping_neg(),
                0xa4 | 0xac => a ^= operand,
                0x05 => pc += ins.k as usize,
                0x15 | 0x1d | 0x25 | 0x2d | 0x35 | 0x3d | 0x45 | 0x4d => {
                    let take = match ins.code & 0xf0 {
                        0x10 => a == operand,
                        0x20 => a > operand,
                        0x30 => a >= operand,
                        _ => a & operand != 0,
                    };
                    pc += usize::from(if take { ins.jt } else { ins.jf });
                }
                0x06 => return ins.k,
                0x16 => return a,
                _ => return KILL_PROCESS,
            }
        }
        KILL_PROCESS
    }
}

// Indexing a bounded arena keeps the per-context state copyable. The
// scheduler retains a task reference on clone and drops it on slot reset.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Policy {
    head: Option<u16>,
    pub no_new_privs: bool,
}
impl Policy {
    pub const EMPTY: Self = Self {
        head: None,
        no_new_privs: false,
    };
    pub fn filtered(self) -> bool {
        self.head.is_some()
    }
    pub fn mode(self) -> u32 {
        if self.filtered() { 2 } else { 0 }
    }
}

struct Filter {
    prog: Program,
    prev: Option<u16>,
    refs: usize,
    cost: usize,
    depth: u32,
    log: bool,
}

pub struct Arena {
    filters: Vec<Option<Filter>>,
    instructions: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Decision {
    pub action: u32,
    pub data: u16,
    pub log: bool,
}

impl Default for Arena {
    fn default() -> Self {
        Self::new()
    }
}
impl Arena {
    pub const fn new() -> Self {
        Self {
            filters: Vec::new(),
            instructions: 0,
        }
    }

    fn get(&self, index: u16) -> &Filter {
        self.filters[index as usize]
            .as_ref()
            .expect("retained seccomp filter")
    }
    pub fn depth(&self, policy: Policy) -> u32 {
        policy.head.map_or(0, |i| self.get(i).depth)
    }

    pub fn ancestor(&self, other: Policy, caller: Policy) -> bool {
        let Some(want) = other.head else { return true };
        let mut head = caller.head;
        while let Some(i) = head {
            if i == want {
                return true;
            }
            head = self.get(i).prev;
        }
        false
    }
    pub fn retain(&mut self, policy: Policy) -> Policy {
        if let Some(i) = policy.head {
            self.filters[i as usize].as_mut().unwrap().refs += 1;
        }
        policy
    }
    pub fn release(&mut self, policy: Policy) {
        let mut next = policy.head;
        while let Some(i) = next {
            let slot = &mut self.filters[i as usize];
            let filter = slot.as_mut().expect("retained seccomp filter");
            filter.refs -= 1;
            if filter.refs != 0 {
                break;
            }
            self.instructions -= filter.prog.0.len();
            next = filter.prev;
            *slot = None;
        }
    }

    /// The caller still owns its old reference on success and error.
    /// No thread is changed until the entire synchronized tree is ready.
    pub fn extend(&mut self, old: Policy, prog: Program, log: bool) -> Result<Policy, i64> {
        if !old.no_new_privs {
            return Err(13);
        }
        let cost = prog.0.len() + old.head.map_or(0, |i| self.get(i).cost + 4);
        if cost > MAX_PATH || self.instructions + prog.0.len() > MAX_STORED {
            return Err(12);
        }
        let idx = if let Some(i) = self.filters.iter().position(Option::is_none) {
            i
        } else {
            if self.filters.len() >= MAX_FILTERS {
                return Err(12);
            }
            self.filters.try_reserve(1).map_err(|_| 12)?;
            self.filters.push(None);
            self.filters.len() - 1
        };
        let depth = self.depth(old) + 1;
        self.instructions += prog.0.len();
        self.retain(old);
        self.filters[idx] = Some(Filter {
            prog,
            prev: old.head,
            refs: 1,
            cost,
            depth,
            log,
        });
        Ok(Policy {
            head: Some(idx as u16),
            no_new_privs: true,
        })
    }

    pub fn decide(&self, policy: Policy, data: &Data) -> Decision {
        let mut decision = Decision {
            action: ALLOW,
            data: 0,
            log: false,
        };
        let mut current = policy.head;
        while let Some(index) = current {
            let f = self.get(index);
            let result = f.prog.run(data);
            let action = match result & ACTION {
                a @ (ALLOW | LOG | ERRNO | TRAP | TRACE | KILL_THREAD | KILL_PROCESS) => a,
                _ => KILL_PROCESS,
            };
            // Signed ordering gives KILL_PROCESS top priority. The most
            // recently installed filter wins ties, including errno data.
            if (action as i32) < (decision.action as i32) {
                decision = Decision {
                    action,
                    data: result as u16,
                    log: f.log || action == LOG,
                };
            }
            current = f.prev;
        }
        decision
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn program(code: &[(u16, u8, u8, u32)]) -> Result<Program, i64> {
        let mut b = Vec::new();
        for &(op, t, f, k) in code {
            b.extend(op.to_le_bytes());
            b.extend([t, f]);
            b.extend(k.to_le_bytes());
        }
        Program::decode(&b)
    }
    fn constant(action: u32) -> Program {
        program(&[(6, 0, 0, action)]).unwrap()
    }
    const PERMITTED: Policy = Policy {
        head: None,
        no_new_privs: true,
    };
    #[test]
    fn filters_see_aarch64_abi_and_validated_control_flow() {
        let mut r = [0; 31];
        r[8] = 63;
        r[0] = 0x1234_5678_8765_4321;
        let data = Data::new(&r, 0x5678_0000_0004);
        let prog = program(&[
            (0x20, 0, 0, 4),
            (0x15, 1, 0, ARCH),
            (6, 0, 0, KILL_PROCESS),
            (0x20, 0, 0, 0),
            (0x15, 0, 6, 63),
            (0x20, 0, 0, 20),
            (0x02, 0, 0, 15),
            (0x61, 0, 0, 15),
            (0x20, 0, 0, 16),
            (0x1d, 1, 0, 0),
            (6, 0, 0, ERRNO | 13),
            (6, 0, 0, ALLOW),
        ])
        .unwrap();
        assert_eq!(prog.run(&data), ERRNO | 13);
        r[0] = 123 | (123 << 32);
        assert_eq!(prog.run(&Data::new(&r, 0)), ALLOW);
        assert_eq!(data.0[2..6], [4, 0x5678, 0x8765_4321, 0x1234_5678]);
        for (op, k) in [
            (0x20, 2),
            (0x20, 64),
            (0x05, 1),
            (0x05, u32::MAX),
            (0x35, 0),
            (0x02, 16),
            (0x60, 15),
            (0x34, 0),
            (0x64, 32),
            (0x10, 2),
        ] {
            assert!(program(&[(op, 2, 0, k), (6, 0, 0, ALLOW)]).is_err());
        }
        assert!(
            program(&[
                (0x15, 0, 1, 0),
                (0x02, 0, 0, 1),
                (0x60, 0, 0, 1),
                (0x16, 0, 0, 0)
            ])
            .is_err()
        );
        assert!(program(&[(0, 0, 0, 0)]).is_err());
        assert!(Program::decode(&[0; 7]).is_err());
        assert!(Program::decode(&[]).is_err());
    }
    #[test]
    fn synchronization_cannot_relax_another_thread_and_reaps_the_whole_chain() {
        let mut a = Arena::new();
        assert_eq!(a.extend(Policy::EMPTY, constant(ALLOW), false), Err(13));
        let baseline = a.extend(PERMITTED, constant(ERRNO | 4), false).unwrap();
        let other = a.retain(baseline);
        let first = a.extend(baseline, constant(ERRNO | 2), false).unwrap();
        let second = a.extend(other, constant(TRAP | 7), false).unwrap();
        let third = a.extend(second, constant(ALLOW), false).unwrap();
        assert!(a.ancestor(other, first) && a.ancestor(other, third));
        assert!(!a.ancestor(first, third) && !a.ancestor(third, second));
        let data = Data::new(&[0; 31], 0);
        assert_eq!(
            a.decide(first, &data),
            Decision {
                action: ERRNO,
                data: 2,
                log: false
            }
        );
        assert_eq!(
            a.decide(third, &data),
            Decision {
                action: TRAP,
                data: 7,
                log: false
            }
        );
        assert_eq!(a.depth(third), 3);
        for p in [second, baseline, other, first, third] {
            a.release(p);
        }
        assert_eq!(a.instructions, 0);
        assert!(a.filters.iter().all(Option::is_none));
    }
}
