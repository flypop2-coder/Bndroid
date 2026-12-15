//! Linear, single-layer CPU images shared by the allocator and mapper.
//! No addresses or borrowed data are serialized into the native handle.
pub const WORDS: usize = 6;
pub const MAGIC: u32 = u32::from_le_bytes(*b"BNG1");
pub const META_BYTES: usize = 4096;
pub const MAX_BYTES: usize = 16 * 1024 * 1024;
pub const CPU_READ: u32 = 0xf;
pub const CPU_WRITE: u32 = 0xf0;
const TEXTURE: u32 = 1 << 8;
const COMPOSER: u32 = 1 << 11;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub usage: u32,
    pub stride: u32,
    pub bpp: u32,
}

impl Image {
    pub fn new(width: u32, height: u32, format: u32, usage: u64) -> Option<Self> {
        let usage = u32::try_from(usage).ok()?;
        // Texture/composer consumption may be requested by BufferQueue.
        // There must be actual CPU access. No protected, GPU render-target,
        // multi-plane, video, camera or vendor-private allocations.
        if !(1..=4096).contains(&width)
            || !(1..=4096).contains(&height)
            || usage & !(CPU_READ | CPU_WRITE | TEXTURE | COMPOSER) != 0
            || !cpu_usage(usage & (CPU_READ | CPU_WRITE))
        {
            return None;
        }
        let bpp = match format {
            1 | 2 | 5 => 4, // RGBA, RGBX and BGRA 8888
            3 => 3,         // RGB888
            4 => 2,         // RGB565
            _ => return None,
        };
        let stride = width.next_multiple_of(16);
        let result = Self {
            width,
            height,
            format,
            usage,
            stride,
            bpp,
        };
        (result.bytes() <= MAX_BYTES).then_some(result)
    }

    pub fn pixels(self) -> usize {
        (self.stride * self.height * self.bpp) as usize
    }

    pub fn bytes(self) -> usize {
        self.pixels().next_multiple_of(META_BYTES) + META_BYTES
    }

    pub fn encode(self) -> [u32; WORDS] {
        [
            MAGIC,
            self.width,
            self.height,
            self.format,
            self.usage,
            self.stride,
        ]
    }

    pub fn decode(words: [u32; WORDS]) -> Option<Self> {
        let [magic, width, height, format, usage, stride] = words;
        let result = Self::new(width, height, format, usage.into())?;
        (magic == MAGIC && stride == result.stride).then_some(result)
    }

    pub fn can_lock(self, usage: u64) -> bool {
        let Ok(request) = u32::try_from(usage) else {
            return false;
        };
        cpu_usage(request)
            && (request & CPU_WRITE == 0 || self.usage & CPU_WRITE != 0)
            && (request & CPU_READ == 0 || self.usage & CPU_READ != 0)
    }
}

fn cpu_usage(usage: u32) -> bool {
    usage != 0
        && matches!(usage & CPU_READ, 0 | 2 | 3)
        && matches!(usage & !CPU_READ, 0 | 0x20 | 0x30)
}
