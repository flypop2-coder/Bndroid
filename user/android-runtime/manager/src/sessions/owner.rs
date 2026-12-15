use super::*;
impl Sessions {
    pub(super) fn owner(&mut self, id: u64, Query { code, p, out, pkg }: Query<'_>) -> Result {
        let Some(at) = self.entries.iter().position(|e| e.owner.id() == id) else {
            // The app may still hold its old owner handle during onDestroy.
            // Drop trailing state publications. They cannot affect any
            // live session or bring back a released controller.
            return match code {
                SESSION_STATE | SESSION_METADATA | SESSION_EXTRAS | SESSION_TITLE
                | SESSION_RESET | SESSION_DESTROY | SESSION_ACTIVE | SESSION_LAUNCH
                | SESSION_BUTTON | SESSION_FLAGS | SESSION_EVENT => {
                    p.seek(p.size())?;
                    out.success()
                }
                _ => out.status(IllegalState),
            };
        };
        let session = &mut self.entries[at];
        match code {
            SESSION_CONTROLLER => {
                p.finish()?;
                out.success()?;
                return out.put_binder(Some(&session.controller));
            }
            SESSION_DESTROY => {
                p.finish()?;
                self.entries.swap_remove(at).notify(PLAYER_DESTROY, None);
                println!("APK_MEDIA_SESSION_DESTROY live={}", self.entries.len());
            }
            SESSION_FLAGS => {
                let flags = p.int()?;
                p.finish()?;
                if flags & !7 != 0 {
                    return out.status(Security);
                }
                session.flags = flags;
            }
            SESSION_ACTIVE => {
                let active = bit(p)?;
                p.finish()?;
                session.active = active;
                println!("APK_MEDIA_SESSION_ACTIVE active={}", u8::from(active));
            }
            SESSION_RATING => {
                let rating = bounded(p, 0, 6)?;
                p.finish()?;
                session.rating = rating;
            }
            SESSION_BUTTON | SESSION_LAUNCH | SESSION_RECEIVER => {
                let start = p.pos();
                if bit(p)? {
                    if code == SESSION_RECEIVER {
                        if p.name()? != pkg.id.name {
                            return out.status(Security);
                        }
                        p.name()?;
                    } else {
                        p.object()?;
                    }
                }
                p.finish()?;
                let data = Some(p.slice(start, p.pos() - start)?);
                if code == SESSION_LAUNCH {
                    session.launch = data;
                } else {
                    session.button = data;
                }
            }
            SESSION_LOCAL => {
                let start = p.pos();
                p.expect(1)?;
                crate::system::attributes(p)?;
                p.finish()?;
                session.attributes = Some(p.slice(start + 4, p.pos() - start - 4)?);
            }
            SESSION_STATE => {
                let data = wire::value(p, 128 * 1024)?;
                session.notify(PLAYER_STATE, Some(&data));
                session.state = Some(data);
            }
            SESSION_METADATA => {
                let data = wire::metadata(p)?;
                session.notify(PLAYER_METADATA, Some(&data));
                session.metadata = Some(data);
            }
            SESSION_EXTRAS => {
                let data = wire::bundle(p)?;
                p.finish()?;
                session.notify(PLAYER_EXTRAS, Some(&data));
                session.extras = Some(data);
            }
            SESSION_TITLE => {
                let data = wire::value(p, 8192)?;
                session.notify(PLAYER_TITLE, Some(&data));
                session.title = Some(data);
            }
            SESSION_QUEUE => {
                p.finish()?;
                let token = self.queue.open()?;
                out.success()?;
                out.put_binder(Some(&token))?;
                session.pending = Some(queue::Transfer::new(token));
                return Ok(());
            }
            SESSION_RESET => {
                p.finish()?;
                session.pending = None;
                session.queue = None;
                let mut data = Frame::new()?;
                data.put_int(0)?;
                session.notify(PLAYER_QUEUE, Some(&data));
            }
            SESSION_EVENT => {
                let event = p.name()?;
                let extras = wire::bundle(p)?;
                p.finish()?;
                let mut data = Frame::new()?;
                data.put_name(&event)?;
                data.copy(&extras)?;
                session.notify(PLAYER_EVENT, Some(&data));
            }
            _ => return Err(UNKNOWN),
        }
        out.success()
    }
}
