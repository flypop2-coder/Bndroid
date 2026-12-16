//! Expand an already admitted task card while ActivityThread resumes.
//! No Activity, file descriptor, Android window, or app callback is needed
//! by the compositor. The next live present always wins.
use bndr_abi::android::display::{
    HEIGHT, WIDTH,
    overview::{CARD_HEIGHT as CH, CARD_WIDTH as CW},
};
use bndr_handset::window;

const W: usize = WIDTH as usize;
const H: usize = HEIGHT as usize;
const ICON: usize = 128;
const SOURCE_LEN: usize = ICON * ICON + CW * CH;
type Pixel = [u8; 4];

struct Bounds {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

impl Bounds {
    fn at(dock: bool, t: f32) -> Self {
        let pose = window::opening(dock, t);
        if pose == 0 {
            return Self {
                x: 0,
                y: 0,
                width: W,
                height: H,
            };
        }
        let x = pose as u16 as usize;
        let y = (pose >> 16) as u16 as usize;
        let width = (pose >> 32) as u16 as usize;
        let height = (pose >> 48) as u16 as usize;
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

fn blend(a: Pixel, b: Pixel, factor: usize) -> Pixel {
    let f = factor as u32;
    let c = |i| ((a[i] as u32 * (256 - f) + b[i] as u32 * f + 128) >> 8) as u8;
    [c(0), c(1), c(2), 255]
}

// Fixed-point texel centres. Edge samples clamp inside their own image.
fn axis(i: usize, size: usize, extent: usize) -> (usize, usize, usize) {
    let uv = ((i * 2 + 1) * extent * 128 / size).saturating_sub(128);
    (uv >> 8, ((uv >> 8) + 1).min(extent - 1), uv & 255)
}

// Bilinear interpolation only needs the two nearest source rows. Consecutive
// source rows land in opposite slots. Each is scaled horizontally just once.
struct Rows {
    data: [[Pixel; W]; 2],
    cached: [usize; 2],
}

impl Rows {
    fn new() -> Self {
        Self {
            data: [[[0; 4]; W]; 2],
            cached: [usize::MAX; 2],
        }
    }

    fn fetch(&mut self, image: &[Pixel], y: usize, samples: &[(u16, u16, u16)]) -> usize {
        let slot = y % 2;
        if self.cached[slot] != y {
            let row = &image[y * CW..(y + 1) * CW];
            for (dst, &(left, right, mix)) in self.data[slot].iter_mut().zip(samples) {
                *dst = blend(
                    row[usize::from(left)],
                    row[usize::from(right)],
                    usize::from(mix),
                );
            }
            self.cached[slot] = y;
        }
        slot
    }

    fn interpolate(&self, output: &mut [Pixel], a: usize, b: usize, mix: usize, start: usize) {
        let span = start..start + output.len();
        let left = &self.data[a][span.clone()];
        let right = &self.data[b][span];
        if a == b || mix == 0 {
            output.copy_from_slice(left);
            return;
        }
        // Adjacent byte slices allow LLVM to use widening SIMD. Both input
        // alphas are already opaque and weights sum to 256.
        let f = mix as u16;
        for ((dst, &x), &y) in output
            .as_flattened_mut()
            .iter_mut()
            .zip(left.as_flattened())
            .zip(right.as_flattened())
        {
            *dst = ((u16::from(x) * (256 - f) + u16::from(y) * f + 128) >> 8) as u8;
        }
    }
}

fn compose(output: &mut [Pixel], background: &[Pixel], source: &[Pixel], dock: bool, t: f32) {
    let (icon, image) = source.split_at(ICON * ICON);
    let Bounds {
        x,
        y,
        width: w,
        height: h,
    } = Bounds::at(dock, t);
    let r = if dock { 53.min(w * 255 / 1000) } else { 45 }.min((W - w) * 2 / 3);
    let ih = (w * CH / CW).max(h);
    let shift = (ih - h) / 2;
    let logo = if dock {
        290usize.saturating_sub(w) * 256 / 170
    } else {
        0
    };
    let mut samples = [(0u16, 0u16, 0u16); W];
    for (i, key) in samples[..w].iter_mut().enumerate() {
        let (s0, s1, a) = axis(i, w, CW);
        *key = (s0 as u16, s1 as u16, a as u16);
    }
    let mut rows = Rows::new();
    // The broker's private output can be reused. Only restore pixels
    // outside the opaque card, including the uncovered rounded corners.
    let mut cursor = 0;
    for j in 0..h {
        let dy = r.saturating_sub(j.min(h - j - 1));
        let inset = if dy == 0 {
            0
        } else {
            r - (r * r - dy * dy).isqrt()
        };
        let (top, bottom, fy) = axis(j + shift, ih, CH);
        let base = (j + y) * W + x;
        let inside = inset..w - inset;
        let start = base + inset;
        output[cursor..start].copy_from_slice(&background[cursor..start]);
        cursor = base + w - inset;
        let line = &mut output[start..cursor];
        if w == CW && ih == CH {
            let p = &image[top * CW..(top + 1) * CW];
            line.copy_from_slice(&p[inside.clone()]);
        } else {
            let a = rows.fetch(image, top, &samples[..w]);
            let b = rows.fetch(image, bottom, &samples[..w]);
            rows.interpolate(line, a, b, fy, inset);
        }
        // The app graphic is always square, even as the window unfolds.
        if logo != 0 && j >= (h - w) / 2 && j - (h - w) / 2 < w {
            let iy = (j - (h - w) / 2) * ICON / w;
            for (dst, i) in line.iter_mut().zip(inside) {
                let px = icon[iy * ICON + i * ICON / w];
                *dst = blend(*dst, px, logo * usize::from(px[3]) / 255);
            }
        }
    }
    output[cursor..].copy_from_slice(&background[cursor..]);
}

#[cfg(target_os = "android")]
mod broker {
    use super::*;
    use crate::device::Device;
    use std::{
        os::fd::AsRawFd,
        ptr::NonNull,
        time::{Duration, Instant},
    };

    // This descriptor is never sent to the app. Write the frame directly
    // to the private scanout buffer and unmap it before closing the fd.
    struct Output {
        device: Device,
        pixels: NonNull<Pixel>,
    }
    impl Output {
        const BYTES: usize = W * H * 4;
        fn new() -> Option<Self> {
            let device = Device::new().ok()?;
            // SAFETY: Device::new sealed the length at exactly BYTES.
            let raw = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    Self::BYTES,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_SHARED,
                    device.0.as_raw_fd(),
                    0,
                )
            };
            if raw == libc::MAP_FAILED {
                return None;
            }
            let Some(pixels) = NonNull::new(raw.cast()) else {
                // SAFETY: An mmap result of zero is a valid mapping on
                // some hosts, but cannot be represented by NonNull.
                unsafe {
                    libc::munmap(raw, Self::BYTES);
                }
                return None;
            };
            Some(Self { device, pixels })
        }
        fn frame(&mut self) -> &mut [Pixel] {
            // SAFETY: Only the broker holds this mapping. Each pixel is
            // four initialized bytes, and the borrow ends before present.
            unsafe { std::slice::from_raw_parts_mut(self.pixels.as_ptr(), W * H) }
        }
    }
    impl Drop for Output {
        fn drop(&mut self) {
            // SAFETY: This is the matching successful mmap of the same length.
            unsafe {
                libc::munmap(self.pixels.as_ptr().cast(), Self::BYTES);
            }
        }
    }

    fn snapshot(device: &Device, length: usize) -> Option<Vec<Pixel>> {
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(length).ok()?;
        pixels.resize(length, [0; 4]);
        device.copy_pixels(&mut pixels).then_some(pixels)
    }

    enum Stage {
        Prepared {
            background: Vec<Pixel>,
            expires: Instant,
        },
        Playing {
            background: Vec<Pixel>,
            source: Vec<Pixel>,
            output: Output,
            dock: bool,
            start: Instant,
            next: Instant,
            frames: u32,
        },
    }

    #[derive(Default)]
    pub(crate) struct Opening(Option<Stage>);
    impl Opening {
        pub(crate) fn cancel(&mut self) {
            if let Some(Stage::Playing {
                dock,
                frames,
                start,
                ..
            }) = self.0.take()
                && frames > 0
            {
                println!(
                    "APK_TASK_OPENING dock={} frames={} elapsed_ms={}",
                    u8::from(dock),
                    frames,
                    start.elapsed().as_millis()
                );
            }
        }
        pub(crate) fn prepare(&mut self, device: &Device) -> bool {
            self.0 = snapshot(device, W * H).map(|background| Stage::Prepared {
                background,
                expires: Instant::now() + Duration::from_secs(2),
            });
            self.0.is_some()
        }
        pub(crate) fn begin(&mut self, device: &Device, dock: bool) -> bool {
            let Some(Stage::Prepared {
                background,
                expires,
            }) = self.0.take()
            else {
                return false;
            };
            if Instant::now() >= expires {
                return false;
            }
            let Some(source) = snapshot(device, SOURCE_LEN) else {
                return false;
            };
            let Some(output) = Output::new() else {
                return false;
            };
            let start = Instant::now();
            self.0 = Some(Stage::Playing {
                background,
                source,
                output,
                dock,
                start,
                next: start,
                frames: 0,
            });
            true
        }
        pub(crate) fn timeout(&self) -> i32 {
            if let Some(Stage::Playing { next, .. }) = &self.0 {
                return next
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .min(16) as i32;
            }
            50
        }
        pub(crate) fn draw(&mut self) {
            let now = Instant::now();
            let Some(Stage::Playing {
                background,
                source,
                output,
                dock,
                start,
                next,
                frames,
            }) = &mut self.0
            else {
                if matches!(self.0,Some(Stage::Prepared {expires,..}) if now>=expires) {
                    self.cancel();
                }
                return;
            };
            if now < *next {
                return;
            }
            let duration = if *dock { 0.39 } else { 0.31 };
            let t = (now.duration_since(*start).as_secs_f32() / duration).min(1.);
            compose(output.frame(), background, source, *dock, t);
            *frames += 1;
            *next = now + Duration::from_millis(16);
            if output.device.present(0).is_err() || t >= 1. {
                self.cancel();
            }
        }
    }
}
#[cfg(target_os = "android")]
pub(crate) use broker::Opening;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_starts_at_the_dock_or_card_and_finishes_at_full_bleed() {
        let (wall, logo, app) = ([5, 4, 3, 255], [1, 9, 3, 255], [99, 78, 100, 255]);
        let mut src = vec![app; SOURCE_LEN];
        src[..ICON * ICON].fill(logo);
        let bg = vec![wall; W * H];
        let mut frame = vec![[0; 4]; W * H];
        compose(&mut frame, &bg, &src, true, 0.);
        assert_eq!(frame[1439 * W + 122], logo);
        assert_eq!(frame[1379 * W + 62], wall);
        compose(&mut frame, &bg, &src, false, 0.);
        assert_eq!(frame[800 * W + 360], app);
        assert_eq!(frame[301 * W + 126], wall);
        assert_eq!(frame[1439 * W + 122], wall);
        for dock in [false, true] {
            for step in 0..=1000 {
                let b = Bounds::at(dock, step as f32 / 1000.);
                assert!(
                    b.width >= 120
                        && b.height >= b.width
                        && b.width + b.x <= W
                        && b.height + b.y <= H
                );
            }
            compose(&mut frame, &bg, &src, dock, 1.);
            assert!(frame.iter().all(|p| *p == app));
        }
    }

    #[test]
    fn cached_rows_match_pixel_interpolation_at_clipped_edges() {
        let src: Vec<_> = (0..CW * 7)
            .map(|i| [(i % 255) as u8, (i / 5) as u8, (i / 13) as u8, 31])
            .collect();
        for w in [120, CW, 681, W] {
            let samples: Vec<_> = (0..w)
                .map(|i| {
                    let (a, b, c) = axis(i, w, CW);
                    (a as u16, b as u16, c as u16)
                })
                .collect();
            let mut rows = Rows::new();
            let mut line = vec![[0; 4]; w];
            for j in 0..15 {
                let (t, b, m) = axis(j, 15, 7);
                let x = rows.fetch(&src, t, &samples);
                let y = rows.fetch(&src, b, &samples);
                let inset = j % 8;
                rows.interpolate(&mut line[inset..w - inset], x, y, m, inset);
                for (i, pixel) in line.iter().enumerate().take(w - inset).skip(inset) {
                    let (l, r, f) = axis(i, w, CW);
                    let sample = |v: usize| blend(src[v * CW + l], src[v * CW + r], f);
                    assert_eq!(*pixel, blend(sample(t), sample(b), m));
                }
            }
        }
    }

    #[test]
    fn scaling_never_interpolates_outside_the_image() {
        for width in [1, 120, 468, 720, 1600] {
            for dim in [CW, CH] {
                for i in 0..width {
                    let (a, b, mix) = axis(i, width, dim);
                    assert!(a <= b && b < dim && mix < 256);
                }
            }
        }
    }
}
