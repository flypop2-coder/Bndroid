//! Linux arm64 entry/return ABI primitives, independent of kernel mechanisms.
//! This is a compatibility personality, not a Linux kernel implementation.

pub const STACK_PAGE_BYTES: usize = 4096;
pub const MAX_ARGUMENTS: usize = 32;
pub const MAX_ENVIRONMENT: usize = 32;
pub const MAX_AUXILIARY: usize = 32;
pub const EBADF: i64 = 9;
pub const EFAULT: i64 = 14;
pub const EINVAL: i64 = 22;
pub const ENOSYS: i64 = 38;

pub const fn errno(number: i64) -> u64 {
    (-number) as u64
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StackError {
    Misaligned,
    AddressOverflow,
    TooManyEntries,
    InteriorNul,
    NoSpace,
    InvalidAuxiliary,
}

fn strings_offset(argc: usize, envc: usize, auxc: usize, random: bool) -> usize {
    // argv and envp terminators, then auxiliary pairs including AT_EXECFN,
    // optional AT_RANDOM and AT_NULL.
    (1 + argc + 1 + envc + 1 + (auxc + 2 + usize::from(random)) * 2) * 8
}

/// Return the original argv byte range, including its NUL separators, without
/// consulting user-modifiable pointers or exposing envp or AT_RANDOM.
pub fn argument_range(
    arguments: &[&[u8]],
    environment: &[&[u8]],
    auxiliary_count: usize,
    random: bool,
) -> Option<core::ops::Range<usize>> {
    if arguments.len() > MAX_ARGUMENTS
        || environment.len() > MAX_ENVIRONMENT
        || auxiliary_count > MAX_AUXILIARY
    {
        return None;
    }
    let start = strings_offset(arguments.len(), environment.len(), auxiliary_count, random);
    let end = arguments.iter().try_fold(start, |offset, arg| {
        offset.checked_add(arg.len())?.checked_add(1)
    })?;
    (end <= STACK_PAGE_BYTES).then_some(start..end)
}

/// Writes argc/argv/envp/auxv and strings into one already-mapped stack page.
/// SP points to the beginning of this page; every pointer is a guest VA.
/// On failure the caller must discard the unpublished page.
pub fn initial_stack(
    output: &mut [u8; STACK_PAGE_BYTES],
    address: u64,
    arguments: &[&[u8]],
    environment: &[&[u8]],
    auxiliary: &[(u64, u64)],
) -> Result<(), StackError> {
    initial_stack_with_random(output, address, arguments, environment, auxiliary, None)
}

pub fn initial_stack_with_random(
    output: &mut [u8; STACK_PAGE_BYTES],
    address: u64,
    arguments: &[&[u8]],
    environment: &[&[u8]],
    auxiliary: &[(u64, u64)],
    random: Option<&[u8; 16]>,
) -> Result<(), StackError> {
    if !address.is_multiple_of(16) {
        return Err(StackError::Misaligned);
    }
    address
        .checked_add(STACK_PAGE_BYTES as u64)
        .ok_or(StackError::AddressOverflow)?;
    if arguments.len() > MAX_ARGUMENTS
        || environment.len() > MAX_ENVIRONMENT
        || auxiliary.len() > MAX_AUXILIARY
    {
        return Err(StackError::TooManyEntries);
    }
    for (index, (kind, _)) in auxiliary.iter().enumerate() {
        if *kind == 0
            || *kind == 31
            || (*kind == 25 && random.is_some())
            || auxiliary[..index].iter().any(|(other, _)| other == kind)
        {
            return Err(StackError::InvalidAuxiliary);
        }
    }
    output.fill(0);
    let mut strings = strings_offset(
        arguments.len(),
        environment.len(),
        auxiliary.len(),
        random.is_some(),
    );
    let mut cursor = 0;
    put_word(output, &mut cursor, arguments.len() as u64);
    let mut executable_name = 0;
    for (group_index, group) in [arguments, environment].iter().enumerate() {
        for (index, string) in group.iter().enumerate() {
            if string.contains(&0) {
                return Err(StackError::InteriorNul);
            }
            let end = strings
                .checked_add(string.len())
                .and_then(|end| end.checked_add(1))
                .ok_or(StackError::NoSpace)?;
            if end > output.len() {
                return Err(StackError::NoSpace);
            }
            let pointer = address + strings as u64;
            if group_index == 0 && index == 0 {
                executable_name = pointer;
            }
            put_word(output, &mut cursor, pointer);
            output[strings..end - 1].copy_from_slice(string);
            strings = end;
        }
        put_word(output, &mut cursor, 0);
    }
    for &(kind, value) in auxiliary {
        put_word(output, &mut cursor, kind);
        put_word(output, &mut cursor, value);
    }
    put_word(output, &mut cursor, 31); // AT_EXECFN
    put_word(output, &mut cursor, executable_name);
    if let Some(random) = random {
        let start = (strings + 15) & !15;
        if start + random.len() > output.len() {
            return Err(StackError::NoSpace);
        }
        output[start..start + random.len()].copy_from_slice(random);
        put_word(output, &mut cursor, 25); // AT_RANDOM
        put_word(output, &mut cursor, address + start as u64);
    }
    put_word(output, &mut cursor, 0); // AT_NULL
    put_word(output, &mut cursor, 0);
    Ok(())
}

fn put_word(output: &mut [u8], cursor: &mut usize, value: u64) {
    output[*cursor..*cursor + 8].copy_from_slice(&value.to_le_bytes());
    *cursor += 8;
}

/// Per-thread accounting. Keep timer ticks at full precision until export
/// so reaping short-lived workers doesn't round away their CPU time.
#[derive(Clone, Copy, Debug, Default)]
pub struct Usage {
    pub user: u64,
    pub kernel: u64,
    pub minor: u64,
    pub voluntary: u64,
    pub involuntary: u64,
}
impl Usage {
    pub const EMPTY: Self = Self {
        user: 0,
        kernel: 0,
        minor: 0,
        voluntary: 0,
        involuntary: 0,
    };
    pub fn accumulate(&mut self, other: Self) {
        self.user = self.user.saturating_add(other.user);
        self.kernel = self.kernel.saturating_add(other.kernel);
        self.minor = self.minor.saturating_add(other.minor);
        self.voluntary = self.voluntary.saturating_add(other.voluntary);
        self.involuntary = self.involuntary.saturating_add(other.involuntary);
    }
    /// AArch64 struct rusage contains two timevals followed by 14 longs.
    /// The RAM-backed guest does no disk paging or swap I/O.
    pub fn encode(self, frequency: u64, peak_pages: u64) -> Option<[u8; 144]> {
        if frequency == 0 {
            return None;
        }
        let mut bytes = [0; 144];
        for (at, counter) in [(0, self.user), (16, self.kernel)] {
            let sec = i64::try_from(counter / frequency).ok()?;
            let us = (u128::from(counter % frequency) * 1_000_000 / u128::from(frequency)) as i64;
            bytes[at..at + 8].copy_from_slice(&sec.to_le_bytes());
            bytes[at + 8..at + 16].copy_from_slice(&us.to_le_bytes());
        }
        let peak = peak_pages.checked_mul((crate::memory::PAGE_SIZE / 1024) as u64)?;
        for (offset, value) in [
            (32, peak),
            (64, self.minor),
            (128, self.voluntary),
            (136, self.involuntary),
        ] {
            bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
        }
        Some(bytes)
    }
}

/// Linux timespec is two signed 64-bit values on arm64.
pub fn monotonic_timespec(counter: u64, frequency: u64) -> Option<[u8; 16]> {
    if frequency == 0 {
        return None;
    }
    let seconds = i64::try_from(counter / frequency).ok()?;
    let nanoseconds =
        ((u128::from(counter % frequency) * 1_000_000_000) / u128::from(frequency)) as i64;
    let mut bytes = [0; 16];
    bytes[..8].copy_from_slice(&seconds.to_le_bytes());
    bytes[8..].copy_from_slice(&nanoseconds.to_le_bytes());
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cmdline_tracks_argument_bytes_only() {
        let mut page = [0; STACK_PAGE_BYTES];
        let args: &[&[u8]] = &[b"linker", b"app", b""];
        let env: &[&[u8]] = &[b"SECRET=1"];
        initial_stack_with_random(&mut page, 0x1000, args, env, &[(3, 4)], Some(&[0xab; 16]))
            .unwrap();
        let range = argument_range(args, env, 1, true).unwrap();
        assert_eq!(&page[range.clone()], b"linker\0app\0\0");
        page[8..16].fill(0xff);
        page[range.start] = b'L';
        assert_eq!(&page[range], b"Linker\0app\0\0");
        assert_eq!(argument_range(&[&page], env, 1, true), None);
        assert_eq!(argument_range(args, env, usize::MAX, true), None);
    }

    #[test]
    fn stack_contains_guest_pointers_terminators_and_auxv() {
        let base = 0x2001fe000;
        let mut page = [0xff; STACK_PAGE_BYTES];
        initial_stack(
            &mut page,
            base,
            &[b"/system/bin/probe", b"--verify"],
            &[b"LANG=C"],
            &[(6, 4096), (9, 0x200001000)],
        )
        .unwrap();
        let word =
            |index: usize| u64::from_le_bytes(page[index * 8..index * 8 + 8].try_into().unwrap());
        assert_eq!(word(0), 2);
        assert_eq!(word(3), 0);
        assert_eq!(word(5), 0);
        assert_eq!((word(6), word(7)), (6, 4096));
        assert_eq!((word(8), word(9)), (9, 0x200001000));
        assert_eq!((word(10), word(11)), (31, word(1)));
        assert_eq!((word(12), word(13)), (0, 0));
        for (index, text) in [
            (1, b"/system/bin/probe\0".as_slice()),
            (2, b"--verify\0"),
            (4, b"LANG=C\0"),
        ] {
            let offset = (word(index) - base) as usize;
            assert_eq!(&page[offset..offset + text.len()], text);
        }
    }

    #[test]
    fn stack_rejects_overflow_nul_and_ambiguous_auxv() {
        let mut page = [0; STACK_PAGE_BYTES];
        assert_eq!(
            initial_stack(&mut page, 1, &[], &[], &[]),
            Err(StackError::Misaligned)
        );
        assert_eq!(
            initial_stack(&mut page, u64::MAX - 15, &[], &[], &[]),
            Err(StackError::AddressOverflow)
        );
        assert_eq!(
            initial_stack(&mut page, 0, &[b"x\0y"], &[], &[]),
            Err(StackError::InteriorNul)
        );
        assert_eq!(
            initial_stack(&mut page, 0, &[&[b'x'; STACK_PAGE_BYTES]], &[], &[]),
            Err(StackError::NoSpace)
        );
        for aux in [&[(0, 0)][..], &[(31, 42)], &[(6, 4096), (6, 16384)]] {
            assert_eq!(
                initial_stack(&mut page, 0, &[], &[], aux),
                Err(StackError::InvalidAuxiliary)
            );
        }
        assert_eq!(
            initial_stack(
                &mut page,
                0,
                &[b"x".as_slice(); MAX_ARGUMENTS + 1],
                &[],
                &[]
            ),
            Err(StackError::TooManyEntries)
        );
        assert_eq!(
            initial_stack(
                &mut page,
                0,
                &[],
                &[b"x".as_slice(); MAX_ENVIRONMENT + 1],
                &[]
            ),
            Err(StackError::TooManyEntries)
        );
        assert_eq!(
            initial_stack(&mut page, 0, &[], &[], &[(6, 4096); MAX_AUXILIARY + 1]),
            Err(StackError::TooManyEntries)
        );
    }

    #[test]
    fn errno_is_negative_in_x0_not_a_native_status_tuple() {
        assert_eq!(errno(ENOSYS) as i64, -38);
        assert_eq!(errno(EFAULT) as i64, -14);
    }

    #[test]
    fn random_auxiliary_points_at_supplied_guest_bytes() {
        let mut page = [0; STACK_PAGE_BYTES];
        let bytes = [0xa5; 16];
        initial_stack_with_random(&mut page, 0x200000000, &[b"probe"], &[], &[], Some(&bytes))
            .unwrap();
        let word =
            |index: usize| u64::from_le_bytes(page[index * 8..index * 8 + 8].try_into().unwrap());
        assert_eq!(word(6), 25);
        let offset = (word(7) - 0x200000000) as usize;
        assert_eq!(offset % 16, 0);
        assert_eq!(&page[offset..offset + 16], &bytes);
        assert_eq!(word(8), 0);
        assert_eq!(
            initial_stack_with_random(&mut page, 0, &[], &[], &[(25, 8)], Some(&bytes)),
            Err(StackError::InvalidAuxiliary)
        );
    }

    #[test]
    fn thread_cpu_totals_encode_timevals_and_rss_without_treating_ticks_as_seconds() {
        let mut u = Usage {
            user: 13,
            kernel: 2,
            minor: 11,
            voluntary: 4,
            involuntary: 3,
        };
        u.accumulate(Usage {
            user: 6,
            kernel: 1,
            minor: 5,
            ..Usage::EMPTY
        });
        let b = u.encode(8, 37).unwrap();
        let numbers: alloc::vec::Vec<_> = b
            .chunks_exact(8)
            .map(|c| u64::from_le_bytes(c.try_into().unwrap()))
            .collect();
        assert_eq!(
            numbers,
            [
                2, 375000, 0, 375000, 148, 0, 0, 0, 16, 0, 0, 0, 0, 0, 0, 0, 4, 3
            ]
        );
        assert!(u.encode(0, 0).is_none());
        assert!(u.encode(1, u64::MAX).is_none());
    }

    #[test]
    fn timespec_uses_checked_seconds_and_subsecond_precision() {
        let wire = monotonic_timespec(75_000_001, 50_000_000).unwrap();
        assert_eq!(i64::from_le_bytes(wire[..8].try_into().unwrap()), 1);
        assert_eq!(
            i64::from_le_bytes(wire[8..].try_into().unwrap()),
            500_000_020
        );
        assert!(monotonic_timespec(1, 0).is_none());
        assert!(monotonic_timespec(u64::MAX, 1).is_none());
    }
}
