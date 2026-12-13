//! Process-private listeners only accept exact loopback peers. The optional
//! bridge handles outbound connections under a separate boot grant.
use super::{Endpoint, Hub, IN, LOCAL_CAPACITY, LocalKind, OUT, Object, VecDeque};

pub const IPV4: u16 = 2;
pub const IPV6: u16 = 10;
const MAX_BACKLOG: usize = 16;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum Host {
    Any,
    V4,
    V6,
    #[cfg(feature = "apk-tcp")]
    Bridge([u8; 4]),
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct Address {
    host: Host,
    port: u16,
}

impl Address {
    pub fn decode(data: &[u8], domain: u16) -> Result<Self, i64> {
        let family = data.get(..2).ok_or(22)?;
        if family != domain.to_le_bytes() {
            return Err(97);
        }
        let host = match domain {
            IPV4 if data.len() >= 16 => match data[4..8] {
                [0, 0, 0, 0] => Host::Any,
                [127, 0, 0, 1] => Host::V4,
                _ => return Err(101),
            },
            IPV6 if data.len() >= 28 => {
                let ip = &data[8..24];
                if data[24..28] != [0; 4] {
                    return Err(99);
                }
                if ip == [0; 16] {
                    Host::Any
                } else if ip[..15] == [0; 15] && ip[15] == 1 {
                    Host::V6
                } else if ip[..10] == [0; 10] && ip[10..] == [255, 255, 127, 0, 0, 1] {
                    Host::V4
                } else {
                    return Err(101);
                }
            }
            _ => return Err(22),
        };
        Ok(Self {
            host,
            port: u16::from_be_bytes([data[2], data[3]]),
        })
    }

    pub fn encode(self, domain: u16) -> ([u8; 28], usize) {
        let mut bytes = [0; 28];
        bytes[..2].copy_from_slice(&domain.to_le_bytes());
        bytes[2..4].copy_from_slice(&self.port.to_be_bytes());
        match (domain, self.host) {
            (IPV4, Host::V4) => bytes[4..8].copy_from_slice(&[127, 0, 0, 1]),
            (IPV6, Host::V4) => bytes[18..24].copy_from_slice(&[255, 255, 127, 0, 0, 1]),
            (IPV6, Host::V6) => bytes[23] = 1,
            #[cfg(feature = "apk-tcp")]
            (IPV4, Host::Bridge(ip)) => bytes[4..8].copy_from_slice(&ip),
            #[cfg(feature = "apk-tcp")]
            (IPV6, Host::Bridge(ip)) => {
                bytes[18..20].fill(255);
                bytes[20..24].copy_from_slice(&ip);
            }
            _ => {}
        }
        (bytes, if domain == IPV4 { 16 } else { 28 })
    }
}

#[derive(Copy, Clone, Default)]
struct Options {
    reuse: bool,
    keepalive: bool,
    nodelay: bool,
    v6only: bool,
    #[cfg(feature = "apk-tcp")]
    network: u32,
}

pub(super) struct State {
    owner: u64,
    domain: u16,
    local: Address,
    remote: Option<Address>,
    options: Options,
    backlog: usize,
    #[cfg(feature = "apk-tcp")]
    pub(super) link: Option<u64>,
    // A listener owns these hub entries until accept transfers one into
    // a PollFile. No reference back to the listener is retained.
    pub(super) pending: VecDeque<u64>,
}
impl State {
    fn new(owner: u64, domain: u16) -> Self {
        Self {
            owner,
            domain,
            local: Address {
                host: Host::Any,
                port: 0,
            },
            remote: None,
            options: Options::default(),
            backlog: 0,
            #[cfg(feature = "apk-tcp")]
            link: None,
            pending: VecDeque::new(),
        }
    }
    fn accepts(&self, host: Host) -> bool {
        (self.local.host == Host::Any || self.local.host == host)
            && match host {
                Host::Any => true,
                #[cfg(feature = "apk-tcp")]
                Host::Bridge(_) => false,
                Host::V4 => !self.options.v6only,
                Host::V6 => self.domain == IPV6,
            }
    }
    pub(super) fn connected(&self) -> bool {
        self.remote.is_some()
    }
    pub(super) fn unconnected_mask(&self) -> u32 {
        if self.backlog == 0 {
            OUT | super::HUP
        } else if self.pending.is_empty() {
            0
        } else {
            IN
        }
    }
}

impl Endpoint {
    fn inet(state: State) -> Result<Self, i64> {
        let mut socket = Self::new(LocalKind::Tcp, false)?;
        socket.inet = Some(state);
        Ok(socket)
    }
}

impl Hub {
    fn inet(&self, id: u64) -> Result<&State, i64> {
        self.local(id)?.inet.as_ref().ok_or(88)
    }
    fn inet_mut(&mut self, id: u64) -> Result<&mut State, i64> {
        self.local_mut(id)?.inet.as_mut().ok_or(88)
    }
    pub fn tcp(&mut self, owner: u64, domain: u16) -> Result<u64, i64> {
        if owner == 0 || !matches!(domain, IPV4 | IPV6) {
            return Err(22);
        }
        let endpoint = Endpoint::inet(State::new(owner, domain))?;
        let id = self.create(Object::Local(endpoint))?;
        self.stats.tcp += 1;
        Ok(id)
    }
    pub fn tcp_domain(&self, id: u64) -> Result<u16, i64> {
        Ok(self.inet(id)?.domain)
    }
    pub fn tcp_address(&self, id: u64, peer: bool) -> Result<([u8; 28], usize), i64> {
        let s = self.inet(id)?;
        #[cfg(feature = "apk-tcp")]
        if peer && s.link.is_some() && self.bridge_connected(id) != Ok(true) {
            return Err(107);
        }
        let addr = if peer { s.remote.ok_or(107)? } else { s.local };
        Ok(addr.encode(s.domain))
    }
    #[cfg(feature = "apk-tcp")]
    pub(super) fn route(&mut self, id: u64, ip: [u8; 4], port: u16) -> Result<(), i64> {
        let client = self.inet(id)?;
        if client.connected() {
            return Err(106);
        }
        if client.backlog != 0 {
            return Err(22);
        }
        if client.local.host != Host::Any || client.options.v6only {
            return Err(101);
        }
        if client.local.port == 0 {
            self.tcp_bind(id, client.local)?;
        }
        let client = self.inet_mut(id)?;
        client.link = Some(id);
        client.local.host = Host::Bridge([10, 0, 2, 15]);
        client.remote = Some(Address {
            host: Host::Bridge(ip),
            port,
        });
        Ok(())
    }
    #[cfg(feature = "apk-tcp")]
    pub fn bind_network(&mut self, id: u64, network: u32) -> Result<(), i64> {
        if network != 0
            && (network != crate::linux_fwmark::NETWORK
                || self.bridge_routes().entries().is_empty())
        {
            return Err(64);
        }
        let socket = self.inet_mut(id)?;
        if socket.connected() || socket.backlog != 0 {
            return Err(106);
        }
        socket.options.network = network;
        Ok(())
    }
    pub fn tcp_option(
        &mut self,
        id: u64,
        level: u64,
        option: u64,
        set: Option<i32>,
    ) -> Result<i32, i64> {
        #[cfg(feature = "apk-tcp")]
        if set.is_none() && level == 1 && option == 4 && self.inet(id)?.link.is_some() {
            return self.bridge.take_error(id);
        }
        let s = self.inet_mut(id)?;
        if set.is_none() {
            let value = match (level, option) {
                (1, 3) => Some(1), // SOCK_STREAM
                (1, 4) => Some(0), // no deferred errors
                (1, 7 | 8) => Some(LOCAL_CAPACITY as i32),
                (1, 30) => Some(i32::from(s.backlog > 0)),
                #[cfg(feature = "apk-tcp")]
                (1, 36) => Some(s.options.network as i32), // SO_MARK
                (1, 38) => Some(6),
                (1, 39) => Some(i32::from(s.domain)),
                _ => None,
            };
            if let Some(value) = value {
                return Ok(value);
            }
        }
        let current = match (level, option) {
            (1, 2) => &mut s.options.reuse,
            (1, 9) => &mut s.options.keepalive,
            (6, 1) => &mut s.options.nodelay,
            (41, 26) if s.domain == IPV6 => {
                if set.is_some() && s.local.port != 0 {
                    return Err(22);
                }
                &mut s.options.v6only
            }
            _ => return Err(92),
        };
        if let Some(value) = set {
            *current = value != 0;
        }
        Ok(i32::from(*current))
    }

    pub fn tcp_bind(&mut self, id: u64, mut address: Address) -> Result<(), i64> {
        let s = self.inet(id)?;
        if s.local.port != 0 || !s.accepts(address.host) {
            return Err(22);
        }
        if (1..1024).contains(&address.port) {
            return Err(13);
        }
        // One port per process, including explicit client binds. Ephemeral
        // search is bounded by the number of allocated poll objects.
        let taken = |port| {
            self.entries.iter().any(|entry| {
                if let Object::Local(ref socket) = entry.object
                    && let Some(ref other) = socket.inet
                {
                    other.owner == s.owner && other.local.port == port
                } else {
                    false
                }
            })
        };
        if address.port == 0 {
            address.port = (49152..)
                .take(super::MAX_OBJECTS + 1)
                .find(|&candidate| !taken(candidate))
                .ok_or(98)?;
        } else if taken(address.port) {
            return Err(98);
        }
        self.inet_mut(id)?.local = address;
        Ok(())
    }

    pub fn tcp_listen(&mut self, id: u64, backlog: i32) -> Result<(), i64> {
        let socket = self.inet(id)?;
        if socket.connected() {
            return Err(22);
        }
        if socket.local.port == 0 {
            self.tcp_bind(id, socket.local)?;
        }
        let size = (backlog as usize).clamp(1, MAX_BACKLOG);
        let socket = self.inet_mut(id)?;
        socket
            .pending
            .try_reserve_exact(size.saturating_sub(socket.pending.len()))
            .map_err(|_| 12)?;
        socket.backlog = size;
        Ok(())
    }

    pub fn tcp_connect(&mut self, id: u64, dest: Address) -> Result<(), i64> {
        let client = self.inet(id)?;
        if client.connected() {
            return Err(106);
        }
        if client.backlog > 0 {
            return Err(22);
        }
        if dest.host == Host::Any || !client.accepts(dest.host) {
            return Err(101);
        }
        let listener_id = self
            .entries
            .iter()
            .find_map(|entry| {
                let Object::Local(ref endpoint) = entry.object else {
                    return None;
                };
                let listener = endpoint.inet.as_ref()?;
                (listener.owner == client.owner
                    && listener.local.port == dest.port
                    && listener.backlog > 0
                    && listener.accepts(dest.host))
                .then_some(entry.id)
            })
            .ok_or(111)?;
        let server = self.inet(listener_id)?;
        if server.pending.len() >= server.backlog {
            return Err(111);
        }
        let mut accepted = State::new(server.owner, server.domain);
        accepted.options = server.options;
        accepted.local = dest;
        if client.local.port == 0 {
            self.tcp_bind(
                id,
                Address {
                    host: dest.host,
                    port: 0,
                },
            )?;
        }
        let source = Address {
            host: dest.host,
            port: self.inet(id)?.local.port,
        };
        accepted.remote = Some(source);
        let mut peer = Endpoint::inet(accepted)?;
        peer.peer = id;
        let peer_id = self.create(Object::Local(peer))?;
        // No fallible operations after publishing the new endpoint.
        let client = self.local_mut(id).unwrap();
        client.peer = peer_id;
        let state = client.inet.as_mut().unwrap();
        state.local = source;
        state.remote = Some(dest);
        self.inet_mut(listener_id)
            .unwrap()
            .pending
            .push_back(peer_id);
        self.stats.tcp += 1;
        self.stats.connects += 1;
        self.notify(listener_id, IN);
        self.notify(id, OUT);
        Ok(())
    }
    pub fn tcp_pending(&self, id: u64) -> Result<Option<u64>, i64> {
        let s = self.inet(id)?;
        if s.backlog == 0 {
            return Err(22);
        }
        Ok(s.pending.front().copied())
    }
    pub fn tcp_accept(&mut self, id: u64) -> Result<Option<u64>, i64> {
        let Some(pending) = self.tcp_pending(id)? else {
            return Ok(None);
        };
        self.inet_mut(id)?.pending.pop_front();
        self.stats.accepts += 1;
        Ok(Some(pending))
    }
}
