//! Android's legacy MediaRouter discovers local speaker routes through
//! AudioService and remote routes through IMediaRouterService. The guest
//! has no external displays or cast providers.
use super::*;

struct Client {
    binder: Handle,
    group: Option<String>,
    types: i32,
    scanning: bool,
    selected: Option<String>,
}

pub struct Routes {
    class: Class,
    clients: Vec<Client>,
}
impl Routes {
    pub fn new() -> Result<Self> {
        Ok(Self {
            class: Class::define(c"android.media.IMediaRouterClient")?,
            clients: Vec::new(),
        })
    }
    pub fn query(&mut self, Query { code, p, out, pkg }: Query<'_>, playing: bool) -> Result {
        if !matches!(
            code,
            ROUTER_REGISTER
                | ROUTER_UNREGISTER
                | ROUTER_GROUP
                | ROUTER_STATE
                | ROUTER_PLAYBACK
                | ROUTER_DISCOVERY
                | ROUTER_SELECTED
        ) {
            return Err(UNKNOWN);
        }
        let binder = p.object()?;
        let index = self.clients.iter().position(|c| c.binder == binder);
        if code == ROUTER_REGISTER {
            if !owner(p, pkg)
                || !matches!(p.int()?, 0 | -2 | -3)
                || !p.end()
                || !binder.remote()
                || binder.associate(self.class).is_err()
            {
                return out.status(Security);
            }
            if index.is_none() {
                if self.clients.len() >= 8 {
                    return out.status(IllegalState);
                }
                self.clients.push(Client {
                    binder,
                    group: None,
                    types: 0,
                    scanning: false,
                    selected: None,
                });
                println!("APK_MEDIA_ROUTER_REGISTER live={}", self.clients.len());
            }
            return out.success();
        }
        let Some(i) = index else {
            return out.status(Security);
        };
        match code {
            ROUTER_UNREGISTER => {
                p.finish()?;
                self.clients.remove(i);
                println!("APK_MEDIA_ROUTER_UNREGISTER live={}", self.clients.len());
            }
            ROUTER_GROUP => {
                let group = p.read_string(256)?;
                p.finish()?;
                self.clients[i].group = group;
            }
            ROUTER_STATE => {
                p.finish()?;
                // MediaRouterClientState is a typed list of remote routes.
                return empty(out);
            }
            ROUTER_PLAYBACK => {
                p.finish()?;
                return answer(out, i32::from(playing));
            }
            ROUTER_DISCOVERY => {
                let types = p.int()?;
                let scanning = bit(p)?;
                p.finish()?;
                self.clients[i].types = types;
                self.clients[i].scanning = scanning;
            }
            ROUTER_SELECTED => {
                let route = p.read_string(512)?;
                let _explicit = bit(p)?;
                p.finish()?;
                self.clients[i].selected = route;
            }
            _ => unreachable!(),
        }
        out.success()
    }
}
