//! Abstract AF_UNIX streams for one guest process generation. Names are
//! binary and length-qualified. Neither filesystem paths nor host sockets
//! are consulted. Only the binding socket owns a name; accepted children
//! retain a copy for getsockname even when their listener goes away.
use super::{Endpoint, Hub, IN, LocalKind, OUT, Object, VecDeque, messages::Credentials};
use alloc::vec::Vec;

const MAX_BACKLOG: usize = 32;

#[derive(Default)]
pub(super) struct State {
    owner: u64,
    local: Vec<u8>,
    remote: Vec<u8>,
    owns_name: bool,
    backlog: usize,
    pub(super) pending: VecDeque<u64>,
    listener: Credentials,
    pub(super) queued: bool,
}

fn copy(name: &[u8]) -> Result<Vec<u8>, i64> {
    if name.len() > 108 || (!name.is_empty() && name[0] != 0) {
        return Err(22);
    }
    let mut result = Vec::new();
    result.try_reserve_exact(name.len()).map_err(|_| 12)?;
    result.extend_from_slice(name);
    Ok(result)
}

impl State {
    pub(super) fn mask(&self) -> u32 {
        if self.backlog == 0 {
            return OUT | super::HUP;
        }
        if self.pending.is_empty() { 0 } else { IN }
    }
}

impl Hub {
    pub fn unix_stream(&mut self, owner: u64) -> Result<u64, i64> {
        if owner == 0 {
            return Err(22);
        }
        let mut endpoint = Endpoint::new(LocalKind::Stream, true)?;
        endpoint.named = Some(State {
            owner,
            ..Default::default()
        });
        let id = self.create(Object::Local(endpoint))?;
        self.stats.unix += 1;
        Ok(id)
    }

    fn unix_state(&self, id: u64) -> Result<&State, i64> {
        self.local(id)?.named.as_ref().ok_or(95)
    }
    fn unix_state_mut(&mut self, id: u64) -> Result<&mut State, i64> {
        self.local_mut(id)?.named.as_mut().ok_or(95)
    }
    pub fn unix_idle(&self, id: u64) -> Result<bool, i64> {
        Ok(self.unix_state(id)?.local.is_empty() && self.local(id)?.peer == 0)
    }
    pub fn unix_bind(&mut self, id: u64, name: &[u8]) -> Result<(), i64> {
        if !self.unix_idle(id)? || name.first() != Some(&0) {
            return Err(22);
        }
        let owner = self.unix_state(id)?.owner;
        let local = copy(name)?;
        if self.entries.iter().any(|e| matches!(&e.object,Object::Local(socket)
            if socket.named.as_ref().is_some_and(|s| s.owner==owner && s.owns_name && s.local==name))) {
            return Err(98);
        }
        let s = self.unix_state_mut(id)?;
        s.local = local;
        s.owns_name = true;
        Ok(())
    }
    pub fn unix_listening(&self, id: u64) -> Result<bool, i64> {
        Ok(self.unix_state(id)?.backlog != 0)
    }

    pub fn unix_listen(
        &mut self,
        id: u64,
        backlog: i32,
        credentials: Credentials,
    ) -> Result<(), i64> {
        if self.local(id)?.peer != 0 || !self.unix_state(id)?.owns_name {
            return Err(22);
        }
        let s = self.unix_state_mut(id)?;
        let size = (backlog as usize).clamp(1, MAX_BACKLOG);
        s.pending
            .try_reserve_exact(size.saturating_sub(s.pending.len()))
            .map_err(|_| 12)?;
        s.listener = credentials;
        s.backlog = size;
        Ok(())
    }

    pub fn unix_connect(
        &mut self,
        id: u64,
        dest: &[u8],
        credentials: Credentials,
    ) -> Result<(), i64> {
        let from = self.unix_state(id)?;
        if self.local(id)?.peer != 0 {
            return Err(106);
        }
        if from.backlog != 0 || dest.first() != Some(&0) || dest.len() > 108 {
            return Err(22);
        }
        let listener = self
            .entries
            .iter()
            .find_map(|e| {
                let Object::Local(endpoint) = &e.object else {
                    return None;
                };
                let listener = endpoint.named.as_ref()?;
                (listener.owner == from.owner
                    && listener.owns_name
                    && listener.local == dest
                    && listener.backlog > 0)
                    .then_some(e.id)
            })
            .ok_or(111)?;
        let server = self.unix_state(listener)?;
        if server.pending.len() >= server.backlog {
            return Err(11);
        }
        let identity = server.listener;
        let remote = copy(dest)?;
        let mut child = Endpoint::new(LocalKind::Stream, false)?;
        child.named = Some(State {
            owner: from.owner,
            local: copy(dest)?,
            remote: copy(&from.local)?,
            queued: true,
            ..Default::default()
        });
        child.messages.peer = credentials;
        child.messages.pass = self.local(listener)?.messages.pass;
        child.peer = id;
        let accepted = self.create(Object::Local(child))?;
        // Queue capacity and all allocations were committed above.
        let client = self.local_mut(id).unwrap();
        client.peer = accepted;
        client.messages.peer = identity;
        client.named.as_mut().unwrap().remote = remote;
        self.unix_state_mut(listener)
            .unwrap()
            .pending
            .push_back(accepted);
        self.stats.unix += 1;
        self.notify(listener, IN);
        self.notify(id, OUT);
        Ok(())
    }

    pub fn unix_pending(&self, id: u64) -> Result<Option<u64>, i64> {
        let s = self.unix_state(id)?;
        if s.backlog == 0 {
            return Err(22);
        }
        Ok(s.pending.front().copied())
    }
    pub fn unix_accept(&mut self, id: u64) -> Result<Option<u64>, i64> {
        let Some(pending) = self.unix_pending(id)? else {
            return Ok(None);
        };
        self.unix_state_mut(pending)?.queued = false;
        self.unix_state_mut(id).unwrap().pending.pop_front();
        Ok(Some(pending))
    }

    pub fn unix_address(&self, id: u64, peer: bool) -> Result<([u8; 110], usize), i64> {
        let s = self.unix_state(id)?;
        if peer && self.local(id)?.peer == 0 {
            return Err(107);
        }
        let name = if peer { &s.remote } else { &s.local };
        let mut data = [0; 110];
        data[0] = 1;
        data[2..2 + name.len()].copy_from_slice(name);
        Ok((data, 2 + name.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux_fd::FileRef;
    const NAME: &[u8] = b"\0abc\0z";
    const SERVER: Credentials = Credentials {
        pid: 4,
        uid: 10000,
        gid: 10000,
    };

    #[test]
    fn abstract_names_are_binary_scoped_and_reusable() {
        let mut hub = Hub::new();
        let a = hub.unix_stream(4).unwrap();
        let b = hub.unix_stream(4).unwrap();
        let c = hub.unix_stream((1 << 32) | 4).unwrap();
        assert_eq!(hub.unix_listen(a, 10, SERVER), Err(22));
        assert_eq!(hub.unix_bind(a, b"/tmp/a"), Err(22));
        assert_eq!(hub.unix_bind(a, &[0; 109]), Err(22));
        hub.unix_bind(a, NAME).unwrap();
        assert_eq!(hub.unix_bind(b, NAME), Err(98));
        assert_eq!(hub.unix_connect(b, NAME, SERVER), Err(111));
        hub.unix_listen(a, 1, SERVER).unwrap();
        assert_eq!(hub.unix_connect(c, NAME, SERVER), Err(111));
        hub.unix_bind(c, NAME).unwrap();
        hub.unix_bind(b, b"\0abc").unwrap();
        hub.close(a);
        hub.close(b);
        hub.close(c);
        assert_eq!(hub.stats().closed, 3);
        assert_eq!(hub.stats().live, 0);
    }

    #[test]
    fn streams_accept_data_before_accept_and_keep_credentials() {
        let mut hub = Hub::new();
        let a = hub.unix_stream(4).unwrap();
        let b = hub.unix_stream(4).unwrap();
        let c = hub.unix_stream(4).unwrap();
        hub.unix_bind(a, NAME).unwrap();
        hub.unix_listen(a, 1, SERVER).unwrap();
        assert_eq!(hub.unix_pending(a), Ok(None));
        assert_eq!(hub.mask_using(a, |_| 0), Ok(0));
        let client = Credentials { pid: 9, ..SERVER };
        hub.unix_connect(b, NAME, client).unwrap();
        assert_eq!(hub.mask_using(a, |_| 0), Ok(IN));
        assert_eq!(hub.unix_connect(c, NAME, client), Err(11));
        assert_eq!(hub.write_local(b, b"ready"), Ok(Some(5)));
        assert_eq!(hub.peer_credentials(b), Ok(SERVER));
        let peer = hub.unix_accept(a).unwrap().unwrap();
        assert_eq!(hub.mask_using(a, |_| 0), Ok(0));
        assert_eq!(hub.peer_credentials(peer), Ok(client));
        assert_eq!(hub.unix_address(peer, true).unwrap().1, 2);
        assert_eq!(
            &hub.unix_address(peer, false).unwrap().0[2..2 + NAME.len()],
            NAME
        );
        hub.close(a);
        hub.unix_bind(c, NAME).unwrap();
        let mut bytes = [0; 5];
        assert_eq!(hub.peek_local(peer, &mut bytes), Ok(Some(5)));
        assert_eq!(bytes, *b"ready");
        assert_eq!(hub.write_local(peer, b"!"), Ok(Some(1)));
        hub.close(c);
        hub.close(b);
        hub.close(peer);
        assert_eq!(hub.stats().closed, hub.stats().unix);
        assert_eq!(hub.stats().live, 0);
    }

    #[test]
    fn queued_streams_do_not_keep_file_rights_alive() {
        let mut h = Hub::new();
        let a = h.unix_stream(4).unwrap();
        let b = h.unix_stream(4).unwrap();
        h.unix_bind(a, NAME).unwrap();
        h.unix_listen(a, 4, SERVER).unwrap();
        h.unix_connect(b, NAME, SERVER).unwrap();
        let mut rights = alloc::vec![FileRef::try_memory(b"plane", 0).unwrap()];
        assert_eq!(h.write_message(b, b"1", SERVER, &mut rights), Err(95));
        assert_eq!(rights.len(), 1);
        h.close(a);
        assert_eq!(h.stats().live, 1);
        assert_eq!(h.peek_local(b, &mut [0; 1]), Ok(Some(0)));
        h.close(b);
    }
}
