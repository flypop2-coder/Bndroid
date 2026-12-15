use super::*;

impl Session {
    pub(super) fn control(
        &mut self,
        observer: Class,
        Query { code, p, out, pkg }: Query<'_>,
    ) -> Result {
        let owner = &pkg.id.name;
        if matches!(code, CONTROL_REGISTER | CONTROL_UNREGISTER) {
            if code == CONTROL_REGISTER && p.name()? != *owner {
                return out.status(Security);
            }
            let client = p.object()?;
            p.finish()?;
            self.observers.retain(|c| *c != client && c.alive());
            if code == CONTROL_REGISTER {
                if !client.remote() || client.associate(observer).is_err() {
                    return out.status(Security);
                }
                if self.observers.len() >= MAX_OBSERVERS {
                    return out.status(IllegalState);
                }
                self.observers.push(client);
            }
            return out.success();
        }
        if let Some(action) = command(code) {
            if p.name()? != *owner {
                return out.status(Security);
            }
            let at = p.pos();
            match code {
                CONTROL_SEEK | CONTROL_SKIP => {
                    p.long()?;
                }
                CONTROL_COMMAND | CONTROL_CUSTOM => {
                    p.name()?;
                    wire::bundle(p)?;
                    if code == CONTROL_COMMAND && bit(p)? {
                        p.object()?;
                    }
                }
                _ => (),
            }
            p.finish()?;
            let (pid, uid) = (calling_pid(), calling_uid());
            self.callback.oneway(action, |request| {
                request.put_name(owner)?;
                request.put_int(pid)?;
                request.put_int(uid as i32)?;
                if p.pos() > at {
                    request.append(p, at, p.pos() - at)?;
                }
                Ok(())
            })?;
            return out.success();
        }
        p.finish()?;
        match code {
            CONTROL_LAUNCH => return wire::optional(out, &self.launch),
            CONTROL_METADATA => return wire::optional(out, &self.metadata),
            CONTROL_STATE => return wire::optional(out, &self.state),
            CONTROL_QUEUE => return wire::optional(out, &self.queue),
            CONTROL_TITLE => return wire::optional(out, &self.title),
            CONTROL_EXTRAS => return wire::optional(out, &self.extras),
            CONTROL_PACKAGE | CONTROL_TAG | CONTROL_INFO | CONTROL_FLAGS | CONTROL_RATING
            | CONTROL_VOLUME => (),
            _ => return Err(UNKNOWN),
        }
        out.success()?;
        match code {
            CONTROL_PACKAGE => out.put_name(owner),
            CONTROL_TAG => out.put_name(&self.tag),
            CONTROL_INFO => out.copy(&self.info),
            CONTROL_FLAGS => out.put_long(i64::from(self.flags)),
            CONTROL_RATING => out.put_int(self.rating),
            CONTROL_VOLUME => self.volume(out),
            _ => Err(UNKNOWN),
        }
    }

    fn volume(&self, out: &mut Parcel) -> Result {
        // PlaybackInfo for the virtual music stream. Match the local audio
        // service, including its default USAGE_MEDIA attributes.
        for word in [1, 1, 2, 15, 15] {
            out.put_int(word)?;
        }
        out.put_name("android.media.AudioAttributes")?;
        if let Some(attrs) = &self.attributes {
            out.copy(attrs)?;
        } else {
            for word in [1, 0, -1, 0, 0, 0, -1977] {
                out.put_int(word)?;
            }
        }
        out.put_string(None)
    }
}

fn command(code: u32) -> Option<u32> {
    Some(match code {
        CONTROL_PREPARE => TRANSPORT_PREPARE,
        CONTROL_PLAY => TRANSPORT_PLAY,
        CONTROL_PAUSE => TRANSPORT_PAUSE,
        CONTROL_STOP => TRANSPORT_STOP,
        CONTROL_PREVIOUS => TRANSPORT_PREVIOUS,
        CONTROL_NEXT => TRANSPORT_NEXT,
        CONTROL_FORWARD => TRANSPORT_FORWARD,
        CONTROL_REWIND => TRANSPORT_REWIND,
        CONTROL_SEEK => TRANSPORT_SEEK,
        CONTROL_SKIP => TRANSPORT_SKIP,
        CONTROL_COMMAND => TRANSPORT_COMMAND,
        CONTROL_CUSTOM => TRANSPORT_CUSTOM,
        _ => return None,
    })
}
