//! MediaSession hands its owner a single-use ParcelableListBinder.
//! Decode each complete QueueItem before repacking the flat bodies into a
//! ParceledListSlice. Publish atomically, including across chunk boundaries.
use super::*;

const ITEM: &str = "android.media.session.MediaSession$QueueItem";
const MAX_ITEMS: i32 = 512;
const MAX_BYTES: i32 = 192 * 1024;

pub(super) struct Transfer {
    token: Handle,
    remaining: Option<i32>,
    data: Option<Frame>,
}

impl Transfer {
    pub(super) fn new(token: Handle) -> Self {
        Self {
            token,
            remaining: None,
            data: None,
        }
    }

    fn append(&mut self, p: &Parcel) -> Result<Option<Frame>> {
        check((4..=MAX_BYTES).contains(&p.remaining()))?;
        // A flat queue cannot keep file descriptors or capabilities alive.
        let bytes = p.flat(p.pos(), p.remaining())?;
        let input = Frame::from_flat(&bytes)?;
        input.seek(0)?;
        let p = &*input;
        let mut left = match self.remaining {
            Some(left) => left,
            None => {
                let count = bounded(p, 0, MAX_ITEMS)?;
                let mut list = Frame::new()?;
                list.put_int(1)?; // present, even when the queue is empty
                list.put_int(count)?;
                if count > 0 {
                    list.put_name(ITEM)?;
                }
                self.data = Some(list);
                count
            }
        };
        let list = self.data.as_mut().ok_or(BAD_VALUE)?;
        let before = left;
        while left > 0 {
            if !bit(p)? {
                check(left < before)?;
                p.finish()?;
                self.remaining = Some(left);
                return Ok(None);
            }
            check(p.name()? == ITEM)?;
            let start = p.pos();
            item(p)?;
            let length = p.pos() - start;
            check(list.size() <= MAX_BYTES - 4 - length)?;
            list.put_int(1)?;
            list.append(p, start, length)?;
            left -= 1;
        }
        p.finish()?;
        Ok(self.data.take())
    }
}

// TextUtils writes plain CharSequences as marker 1 then a UTF-8 String8.
// Bound both the length and the aligned terminator before advancing.
fn string8(p: &Parcel) -> Result {
    let size = bounded(p, -1, 16 * 1024)?;
    if size >= 0 {
        let len = (size + 4) & !3;
        check(len <= p.remaining())?;
        p.seek(p.pos() + len - 4)?;
        let tail = p.int()?.to_le_bytes();
        check(tail[size as usize % 4] == 0)?;
    }
    Ok(())
}

fn uri(p: &Parcel) -> Result {
    let kind = match p.read_string(64)?.as_deref() {
        None => return Ok(()),
        Some("android.net.Uri$StringUri") => 1,
        Some("android.net.Uri$OpaqueUri") => 2,
        Some("android.net.Uri$HierarchicalUri") => 3,
        _ => return Err(BAD_VALUE),
    };
    p.expect(kind)?;
    string8(p)
}

fn item(p: &Parcel) -> Result {
    p.read_string(16 * 1024)?; // media id
    for _ in 0..3 {
        p.expect(1)?; // no unsupported span payloads
        string8(p)?;
    }
    p.expect(-1)?; // no embedded bitmaps
    uri(p)?;
    let start = p.pos();
    if p.int()? != -1 {
        p.seek(start)?;
        wire::bundle_body(p, 64 * 1024)?;
    }
    uri(p)?;
    check(p.long()? != -1)
}

impl Sessions {
    pub(super) fn accept_queue(&mut self, id: u64, Query { code, p, .. }: Query<'_>) -> Result {
        if code != 1 {
            return Err(UNKNOWN);
        }
        let session = self
            .entries
            .iter_mut()
            .find(|entry| {
                entry
                    .pending
                    .as_ref()
                    .is_some_and(|work| work.token.id() == id)
            })
            .ok_or(DEAD)?;
        let mut transfer = session.pending.take().ok_or(DEAD)?;
        match transfer.append(p) {
            Ok(Some(data)) => {
                session.notify(PLAYER_QUEUE, Some(&data));
                session.queue = Some(data);
                println!("APK_MEDIA_QUEUE_COMMIT");
            }
            Ok(None) => session.pending = Some(transfer),
            Err(code) => {
                // This raw transaction has no AIDL reply. Unsupported
                // metadata must not corrupt the previous queue or raise
                // an uncaught ParcelFormatException in the media app.
                eprintln!(
                    "APK_MEDIA_QUEUE_REJECTED status={code} bytes={}",
                    p.remaining()
                );
                return Err(UNKNOWN);
            }
        }
        Ok(())
    }
}
