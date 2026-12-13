//! Linux arm64 fd_set representation. Only the machine words covered by
//! nfds are copied. The final word may contain unused input bits.
use super::{ERR, HUP, IN, OUT};
use crate::linux_fd::CAPACITY;

const PRI: u16 = 2;
const WORD: usize = 8;
const BYTES: usize = CAPACITY.div_ceil(64) * WORD;
const INTERESTS: [u16; 3] = [IN as u16, OUT as u16, PRI];

pub struct Sets {
    size: usize,
    bits: [[u8; BYTES]; 3],
}

impl Sets {
    pub fn empty(nfds: u64) -> Result<Self, i64> {
        if nfds > CAPACITY as u64 {
            return Err(22);
        }
        Ok(Self {
            size: (nfds as usize).div_ceil(64) * WORD,
            bits: [[0; BYTES]; 3],
        })
    }

    pub fn arrays(&mut self) -> impl Iterator<Item = &mut [u8]> {
        self.bits.iter_mut().map(|set| &mut set[..self.size])
    }

    pub fn interest(&self, fd: usize) -> u16 {
        let mut events = 0;
        for (set, flag) in self.bits.iter().zip(INTERESTS) {
            if set[fd / 8] & (1 << (fd % 8)) != 0 {
                events |= flag;
            }
        }
        events
    }

    pub fn record(&mut self, fd: usize, events: u16) {
        for (set, flag) in self.bits.iter_mut().zip(INTERESTS) {
            if events & flag != 0 {
                set[fd / 8] |= 1 << (fd % 8);
            }
        }
    }
}

/// HUP implies EOF to readers. Errors are visible to both readers and
/// writers. Exceptional conditions are reserved for priority data.
pub fn ready(requested: u16, revents: u16) -> u16 {
    let mut ready = revents;
    if revents & HUP as u16 != 0 {
        ready |= IN as u16;
    }
    if revents & ERR as u16 != 0 {
        ready |= (IN | OUT) as u16;
    }
    ready & requested
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_fd_sets_have_independent_bits_and_zero_padding() {
        assert_eq!(Sets::empty(0).unwrap().arrays().next().unwrap().len(), 0);
        assert!(matches!(Sets::empty(CAPACITY as u64 + 1), Err(22)));
        assert!(matches!(Sets::empty(u64::MAX), Err(22)));
        let mut input = Sets::empty(CAPACITY as u64).unwrap();
        let end = CAPACITY - 1;
        input.record(0, PRI);
        input.record(7, OUT as u16);
        input.record(end, (IN | OUT) as u16);
        assert_eq!(input.interest(0), PRI);
        assert_eq!(input.interest(1), 0);
        assert_eq!(input.interest(7), OUT as u16);
        assert_eq!(input.interest(end), (IN | OUT) as u16);
        let mut output = Sets::empty(7).unwrap();
        output.record(6, IN as u16);
        let mut parts = output.arrays();
        assert_eq!(parts.next().unwrap(), [64, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(parts.next().unwrap(), [0; 8]);
        assert_eq!(parts.next().unwrap(), [0; 8]);
    }

    #[test]
    fn select_counts_each_ready_set_without_spurious_hangups() {
        let both = (IN | OUT) as u16;
        assert_eq!(ready(both | PRI, HUP as u16), IN as u16);
        assert_eq!(ready(OUT as u16, HUP as u16), 0);
        assert_eq!(ready(both | PRI, ERR as u16).count_ones(), 2);
        assert_eq!(ready(PRI, (IN | OUT | ERR | HUP) as u16), 0);
        assert_eq!(ready(PRI, PRI | IN as u16), PRI);
    }
}
