//! Portable, bounded checkpoint of linked app files. No kernel addresses,
//! descriptor state, locks or inode numbers are part of the wire format.
use super::*;
use bndr_sm::verified_manifest::Sha256;

const CHECKPOINT_BYTES: u64 = super::quota(false, true, false);
pub const CAPACITY: usize = CHECKPOINT_BYTES as usize + 128 * 1024;
const _: () = assert!(CHECKPOINT_BYTES <= MAX_BYTES);
const MAGIC: &[u8; 8] = b"BNFILES1";
const HEADER: usize = 88;
const META: usize = 16;

#[derive(Clone, Copy)]
pub struct Checkpoint {
    owner: [u8; 32],
    pub generation: u64,
    pub count: usize,
    pub bytes: usize,
}

fn checksum(data: &[u8]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(&data[..56]);
    hash.update(&data[HEADER..]);
    hash.finalize()
}

fn take<'a>(input: &mut &'a [u8], size: usize) -> Result<&'a [u8], i64> {
    let (head, tail) = input.split_at_checked(size).ok_or(22)?;
    *input = tail;
    Ok(head)
}

impl Checkpoint {
    pub fn parse(data: &[u8]) -> Result<Self, i64> {
        if !(HEADER..=CAPACITY).contains(&data.len()) || &data[..8] != MAGIC {
            return Err(22);
        }
        let owner = data[8..40].try_into().unwrap();
        let generation = u64::from_le_bytes(data[40..48].try_into().unwrap());
        let count = u32::from_le_bytes(data[48..52].try_into().unwrap()) as usize;
        let bytes = u32::from_le_bytes(data[52..56].try_into().unwrap()) as usize;
        if owner == [0; 32]
            || bytes != data.len()
            || count > MAX_ENTRIES - VOLUME_DIRS.len()
            || (generation == 0) != (count == 0)
            || checksum(data) != data[56..HEADER]
        {
            return Err(22);
        }
        Ok(Self {
            owner,
            generation,
            count,
            bytes,
        })
    }
}

impl Volume {
    /// Only publish the returned volume once every entry and parent is valid.
    /// All five mount points must exist, including empty or read-only roots.
    pub fn restore(package: &'static str, data: &[u8]) -> Result<(Self, Checkpoint), i64> {
        let state = Checkpoint::parse(data)?;
        let mut volume = Self::new(package)?;
        let mut input = &data[HEADER..];
        if state.generation == 0 {
            return if input.is_empty() {
                Ok((volume, state))
            } else {
                Err(22)
            };
        }
        volume.entries.truncate(VOLUME_DIRS.len());
        volume
            .entries
            .try_reserve_exact(state.count)
            .map_err(|_| 12)?;
        let mut blocks = CHECKPOINT_BYTES / PAGE;
        let mut roots = 0;
        let mut previous = "";
        for _ in 0..state.count {
            let meta = take(&mut input, META)?;
            let length = u16::from_le_bytes(meta[..2].try_into().unwrap()) as usize;
            let flags = u16::from_le_bytes(meta[2..4].try_into().unwrap());
            let directory = flags & 1 != 0;
            let size = u32::from_le_bytes(meta[4..8].try_into().unwrap()) as usize;
            let modified = u64::from_le_bytes(meta[8..16].try_into().unwrap());
            if flags & !0o701 != 0 || (directory && size != 0) || length > PATH_MAX {
                return Err(22);
            }
            blocks = blocks.checked_sub((size as u64).div_ceil(PAGE)).ok_or(28)?;
            let name = core::str::from_utf8(take(&mut input, length)?).map_err(|_| 22)?;
            let content = take(&mut input, size)?;
            let path = Path::normalize("", name)?;
            if name <= previous || path.as_str() != name || path.requires_directory() {
                return Err(22);
            }
            previous = name;
            let (_, tail) = mount(name).ok_or(13)?;
            check_components(tail)?;
            let root = tail == package;
            if root {
                if !directory {
                    return Err(20);
                }
                roots += 1;
            } else {
                child(package, tail).ok_or(13)?;
                let (parent, _) = name.rsplit_once('/').ok_or(22)?;
                let parent = volume.index(parent).ok_or(2)?;
                if !volume.entries[parent].directory {
                    return Err(20);
                }
            }
            let entry = Entry::create(path, directory, root, u32::from(flags), modified)?;
            if !content.is_empty() {
                let memory = entry.backing.memory().ok_or(9)?;
                let resize = memory.prepare_resize(size as u64)?;
                // SAFETY: this new inode has no descriptors, mappings or aliases.
                unsafe { memory.commit_resize(resize) };
                if memory.write(0, content)? != size {
                    return Err(5);
                }
            }
            volume.entries.push(entry);
        }
        if !input.is_empty() || roots != MOUNTS.len() {
            return Err(22);
        }
        Ok((volume, state))
    }

    /// Called with the process stopped. Shared mappings contribute their
    /// latest bytes, while private dirty pages never modify the backing.
    pub fn checkpoint(&self, state: Checkpoint, output: &mut [u8]) -> Result<Checkpoint, i64> {
        self.package.ok_or(13)?;
        let generation = state.generation.checked_add(1).ok_or(75)?;
        let mut linked = Vec::new();
        linked
            .try_reserve_exact(self.entries.len())
            .map_err(|_| 12)?;
        for entry in &self.entries {
            if let Some(path) = &entry.path
                && !VOLUME_DIRS.contains(&path.as_str())
            {
                linked.push((path.as_str(), entry));
            }
        }
        if linked.iter().map(|(_,e)| e.length().div_ceil(PAGE)).sum::<u64>()>CHECKPOINT_BYTES/PAGE {
            return Err(28);
        }
        linked.sort_unstable_by_key(|(path, _)| *path);
        let mut pos = HEADER;
        for &(name, entry) in &linked {
            let size = entry.length() as usize;
            let end = pos + META + name.len() + size;
            let record = output.get_mut(pos..end).ok_or(28)?;
            record[..2].copy_from_slice(&(name.len() as u16).to_le_bytes());
            let flags = (entry.mode as u16) | u16::from(entry.directory);
            record[2..4].copy_from_slice(&flags.to_le_bytes());
            record[4..8].copy_from_slice(&(size as u32).to_le_bytes());
            record[8..META].copy_from_slice(&entry.modified.to_le_bytes());
            record[META..META + name.len()].copy_from_slice(name.as_bytes());
            if entry
                .backing
                .memory()
                .ok_or(9)?
                .read(0, &mut record[META + name.len()..])
                != size
            {
                return Err(5);
            }
            pos = end;
        }
        let header = output.get_mut(..HEADER).ok_or(28)?;
        header[..8].copy_from_slice(MAGIC);
        header[8..40].copy_from_slice(&state.owner);
        header[40..48].copy_from_slice(&generation.to_le_bytes());
        header[48..52].copy_from_slice(&(linked.len() as u32).to_le_bytes());
        header[52..56].copy_from_slice(&(pos as u32).to_le_bytes());
        let digest = checksum(&output[..pos]);
        output[56..HEADER].copy_from_slice(&digest);
        Ok(Checkpoint {
            generation,
            count: linked.len(),
            bytes: pos,
            ..state
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed() -> [u8; HEADER] {
        let mut seed = [0; HEADER];
        seed[..8].copy_from_slice(MAGIC);
        seed[8..40].fill(8);
        seed[52..56].copy_from_slice(&(HEADER as u32).to_le_bytes());
        let digest = checksum(&seed);
        seed[56..].copy_from_slice(&digest);
        seed
    }

    #[test]
    fn checkpoint_round_trip_preserves_linked_files_and_directories() {
        let (mut volume, state) = Volume::restore("org.notes", &seed()).unwrap();
        let path = |s| Path::normalize("data/user/0/org.notes", s).unwrap();
        volume.mkdir(path("files/中文"), 0o700, 37).unwrap();
        let keep = path("files/中文/v");
        let file = volume
            .open(&keep, CREATE | 2, 0o600, 38, |_, _| unreachable!())
            .unwrap();
        let _other = volume
            .open(
                &path("files/old"),
                CREATE | 2,
                0o600,
                39,
                |_, _| unreachable!(),
            )
            .unwrap();
        volume.unlink(&path("files/old"), false, 40).unwrap();
        volume.unlink(&path("cache"), true, 41).unwrap();
        let ino = volume.stat(&path("files/中文")).unwrap().inode;
        volume.chmod(ino, 0o400).unwrap();
        let mut data = [0; 4096];
        let saved = volume.checkpoint(state, &mut data).unwrap();
        assert_eq!(saved.generation, 1);
        let (mut restored, current) = Volume::restore("org.notes", &data[..saved.bytes]).unwrap();
        assert_eq!(current.count, saved.count);
        assert_eq!(restored.stat(&path("cache")), Err(2));
        assert_eq!(restored.stat(&path("files/old")), Err(2));
        assert_eq!(restored.route(&keep), Err(13));
        let dir = restored.stat(&path("files/中文")).unwrap();
        assert_eq!(dir.mode, 0o400);
        restored.chmod(dir.inode, 0o700).unwrap();
        let old = restored.stat(&keep).unwrap();
        assert_eq!((old.length, old.mode, old.modified), (0, 0o600, 38));
        assert_ne!(old.inode, file.memory().unwrap().inode());
        assert!(restored.checkpoint(current, &mut [0; HEADER]).is_err());
        assert_eq!(
            restored.checkpoint(current, &mut data).unwrap().generation,
            2
        );
    }

    #[test]
    fn reject_damaged_or_reassigned_volume_even_with_a_fresh_checksum() {
        let (volume, state) = Volume::restore("org.notes", &seed()).unwrap();
        let mut data = [0; 4096];
        let saved = volume.checkpoint(state, &mut data).unwrap();
        let data = &mut data[..saved.bytes];
        for n in 0..data.len() {
            assert!(Volume::restore("org.notes", &data[..n]).is_err());
        }
        assert!(Volume::restore("org.other", data).is_err());
        let position = data.windows(9).position(|w| w == b"org.notes").unwrap();
        data[position] = b'x';
        assert!(Checkpoint::parse(data).is_err());
        let digest = checksum(data);
        data[56..HEADER].copy_from_slice(&digest);
        assert!(Checkpoint::parse(data).is_ok());
        assert!(Volume::restore("org.notes", data).is_err());
    }
}
