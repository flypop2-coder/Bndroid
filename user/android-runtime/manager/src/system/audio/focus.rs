//! Focus arbitration is local to this application. Temporary owners return
//! playback to the previous listener when they abandon their request.
use super::*;

struct Client {
    token: Handle,
    dispatcher: Option<Handle>,
    id: String,
    gain: i32,
    pause_on_duck: bool,
}

impl Client {
    fn change(&self, change: i32) {
        if let Some(dispatcher) = &self.dispatcher {
            let _ = dispatcher.oneway(FOCUS_CHANGE, |p| {
                p.put_int(change)?;
                p.put_name(&self.id)
            });
        }
    }
}
pub(super) struct Focus {
    class: Class,
    stack: Vec<Client>,
}
impl Focus {
    pub(super) fn new() -> Result<Self> {
        Ok(Self {
            class: Class::define(c"android.media.IAudioFocusDispatcher")?,
            stack: Vec::new(),
        })
    }
    fn remove(&mut self, id: &str, resume: bool) {
        let top = self.stack.last().is_some_and(|c| c.id == id);
        self.stack.retain(|c| c.id != id);
        if top
            && resume
            && let Some(next) = self.stack.last()
        {
            next.change(1);
        }
    }
    pub(super) fn query(&mut self, Query { code, p, out, pkg }: Query<'_>) -> Result {
        self.stack.retain(|c| c.token.alive());
        match code {
            AUDIO_CURRENT => {
                p.finish()?;
                return answer(out, self.stack.last().map_or(0, |c| c.gain));
            }
            AUDIO_FORGET => {
                let id = p.name()?;
                p.finish()?;
                self.remove(&id, false);
                return out.success();
            }
            AUDIO_ABANDON => {
                let observer = p.binder()?;
                let id = p.name()?;
                if bit(p)? {
                    attributes(p)?;
                }
                if !owner(p, pkg)
                    || self
                        .stack
                        .iter()
                        .any(|c| c.id == id && c.dispatcher != observer)
                {
                    return out.status(Security);
                }
                p.finish()?;
                self.remove(&id, true);
                return answer(out, 1);
            }
            AUDIO_FOCUS => (),
            _ => return Err(UNKNOWN),
        }
        p.expect(1)?;
        attributes(p)?;
        let gain = bounded(p, 1, 4)?;
        let token = p.object()?;
        let dispatcher = p.binder()?;
        let id = p.name()?;
        if !owner(p, pkg) || !token.remote() {
            return out.status(Security);
        }
        p.optional()?;
        let flags = p.int()?;
        let policy = p.binder()?;
        let _sdk = p.int()?;
        p.finish()?;
        // No global focus locks or external policy delegates.
        if flags & !3 != 0
            || policy.is_some()
            || dispatcher
                .as_ref()
                .is_some_and(|d| !d.remote() || d.associate(self.class).is_err())
            || (gain != 1 && self.stack.len() >= 16 && !self.stack.iter().any(|c| c.id == id))
        {
            return answer(out, 0);
        }
        let top = self.stack.last().is_some_and(|c| c.id == id);
        self.remove(&id, false);
        if gain == 1 {
            for old in self.stack.drain(..) {
                old.change(-1);
            }
        } else if !top && let Some(old) = self.stack.last() {
            old.change(if gain == 3 && !old.pause_on_duck {
                -3
            } else {
                -2
            });
        }
        self.stack.push(Client {
            token,
            dispatcher,
            id,
            gain,
            pause_on_duck: flags & 2 != 0,
        });
        println!("APK_AUDIO_FOCUS gain={gain} live={}", self.stack.len());
        answer(out, 1)
    }
}
