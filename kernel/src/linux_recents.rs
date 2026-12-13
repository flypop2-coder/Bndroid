//! A stopped task may publish one icon and one software preview. Only the
//! icon is exportable. Preview pixels are composited directly into the device
//! scene, never into a mapping or a descriptor owned by the other process.
use crate::framebuffer::{PIXEL_COUNT, WIDTH};
use alloc::vec::Vec;

pub const ICON_BYTES: usize = 128 * 128 * 4;
const CARD_WIDTH: usize = 468;
const CARD_HEIGHT: usize = 1040;
const TOP: usize = 301;
const RADIUS: usize = 45;
const CARD_BYTES: usize = CARD_WIDTH * CARD_HEIGHT * 4;
const LEFT: usize = 126;
const PEEK: usize = 628;

#[derive(Default)]
pub struct Snapshot {
    icon: Vec<u8>,
    frame: Vec<u8>,
}

impl Snapshot {
    pub const fn empty() -> Self {
        Self {
            icon: Vec::new(),
            frame: Vec::new(),
        }
    }

    pub fn discard(&mut self) {
        self.frame.fill(0);
        self.frame.clear();
    }

    pub fn clear(&mut self) {
        self.discard();
        self.icon.fill(0);
        *self = Self::empty();
    }

    pub fn icon(&self) -> Option<&[u8]> {
        (self.icon.len() == ICON_BYTES).then_some(&self.icon)
    }

    // The icon and card have fixed, disjoint offsets. A short read or a
    // protected window must never leave a previous frame on screen.
    pub fn publish(
        &mut self,
        hidden: bool,
        mut read: impl FnMut(u64, &mut [u8]) -> usize,
    ) -> Result<(), i64> {
        self.discard();
        self.icon.clear();
        self.icon.try_reserve_exact(ICON_BYTES).map_err(|_| 12)?;
        self.icon.resize(ICON_BYTES, 0);
        if read(0, &mut self.icon) != ICON_BYTES {
            self.icon.clear();
            return Err(5);
        }
        if !hidden {
            self.frame.try_reserve_exact(CARD_BYTES).map_err(|_| 12)?;
            self.frame.resize(CARD_BYTES, 0);
            if read(ICON_BYTES as u64, &mut self.frame) != CARD_BYTES {
                self.discard();
                return Err(5);
            }
        }
        Ok(())
    }

    pub fn composite(&self, scene: &mut [u32; PIXEL_COUNT], card: Placement) {
        if self.frame.len() != CARD_BYTES {
            return;
        }
        let left = card.left;
        let width = CARD_WIDTH.min(WIDTH - left);
        for y in 0..CARD_HEIGHT {
            // Clip the four corners at pixel centres, including a partial
            // card during a horizontal drag. No floating point in the kernel.
            let inset = corner(y);
            let right = width.min(CARD_WIDTH - inset);
            if inset >= right {
                continue;
            }
            let row = (TOP + y) * WIDTH + left;
            let src = &self.frame[(y * CARD_WIDTH + inset) * 4..(y * CARD_WIDTH + right) * 4];
            for (out, rgba) in scene[row + inset..row + right]
                .iter_mut()
                .zip(src.chunks_exact(4))
            {
                let channel = |c: u8| (c as u32 * card.gain + 127) / 255;
                *out = (channel(rgba[0]) << 16) | (channel(rgba[1]) << 8) | channel(rgba[2]);
            }
        }
    }
}

fn corner(y: usize) -> usize {
    let d = y.min(CARD_HEIGHT - 1 - y);
    if d >= RADIUS {
        return 0;
    }
    let v = 2 * (RADIUS - d) - 1;
    (0..RADIUS)
        .find(|&x| {
            let h = 2 * (RADIUS - x) - 1;
            h * h + v * v <= 4 * RADIUS * RADIUS
        })
        .unwrap_or(RADIUS)
}

/// Nonzero low ten bits are one plus the offset into the second page.
/// The high byte carries the same black dimming as the surrounding shell.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    left: usize,
    gain: u32,
}

impl Placement {
    pub fn decode(arg: u64) -> Result<Self, i64> {
        let slide = (arg & 1023).checked_sub(1).ok_or(22)?;
        let dim = arg >> 10;
        if slide > (PEEK - LEFT) as u64 || dim > 156 {
            return Err(22);
        }
        Ok(Self {
            left: PEEK - slide as usize,
            gain: 255 - dim as u32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn publish(s: &mut Snapshot, hidden: bool) {
        s.publish(hidden, |offset, b| {
            if offset == 0 {
                assert_eq!(b.len(), ICON_BYTES);
                b.fill(19);
            } else {
                assert_eq!(offset, ICON_BYTES as u64);
                assert_eq!(b.len(), CARD_BYTES);
                for pixel in b.chunks_exact_mut(4) {
                    pixel.copy_from_slice(&[255, 128, 0, 255]);
                }
            }
            b.len()
        })
        .unwrap();
    }

    #[test]
    fn bounded_geometry_only() {
        for value in [0, 504, 1024, 1023, (157 << 10) | 1, u64::MAX] {
            assert_eq!(Placement::decode(value), Err(22));
        }
        assert_eq!(Placement::decode(503).unwrap().left, LEFT);
        assert_eq!(Placement::decode(1).unwrap().left, PEEK);
        assert_eq!(corner(0), corner(CARD_HEIGHT - 1));
        assert!(corner(0) > 30 && corner(RADIUS) == 0);
    }

    #[test]
    fn peer_cannot_read_frame_and_secure_replacement_erases_it() {
        let mut s = Snapshot::empty();
        publish(&mut s, false);
        assert_eq!(s.icon(), Some(vec![19; ICON_BYTES].as_slice()));
        let mut buffer = vec![7u32; PIXEL_COUNT];
        let scene: &mut [u32; PIXEL_COUNT] = buffer.as_mut_slice().try_into().unwrap();
        s.composite(scene, Placement::decode(1).unwrap());
        let middle = (TOP + 100) * WIDTH;
        assert_eq!(scene[middle + PEEK - 1], 7);
        assert_eq!(scene[middle + WIDTH - 1], 0xff8000);
        assert_eq!(scene[middle + WIDTH], 7);
        assert_eq!(scene[TOP * WIDTH + PEEK], 7);
        scene.fill(7);
        s.composite(scene, Placement::decode(503 | (127 << 10)).unwrap());
        assert_eq!(scene[middle + LEFT], 0x804000);
        assert_eq!(scene[middle + LEFT + CARD_WIDTH], 7);
        publish(&mut s, true);
        scene.fill(7);
        s.composite(scene, Placement::decode(503).unwrap());
        assert!(scene.iter().all(|&p| p == 7));
        assert!(s.icon().is_some());
        publish(&mut s, false);
        assert_eq!(
            s.publish(false, |offset, b| if offset == 0 { b.len() } else { 1 }),
            Err(5)
        );
        assert!(s.frame.is_empty());
        s.clear();
        assert!(s.icon().is_none());
    }
}
