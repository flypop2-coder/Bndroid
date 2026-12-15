//! Private, one-boot inputs are separate from the guest-visible file tree.
use crate::driver::fw_cfg::FwCfgMmio;
use bndroid_kernel::{
    fdt::FwCfgMmioRegion,
    fw_cfg::{
        FILE_DIRECTORY_HEADER_BYTES, FILE_DIRECTORY_SELECTOR, FILE_ENTRY_BYTES, directory_count,
        find_unique_file,
    },
};

const FILES: usize = 64;
const BYTES: usize = FILE_DIRECTORY_HEADER_BYTES + FILES * FILE_ENTRY_BYTES;

pub struct BootInputs {
    device: FwCfgMmio,
    directory: [u8; BYTES],
    len: usize,
}

impl BootInputs {
    pub fn open(region: Option<FwCfgMmioRegion>) -> Result<Self, &'static str> {
        let region = region.ok_or("missing boot input transport")?;
        // Single boot CPU, after display setup. The board has validated the
        // MMIO region and no other transport is live until we return to EL0.
        let device =
            unsafe { FwCfgMmio::probe(region) }.map_err(|_| "boot input transport failed")?;
        let mut inputs = Self {
            device,
            directory: [0; BYTES],
            len: FILE_DIRECTORY_HEADER_BYTES,
        };
        inputs.read_directory()?;
        let count = directory_count(&inputs.directory[..inputs.len])
            .map_err(|_| "invalid boot directory")? as usize;
        if count > FILES {
            return Err("boot directory too large");
        }
        inputs.len += count * FILE_ENTRY_BYTES;
        inputs.read_directory()?;
        Ok(inputs)
    }

    fn read_directory(&mut self) -> Result<(), &'static str> {
        self.device
            .dma_read(
                FILE_DIRECTORY_SELECTOR,
                self.directory.as_mut_ptr() as usize,
                self.len,
            )
            .map_err(|_| "boot directory read failed")
    }

    pub fn read(
        &mut self,
        key: &[u8],
        out: &mut [u8],
        minimum: usize,
    ) -> Result<Option<usize>, &'static str> {
        let file = find_unique_file(&self.directory[..self.len], key)
            .map_err(|_| "ambiguous boot input")?;
        let Some(file) = file else { return Ok(None) };
        let len = file.size as usize;
        if len == 0 || len < minimum || len > out.len() {
            return Err("boot input length outside profile");
        }
        self.device
            .dma_read(file.selector, out.as_mut_ptr() as usize, len)
            .map_err(|_| "boot input read failed")?;
        Ok(Some(len))
    }
}
