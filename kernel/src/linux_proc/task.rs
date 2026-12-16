//! Process-local task directories. Inodes carry a thread id, not a scheduler
//! slot: a directory fd cannot start following an unrelated reused slot.
use super::View;
use crate::linux_fs::{Kind, Node};
use alloc::string::String;
use core::fmt::Write;

pub const TASKS: &str = "proc/self/task";
const FIRST: u64 = 0x1_0000_0000_0000;
const STRIDE: u64 = 8;
const LEAVES: [(&str, &str, Option<View>); STRIDE as usize] = [
    ("", "proc/self/task/@", None),
    ("stat", "proc/self/task/@/stat", Some(View::Stat)),
    ("status", "proc/self/task/@/status", Some(View::Status)),
    ("statm", "proc/self/task/@/statm", Some(View::Statm)),
    ("comm", "proc/self/task/@/comm", Some(View::Comm)),
    ("maps", "proc/self/task/@/maps", Some(View::Maps)),
    ("smaps", "proc/self/task/@/smaps", Some(View::Smaps)),
    (
        "smaps_rollup",
        "proc/self/task/@/smaps_rollup",
        Some(View::Rollup),
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub tid: u32,
    leaf: usize,
}

fn number(value: &str) -> Option<u32> {
    if value.starts_with('0') || !value.as_bytes().first()?.is_ascii_digit() {
        return None;
    }
    value.parse::<u32>().ok().filter(|&n| n <= i32::MAX as u32)
}

impl Entry {
    pub fn directory(tid: u32) -> Self {
        Self { tid, leaf: 0 }
    }

    /// Caller must also verify that tid is live in its own thread group.
    pub fn lookup(path: &str, process: u32, current: u32) -> Option<Self> {
        let suffix = path.strip_prefix("proc/")?;
        let (group, tail) = suffix.split_once('/').unwrap_or((suffix, ""));
        let (tid, file) = if group == "thread-self" {
            (current, tail)
        } else if group == "self" || number(group) == Some(process) {
            let task = tail.strip_prefix("task/")?;
            let (tid, leaf) = task.split_once('/').unwrap_or((task, ""));
            (number(tid)?, leaf)
        } else {
            (number(group)?, tail)
        };
        let leaf = LEAVES.iter().position(|(name, _, _)| *name == file)?;
        Some(Self { tid, leaf })
    }

    pub fn decode(inode: u64) -> Option<Self> {
        let offset = inode.checked_sub(FIRST)?;
        let tid = u32::try_from(offset / STRIDE).ok()?;
        let leaf = (offset % STRIDE) as usize;
        (tid > 0 && tid <= i32::MAX as u32 && leaf < LEAVES.len()).then_some(Self { tid, leaf })
    }

    pub fn inode(self) -> u64 {
        FIRST + u64::from(self.tid) * STRIDE + self.leaf as u64
    }
    pub fn view(self) -> Option<View> {
        LEAVES[self.leaf].2
    }
    pub fn node(self) -> Node<'static> {
        let directory = self.leaf == 0;
        Node {
            path: LEAVES[self.leaf].1,
            data: &[],
            kind: if directory {
                Kind::Directory
            } else {
                Kind::File
            },
            mode: if directory { 0o555 } else { 0o444 },
            inode: self.inode(),
        }
    }
    pub fn entries(self) -> impl Iterator<Item = (&'static str, Node<'static>)> {
        LEAVES
            .iter()
            .enumerate()
            .skip(1)
            .map(move |(leaf, (name, _, _))| (*name, Self { leaf, ..self }.node()))
    }
    pub fn path(self) -> Result<String, i64> {
        let mut s = String::new();
        s.try_reserve_exact(48).map_err(|_| 12)?;
        write!(s, "{TASKS}/{}", self.tid).map_err(|_| 12)?;
        if self.leaf > 0 {
            s.push('/');
            s.push_str(LEAVES[self.leaf].0);
        }
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn task_aliases_and_directory_handles_agree() {
        let resolve = |p: &str| Entry::lookup(p, 4, 1051);
        let current = resolve("proc/thread-self/stat").unwrap();
        assert_eq!(current.tid, 1051);
        assert!(current.view() == Some(View::Stat));
        for name in [
            "proc/self/task/1051/stat",
            "proc/4/task/1051/stat",
            "proc/1051/stat",
        ] {
            assert_eq!(resolve(name), Some(current));
        }
        for name in [
            "proc/5/task/1051/stat",
            "proc/4/task/0/status",
            "proc/self/task/+4",
            "proc/4/task/004/stat",
            "proc/self/task/2147483648",
            "proc/self/stat",
            "proc/self/task/1051/mem",
            "proc/self/task/@/stat",
        ] {
            assert!(resolve(name).is_none());
        }
        let dir = resolve("proc/4/task/4").unwrap();
        for (_, node) in dir.entries() {
            let entry = Entry::decode(node.inode).unwrap();
            assert_eq!(resolve(&entry.path().unwrap()), Some(entry));
            assert_eq!(entry.tid, 4);
        }
        assert!(Entry::decode(u64::MAX).is_none() && Entry::decode(0x10009).is_none());
    }
}
