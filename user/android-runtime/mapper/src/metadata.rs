//! Android StandardMetadataType encoding shared with libui. Lengths and
//! enum payloads have fixed wire widths independent of pointer size.
use super::*;
use core::ffi::{CStr, c_char};

const STANDARD: &CStr = c"android.hardware.graphics.common.StandardMetadataType";
const COMPONENT: &[u8] = b"android.hardware.graphics.common.PlaneLayoutComponentType";
const TYPES: [i64; 19] = [
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 23,
];

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Key {
    name: *const c_char,
    value: i64,
}

#[repr(C)]
pub(super) struct Description {
    key: Key,
    description: *const c_char,
    readable: bool,
    writable: bool,
    reserved: [u8; 32],
}

// The exported list only contains immortal C string pointers and constants.
unsafe impl Sync for Description {}

const fn describe(id: i64) -> Description {
    Description {
        key: Key {
            name: STANDARD.as_ptr(),
            value: id,
        },
        description: ptr::null(),
        readable: true,
        writable: matches!(id, 17 | 18),
        reserved: [0; 32],
    }
}

static LIST: [Description; TYPES.len()] = {
    let mut list = [const { describe(0) }; TYPES.len()];
    let mut i = 0;
    while i < TYPES.len() {
        list[i] = describe(TYPES[i]);
        i += 1;
    }
    list
};

pub(super) unsafe extern "C" fn list(out: *mut *const Description, count: *mut usize) -> Status {
    if out.is_null() || count.is_null() {
        return BAD_VALUE;
    }
    unsafe {
        out.write(LIST.as_ptr());
        count.write(LIST.len());
    }
    OK
}

impl Key {
    fn standard(self) -> bool {
        !self.name.is_null() && unsafe { CStr::from_ptr(self.name) } == STANDARD
    }
}

fn int(out: &mut Vec<u8>, n: u32) {
    out.extend(n.to_le_bytes());
}
fn long(out: &mut Vec<u8>, n: u64) {
    out.extend(n.to_le_bytes());
}
fn string(out: &mut Vec<u8>, s: &[u8]) {
    long(out, s.len() as u64);
    out.extend_from_slice(s);
}
fn token(out: &mut Vec<u8>, name: &[u8], id: u64) {
    string(out, name);
    long(out, id);
}

fn plane(out: &mut Vec<u8>, image: Image) {
    const R: u64 = 1 << 10;
    const G: u64 = 1 << 11;
    const B: u64 = 1 << 12;
    const A: u64 = 1 << 30;
    let channels: &[(u64, u64, u64)] = match image.format {
        1 => &[(R, 0, 8), (G, 8, 8), (B, 16, 8), (A, 24, 8)],
        2 | 3 => &[(R, 0, 8), (G, 8, 8), (B, 16, 8)],
        4 => &[(R, 11, 5), (G, 5, 6), (B, 0, 5)],
        5 => &[(R, 16, 8), (G, 8, 8), (B, 0, 8), (A, 24, 8)],
        _ => return,
    };
    long(out, 1);
    long(out, channels.len() as u64);
    for &(kind, offset, bits) in channels {
        token(out, COMPONENT, kind);
        long(out, offset);
        long(out, bits);
    }
    for value in [
        0,
        image.bpp * 8,
        image.stride * image.bpp,
        image.width,
        image.height,
        image.pixels() as u32,
        1,
        1,
    ] {
        long(out, value.into());
    }
}

fn encoded(map: &Mapping, id: i64) -> Option<Vec<u8>> {
    if !TYPES.contains(&id) {
        return None;
    }
    let mut out = Vec::with_capacity(if id == 15 { 640 } else { 160 });
    token(&mut out, STANDARD.to_bytes(), id as u64);
    let i = map.image;
    match id {
        1 => long(&mut out, map.id),
        2 => string(&mut out, b"Bndroid"),
        3 => long(&mut out, i.width.into()),
        4 => long(&mut out, i.height.into()),
        5 => long(&mut out, 1),
        6 => int(&mut out, i.format),
        7 => {
            let code = match i.format {
                1 => b"AB24",
                2 => b"XB24",
                3 => b"BG24",
                4 => b"RG16",
                5 => b"AR24",
                _ => return None,
            };
            out.extend_from_slice(code);
        }
        8 | 11 => long(&mut out, 0), // linear, unprotected
        9 => long(&mut out, i.usage.into()),
        10 => long(&mut out, i.bytes() as u64),
        12 => token(&mut out, b"android.hardware.graphics.common.Compression", 0),
        13 => token(&mut out, b"android.hardware.graphics.common.Interlaced", 0),
        14 => token(
            &mut out,
            b"android.hardware.graphics.common.ChromaSiting",
            0,
        ),
        15 => plane(&mut out, i),
        16 => {
            long(&mut out, 1);
            for n in [0, 0, i.width, i.height] {
                int(&mut out, n);
            }
        }
        17 | 18 => int(
            &mut out,
            map.attribute((id - 17) as usize).load(Ordering::Acquire) as u32,
        ),
        23 => int(&mut out, i.stride),
        _ => return None,
    }
    Some(out)
}

pub(super) unsafe extern "C" fn get_standard(
    buffer: Buffer,
    id: i64,
    data: *mut c_void,
    len: usize,
) -> i32 {
    let entries = imports();
    let Some(index) = index(&entries, buffer) else {
        return -BAD_BUFFER;
    };
    let Some(bytes) = encoded(&entries[index], id) else {
        return -UNSUPPORTED;
    };
    if !data.is_null() && len >= bytes.len() {
        unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), data.cast(), bytes.len()) };
    }
    bytes.len() as i32
}

pub(super) unsafe extern "C" fn get(
    buffer: Buffer,
    key: Key,
    data: *mut c_void,
    len: usize,
) -> i32 {
    if !key.standard() {
        return -UNSUPPORTED;
    }
    unsafe { get_standard(buffer, key.value, data, len) }
}

pub(super) unsafe extern "C" fn set_standard(
    buffer: Buffer,
    id: i64,
    data: *const c_void,
    len: usize,
) -> Status {
    if !matches!(id, 17 | 18) {
        return UNSUPPORTED;
    }
    let mut prefix = Vec::with_capacity(80);
    token(&mut prefix, STANDARD.to_bytes(), id as u64);
    if data.is_null() || len != prefix.len() + 4 {
        return BAD_VALUE;
    }
    let input = unsafe { core::slice::from_raw_parts(data.cast::<u8>(), len) };
    let Some(value) = input.strip_prefix(prefix.as_slice()) else {
        return BAD_VALUE;
    };
    let value = i32::from_le_bytes(value.try_into().unwrap());
    if id == 18 && !(0..=3).contains(&value) {
        return BAD_VALUE;
    }
    let entries = imports();
    let Some(index) = index(&entries, buffer) else {
        return BAD_BUFFER;
    };
    entries[index]
        .attribute((id - 17) as usize)
        .store(value, Ordering::Release);
    OK
}

pub(super) unsafe extern "C" fn set(
    buffer: Buffer,
    key: Key,
    data: *const c_void,
    len: usize,
) -> Status {
    if !key.standard() {
        return UNSUPPORTED;
    }
    unsafe { set_standard(buffer, key.value, data, len) }
}

pub(super) type Dump = unsafe extern "C" fn(*mut c_void, Key, *const c_void, usize);
pub(super) type Begin = unsafe extern "C" fn(*mut c_void);

fn dump(mapping: &Mapping) -> Vec<(Key, Vec<u8>)> {
    LIST.iter()
        .filter_map(|d| encoded(mapping, d.key.value).map(|b| (d.key, b)))
        .collect()
}

fn report(items: Vec<(Key, Vec<u8>)>, emit: Dump, context: *mut c_void) {
    for (key, bytes) in items {
        unsafe { emit(context, key, bytes.as_ptr().cast(), bytes.len()) };
    }
}

pub(super) unsafe extern "C" fn dump_buffer(
    buffer: Buffer,
    emit: Dump,
    context: *mut c_void,
) -> Status {
    let entries = imports();
    let Some(index) = index(&entries, buffer) else {
        return BAD_BUFFER;
    };
    let items = dump(&entries[index]);
    drop(entries);
    report(items, emit, context);
    OK
}

pub(super) unsafe extern "C" fn dump_all(begin: Begin, emit: Dump, context: *mut c_void) -> Status {
    // Never call into framework code while holding the import table lock.
    let rows: Vec<_> = imports().iter().map(dump).collect();
    for row in rows {
        unsafe { begin(context) };
        report(row, emit, context);
    }
    OK
}
