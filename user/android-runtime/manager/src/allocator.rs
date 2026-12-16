//! Android graphics IAllocator v2. Shared by the owning app and its private processes.
use crate::{check, kernel};
use bndr_abi::android::buffer::Image;
use bndr_binder::{IllegalArgument, Parcel, Result, UNKNOWN, Unsupported};
use std::{
    os::fd::OwnedFd,
    sync::atomic::{AtomicU32, Ordering},
};

const VERSION: u32 = 0x00ff_ffff;
const HASH: u32 = VERSION - 1;
const V2_HASH: &str = "9499fec09c544e9de5be3c87125721600f8ade66";
const ALLOCATE: u32 = 2;
const SUPPORTED: u32 = 3;
const MAPPER: u32 = 4;

fn descriptor(p: &Parcel) -> Result<Option<Image>> {
    p.expect(1)?;
    let start = p.pos();
    let size = p.int()?;
    check(size == 172 && size <= p.size() - start)?;
    // The fixed 128-byte name is diagnostic data, never a filesystem path.
    let name = p.bytes(128)?.ok_or(bndr_binder::BAD_VALUE)?;
    check(name.len() == 128 && name.contains(&0))?;
    let (width, height, layers, format) = (p.int()?, p.int()?, p.int()?, p.int()?);
    let (usage, reserved) = (p.long()?, p.long()?);
    p.expect(0)?; // no vendor options
    check(p.pos() - start == size)?;
    if layers != 1 || reserved != 0 {
        return Ok(None);
    }
    let image = Image::new(width as u32, height as u32, format as u32, usage as u64);
    static REJECTIONS: AtomicU32 = AtomicU32::new(0);
    if image.is_none() && REJECTIONS.fetch_add(1, Ordering::Relaxed) < 4 {
        println!(
            "APK_GRAPHICS_UNSUPPORTED width={width} height={height} format={format} usage={usage:#x}"
        );
    }
    Ok(image)
}

fn parcelable(out: &mut Parcel, write: impl FnOnce(&mut Parcel) -> Result) -> Result {
    out.put_int(1)?;
    let size = out.pos();
    out.put_int(0)?;
    write(out)?;
    let end = out.pos();
    out.seek(size)?;
    out.put_int(end - size)?;
    out.seek(end)
}

fn result(out: &mut Parcel, image: Image, buffers: Vec<OwnedFd>) -> Result {
    out.success()?;
    parcelable(out, |out| {
        out.put_int(image.stride as i32)?;
        out.put_int(buffers.len() as i32)?;
        for file in &buffers {
            parcelable(out, |out| {
                out.put_int(1)?; // one parcel file descriptor per native handle
                out.put_fd(file)?;
                let words = image.encode();
                out.put_int(words.len() as i32)?;
                for word in words {
                    out.put_int(word as i32)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    })
}

pub fn query(code: u32, p: &Parcel, out: &mut Parcel) -> Result {
    match code {
        VERSION | HASH | MAPPER => {
            p.finish()?;
            out.success()?;
            match code {
                VERSION => out.put_int(2),
                HASH => out.put_name(V2_HASH),
                _ => out.put_name("bndroid"),
            }
        }
        SUPPORTED | ALLOCATE => {
            let image = descriptor(p)?;
            if code == SUPPORTED {
                p.finish()?;
                out.success()?;
                return out.put_bool(image.is_some());
            }
            let count = p.int()?;
            p.finish()?;
            let Some(image) = image else {
                return out.status(Unsupported);
            };
            if !(1..=4).contains(&count) || image.bytes() * count as usize > 32 << 20 {
                return out.status(IllegalArgument);
            }
            let files = (0..count)
                .map(|_| kernel::image_file(image.bytes()))
                .collect::<Result<Vec<_>>>()?;
            result(out, image, files)?;
            static ALLOCATIONS: AtomicU32 = AtomicU32::new(0);
            if ALLOCATIONS.fetch_add(1, Ordering::Relaxed) < 8 {
                println!(
                    "APK_GRAPHICS_ALLOC width={} height={} stride={} format={} count={count}",
                    image.width, image.height, image.stride, image.format
                )
            }
            Ok(())
        }
        _ => Err(UNKNOWN),
    }
}
