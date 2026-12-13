//! Outbound stream transport. The guest receives virtual IPv4 endpoints
//! at boot. Only the host broker knows their actual service addresses.
//! Open-description IDs are never reused, even after a descriptor is closed.
use super::inet::{IPV4, IPV6};
use super::{ERR, Endpoint, HUP, Hub, IN, LOCAL_CAPACITY, OUT, RDHUP, VecDeque};
use crate::linux_dns::{MAX_ROUTES, Routes};
use alloc::vec::Vec;

pub const HEADER: usize = 16;
pub const PAYLOAD: usize = 4080;
pub const FRAME: usize = HEADER + PAYLOAD;
const LIMIT: usize = 8;
const OPEN: u8 = 1;
const CONNECTED: u8 = 2;
const DATA: u8 = 3;
const CREDIT: u8 = 4;
const FIN: u8 = 5;
const CLOSE: u8 = 6;
const ERROR: u8 = 7;

#[derive(Default, Debug, Clone, Copy)]
pub struct Counters {
    pub attempts: u64,
    pub connected: u64,
    pub failed: u64,
    pub sent: u64,
    pub received: u64,
    pub closed: u64,
}
pub struct Bridge {
    routes: Routes<'static>,
    totals: [Counters; MAX_ROUTES],
    streams: Vec<Stream>,
    cursor: usize,
}
struct Stream {
    id: u64,
    route: usize,
    opening: bool,
    connected: bool,
    closing: bool,
    error: i32,
    failed: bool,
    incoming: usize,
    credit: usize,
    output: VecDeque<u8>,
    read_eof: bool,
    finish: bool,
    fin_sent: bool,
}

impl Endpoint {
    pub(super) fn link(&self) -> Option<u64> {
        self.inet.as_ref()?.link
    }
}

impl Bridge {
    pub(crate) const fn new() -> Self {
        Self {
            routes: Routes::empty(),
            streams: Vec::new(),
            cursor: 0,
            totals: [Counters {
                attempts: 0,
                connected: 0,
                failed: 0,
                sent: 0,
                received: 0,
                closed: 0,
            }; MAX_ROUTES],
        }
    }
    fn stream(&self, id: u64) -> Result<&Stream, i64> {
        self.streams.iter().find(|s| s.id == id).ok_or(107)
    }
    fn stream_mut(&mut self, id: u64) -> Result<&mut Stream, i64> {
        self.streams.iter_mut().find(|s| s.id == id).ok_or(107)
    }
    pub(super) fn mask(&self, id: u64, s: &Endpoint) -> u32 {
        let Ok(link) = self.stream(id) else {
            return ERR | HUP;
        };
        if link.failed {
            return OUT | IN | HUP | RDHUP | if link.error != 0 { ERR } else { 0 };
        }
        if !link.connected {
            return 0;
        }
        let mut flags = 0;
        if !s.bytes.is_empty() {
            flags |= IN;
        }
        if link.read_eof || s.shut_read {
            flags |= IN | RDHUP;
        }
        if link.finish || link.output.len() < LOCAL_CAPACITY {
            flags |= OUT;
        }
        if flags & RDHUP != 0 && link.finish {
            flags |= HUP;
        }
        flags
    }
    pub(super) fn readable(&self, id: u64, s: &Endpoint) -> Result<bool, i64> {
        let link = self.stream(id)?;
        if !s.bytes.is_empty() || s.shut_read {
            return Ok(true);
        }
        if link.failed && link.error != 0 {
            return Err(link.error.into());
        }
        Ok(link.read_eof || link.failed)
    }
    pub(super) fn writable(&self, id: u64) -> Result<bool, i64> {
        let link = self.stream(id)?;
        if link.failed || link.finish {
            return Err(32);
        }
        Ok(link.connected && link.output.len() < LOCAL_CAPACITY)
    }
    pub(super) fn write(&mut self, id: u64, data: &[u8]) -> Result<usize, i64> {
        let s = self.stream_mut(id)?;
        let n = data.len().min(LOCAL_CAPACITY - s.output.len());
        s.output.extend(&data[..n]);
        Ok(n)
    }
    pub(super) fn take_error(&mut self, id: u64) -> Result<i32, i64> {
        Ok(core::mem::take(&mut self.stream_mut(id)?.error))
    }
    pub(super) fn shutdown(&mut self, id: u64, how: u64) {
        if let Ok(s) = self.stream_mut(id)
            && how != 0
        {
            s.finish = true;
        }
    }
    pub(crate) fn close(&mut self, id: u64) {
        let Some(index) = self.streams.iter().position(|s| s.id == id) else {
            return;
        };
        if self.streams[index].opening {
            // No OPEN reached the wire. Cancel without contacting the service.
            self.streams.swap_remove(index);
        } else {
            self.streams[index].closing = true;
        }
    }
}

pub fn frame_size(header: &[u8]) -> Result<usize, i64> {
    if header.len() < HEADER || header[..3] != *b"BN1" {
        return Err(71);
    }
    let n = u32::from_le_bytes(header[12..16].try_into().unwrap()) as usize;
    match (header[3], n) {
        (CONNECTED | FIN, 0) | (CREDIT | ERROR, 4) | (DATA, 1..=PAYLOAD) => Ok(HEADER + n),
        _ => Err(71),
    }
}

impl Hub {
    #[cfg(test)]
    fn bridge_configure(&mut self, ip: [u8; 4], port: u16) -> Result<(), i64> {
        let mut routes = Routes::empty();
        routes.push(crate::linux_dns::Route {
            ip,
            port,
            name: b"",
        })?;
        self.bridge_install(routes)
    }
    pub fn bridge_install(&mut self, routes: Routes<'static>) -> Result<(), i64> {
        if !self.bridge.routes.entries().is_empty() || routes.entries().is_empty() {
            return Err(22);
        }
        self.bridge.routes = routes;
        Ok(())
    }
    pub fn bridge_routes(&self) -> &Routes<'static> {
        &self.bridge.routes
    }
    pub fn bridge_totals(&self) -> &[Counters] {
        &self.bridge.totals[..self.bridge.routes.entries().len()]
    }

    pub fn bridge_connect(&mut self, id: u64, addr: &[u8]) -> Result<(), i64> {
        let domain = self.tcp_domain(id)?;
        if addr.get(..2) != Some(&domain.to_le_bytes()) {
            return Err(101);
        }
        let ip: [u8; 4] = match domain {
            IPV4 if addr.len() >= 16 => addr[4..8].try_into().unwrap(),
            IPV6 if addr.len() >= 28
                && addr[8..18] == [0; 10]
                && addr[18..20] == [255; 2]
                && addr[24..28] == [0; 4] =>
            {
                addr[20..24].try_into().unwrap()
            }
            _ => return Err(101),
        };
        let port = u16::from_be_bytes([addr[2], addr[3]]);
        let route = self
            .bridge
            .routes
            .entries()
            .iter()
            .position(|r| r.ip == ip && r.port == port)
            .ok_or(101)?;
        if let Ok(s) = self.bridge.stream(id) {
            return Err(if s.connected {
                106
            } else if s.failed {
                103
            } else {
                114
            });
        }
        if self.bridge.streams.len() >= LIMIT {
            return Err(105);
        }
        self.bridge.streams.try_reserve(1).map_err(|_| 12)?;
        let mut output = VecDeque::new();
        output.try_reserve_exact(LOCAL_CAPACITY).map_err(|_| 12)?;
        self.route(id, ip, port)?;
        self.bridge.streams.push(Stream {
            id,
            route,
            output,
            opening: true,
            connected: false,
            closing: false,
            failed: false,
            error: 0,
            incoming: LOCAL_CAPACITY,
            credit: LOCAL_CAPACITY,
            read_eof: false,
            finish: false,
            fin_sent: false,
        });
        Ok(())
    }
    pub fn bridge_connected(&self, id: u64) -> Result<bool, i64> {
        let s = self.bridge.stream(id)?;
        if s.failed {
            return Err(if s.error == 0 { 103 } else { s.error.into() });
        }
        Ok(s.connected)
    }
    pub fn bridge_counts(&self) -> Counters {
        let mut sum = Counters::default();
        for c in self.bridge_totals() {
            sum.attempts += c.attempts;
            sum.connected += c.connected;
            sum.failed += c.failed;
            sum.sent += c.sent;
            sum.received += c.received;
            sum.closed += c.closed;
        }
        sum
    }
    pub fn bridge_abort(&mut self) {
        self.bridge.routes = Routes::empty();
        for i in 0..self.bridge.streams.len() {
            let s = &mut self.bridge.streams[i];
            s.failed = true;
            s.error = 104;
            let id = s.id;
            self.notify(id, IN | OUT | ERR | HUP | RDHUP);
        }
    }

    // One bounded record per turn. After close, drain writes before the
    // final CLOSE record, even though the last guest fd has disappeared.
    pub fn bridge_transmit(&mut self, buf: &mut [u8]) -> Option<usize> {
        if buf.len() < FRAME {
            return None;
        }
        let n = self.bridge.streams.len();
        for _ in 0..n {
            let i = self.bridge.cursor % n;
            self.bridge.cursor = i + 1;
            let id = self.bridge.streams[i].id;
            let available = self.local(id).map_or(0, |s| s.room());
            let s = &mut self.bridge.streams[i];
            let route = s.route;
            let mut size = 0;
            let kind = if s.closing && (s.output.is_empty() || s.failed) {
                self.bridge.streams.swap_remove(i);
                self.bridge.totals[route].closed += 1;
                CLOSE
            } else if s.failed {
                continue;
            } else if s.opening {
                s.opening = false;
                self.bridge.totals[route].attempts += 1;
                if self.bridge.routes.entries().len() > 1 {
                    buf[HEADER] = route as u8;
                    size = 1;
                }
                OPEN
            } else if !s.connected {
                continue;
            } else if !s.read_eof && available > s.incoming {
                let credit = available - s.incoming;
                s.incoming = available;
                buf[HEADER..HEADER + 4].copy_from_slice(&(credit as u32).to_le_bytes());
                size = 4;
                CREDIT
            } else if !s.output.is_empty() && s.credit > 0 {
                size = s.credit.min(s.output.len()).min(PAYLOAD);
                for byte in &mut buf[HEADER..HEADER + size] {
                    *byte = s.output.pop_front().unwrap();
                }
                s.credit -= size;
                self.bridge.totals[route].sent += size as u64;
                self.notify(id, OUT);
                DATA
            } else if s.finish && !s.fin_sent && s.output.is_empty() {
                s.fin_sent = true;
                FIN
            } else {
                continue;
            };
            buf[..3].copy_from_slice(b"BN1");
            buf[3] = kind;
            buf[4..12].copy_from_slice(&id.to_le_bytes());
            buf[12..16].copy_from_slice(&(size as u32).to_le_bytes());
            return Some(HEADER + size);
        }
        None
    }

    pub fn bridge_receive(&mut self, buf: &[u8]) -> Result<(), i64> {
        if frame_size(buf)? != buf.len() {
            return Err(71);
        }
        let id = u64::from_le_bytes(buf[4..12].try_into().unwrap());
        let data = &buf[HEADER..];
        let Ok(s) = self.bridge.stream_mut(id) else {
            return Ok(());
        };
        if s.failed || s.closing && buf[3] != CREDIT && buf[3] != ERROR {
            return Ok(());
        }
        let route = s.route;
        match buf[3] {
            CONNECTED if !s.opening && !s.connected => {
                s.connected = true;
                self.bridge.totals[route].connected += 1;
                self.stats.connects += 1;
                self.notify(id, OUT);
            }
            ERROR => {
                let error = i32::from_le_bytes(data.try_into().unwrap());
                if !matches!(error, 13 | 32 | 101 | 103 | 104 | 110 | 111 | 113) {
                    return Err(71);
                }
                s.failed = true;
                s.error = error;
                self.bridge.totals[route].failed += 1;
                self.notify(id, IN | OUT | ERR | HUP | RDHUP);
            }
            CREDIT if s.connected => {
                let n = u32::from_le_bytes(data.try_into().unwrap()) as usize;
                if n == 0 || n > LOCAL_CAPACITY - s.credit {
                    return Err(71);
                }
                s.credit += n;
            }
            DATA if s.connected && !s.read_eof && data.len() <= s.incoming => {
                s.incoming -= data.len();
                let entry = self.local_mut(id)?;
                if data.len() > entry.room() {
                    return Err(71);
                }
                if !entry.shut_read {
                    entry.bytes.extend(data);
                }
                self.bridge.totals[route].received += data.len() as u64;
                self.notify(id, IN);
            }
            FIN if s.connected && !s.read_eof => {
                s.read_eof = true;
                self.notify(id, IN | RDHUP | HUP);
            }
            _ => return Err(71),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const IP: [u8; 4] = [10, 0, 2, 2];
    const DEST: [u8; 16] = [2, 0, 31, 144, 10, 0, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0];

    fn receive(h: &mut Hub, kind: u8, id: u64, bytes: &[u8]) -> Result<(), i64> {
        let mut frame = Vec::from(*b"BN1");
        frame.push(kind);
        frame.extend(id.to_le_bytes());
        frame.extend((bytes.len() as u32).to_le_bytes());
        frame.extend(bytes);
        h.bridge_receive(&frame)
    }

    fn send(h: &mut Hub, kind: u8, id: u64) -> Vec<u8> {
        let mut buf = [0; FRAME];
        let n = h.bridge_transmit(&mut buf).unwrap();
        assert_eq!(&buf[..4], &[b'B', b'N', b'1', kind]);
        assert_eq!(&buf[4..12], &id.to_le_bytes());
        assert_eq!(&buf[12..16], &((n - HEADER) as u32).to_le_bytes());
        buf[HEADER..n].to_vec()
    }

    fn pending() -> (Hub, u64) {
        let mut h = Hub::new();
        h.bridge_configure(IP, 8080).unwrap();
        let id = h.tcp(1, IPV4).unwrap();
        h.bridge_connect(id, &DEST).unwrap();
        assert!(send(&mut h, OPEN, id).is_empty());
        assert_eq!(h.mask_using(id, |_| 0), Ok(0));
        (h, id)
    }

    #[test]
    fn multiple_destinations_keep_incoming_bytes_and_totals_separate() {
        let mut h = Hub::new();
        let table = Routes::parse(
            b"\xffBR2\x02\x0a\0\x02\x02\x1f\x90\x06a.test\x0a\0\x02\x03\x1f\x90\x06b.test",
        )
        .unwrap();
        h.bridge_install(table).unwrap();
        let a = h.tcp(1, IPV4).unwrap();
        let b = h.tcp(1, IPV4).unwrap();
        let mut second = DEST;
        second[7] = 3;
        h.bridge_connect(a, &DEST).unwrap();
        h.bridge_connect(b, &second).unwrap();
        assert_eq!(send(&mut h, OPEN, a), [0]);
        assert_eq!(send(&mut h, OPEN, b), [1]);
        for (id, body) in [(b, &b"two"[..]), (a, &b"1"[..])] {
            receive(&mut h, CONNECTED, id, &[]).unwrap();
            receive(&mut h, DATA, id, body).unwrap();
        }
        let mut data = [0; 4];
        assert_eq!(h.peek_local(a, &mut data), Ok(Some(1)));
        assert_eq!(data[0], b'1');
        h.close(a);
        send(&mut h, CLOSE, a);
        assert_eq!(h.peek_local(b, &mut data), Ok(Some(3)));
        assert_eq!(&data[..3], b"two");
        assert_eq!(h.write_local(b, b"second"), Ok(Some(6)));
        assert_eq!(send(&mut h, DATA, b), b"second");
        h.close(b);
        send(&mut h, CLOSE, b);
        assert_eq!(h.bridge_totals()[0].received, 1);
        assert_eq!(h.bridge_totals()[1].received, 3);
        assert_eq!(h.bridge_totals()[0].sent, 0);
        assert_eq!(h.bridge_totals()[1].sent, 6);
        assert_eq!(h.bridge_counts().received, 4);
        assert_eq!(h.bridge_counts().closed, 2);
    }

    #[test]
    fn exact_numeric_endpoint_only() {
        let mut h = Hub::new();
        let id = h.tcp(1, IPV4).unwrap();
        assert_eq!(h.bridge_connect(id, &DEST), Err(101));
        assert_eq!(h.bridge_configure(IP, 0), Err(22));
        h.bridge_configure(IP, 8080).unwrap();
        assert_eq!(h.bridge_configure(IP, 8081), Err(22));
        for index in 0..8 {
            let mut addr = DEST;
            addr[index] ^= 1;
            assert_eq!(h.bridge_connect(id, &addr), Err(101));
        }
        let mut mapped = [0; 28];
        mapped[..2].copy_from_slice(&IPV6.to_le_bytes());
        mapped[2..4].copy_from_slice(&DEST[2..4]);
        mapped[18..20].fill(255);
        mapped[20..24].copy_from_slice(&IP);
        let id = h.tcp(1, IPV6).unwrap();
        h.tcp_option(id, 41, 26, Some(1)).unwrap();
        assert_eq!(h.bridge_connect(id, &mapped), Err(101));
        h.tcp_option(id, 41, 26, Some(0)).unwrap();
        h.bridge_connect(id, &mapped).unwrap();
        assert_eq!(h.tcp_address(id, true), Err(107));
        send(&mut h, OPEN, id);
        receive(&mut h, CONNECTED, id, &[]).unwrap();
        assert_eq!(h.tcp_address(id, true), Ok((mapped, 28)));
        assert_eq!(h.bridge_counts().attempts, 1);
    }

    #[test]
    fn cancellation_before_transmit_never_opens_a_host_socket() {
        let mut h = Hub::new();
        h.bridge_configure(IP, 8080).unwrap();
        for _ in 0..=LIMIT {
            let id = h.tcp(1, IPV4).unwrap();
            h.bridge_connect(id, &DEST).unwrap();
            h.close(id);
        }
        assert_eq!(h.bridge_transmit(&mut [0; FRAME]), None);
        assert_eq!(h.bridge_counts().attempts, 0);
        assert_eq!(h.bridge_counts().closed, 0);
    }

    #[test]
    fn refusal_is_readable_once_and_late_frames_are_ignored() {
        let (mut h, id) = pending();
        receive(&mut h, ERROR, id, &111i32.to_le_bytes()).unwrap();
        assert_eq!(h.bridge_connected(id), Err(111));
        assert_eq!(h.tcp_address(id, true), Err(107));
        assert_ne!(h.mask_using(id, |_| 0).unwrap() & ERR, 0);
        assert_eq!(h.tcp_option(id, 1, 4, None), Ok(111));
        assert_eq!(h.tcp_option(id, 1, 4, None), Ok(0));
        h.close(id);
        send(&mut h, CLOSE, id);
        receive(&mut h, DATA, id, b"late").unwrap();
        assert_eq!(h.bridge_counts().received, 0);
        assert_eq!(h.bridge_counts().closed, 1);
    }

    #[test]
    fn receive_credit_and_both_half_closes() {
        let (mut h, id) = pending();
        receive(&mut h, CONNECTED, id, &[]).unwrap();
        assert_eq!(h.mask_using(id, |_| 0), Ok(OUT));
        receive(&mut h, DATA, id, b"abc").unwrap();
        let mut buf = [0; 3];
        assert_eq!(h.peek_local(id, &mut buf), Ok(Some(3)));
        assert_eq!(&buf, b"abc");
        assert_eq!(h.bridge_transmit(&mut [0; FRAME]), None);
        h.consume_local(id, 3).unwrap();
        assert_eq!(send(&mut h, CREDIT, id), 3u32.to_le_bytes());
        assert_eq!(h.write_local(id, b"POST"), Ok(Some(4)));
        h.shutdown_local(id, 1).unwrap();
        assert_eq!(send(&mut h, DATA, id), b"POST");
        send(&mut h, FIN, id);
        assert_eq!(h.write_local(id, b"x"), Err(32));
        receive(&mut h, FIN, id, &[]).unwrap();
        assert_eq!(h.peek_local(id, &mut buf), Ok(Some(0)));
        assert_ne!(h.mask_using(id, |_| 0).unwrap() & HUP, 0);
        assert_eq!(receive(&mut h, DATA, id, b"x"), Err(71));
    }

    #[test]
    fn close_drains_only_after_the_peer_grants_space() {
        let (mut h, id) = pending();
        receive(&mut h, CONNECTED, id, &[]).unwrap();
        assert_eq!(
            h.write_local(id, &[5; LOCAL_CAPACITY + 1]),
            Ok(Some(LOCAL_CAPACITY))
        );
        assert_eq!(h.write_local(id, b"x"), Ok(None));
        let mut total = 0;
        while total < LOCAL_CAPACITY {
            total += send(&mut h, DATA, id).len();
        }
        assert_eq!(h.write_local(id, b"tail"), Ok(Some(4)));
        h.close(id);
        assert_eq!(h.bridge_transmit(&mut [0; FRAME]), None);
        assert_eq!(
            receive(&mut h, CREDIT, id, &u32::MAX.to_le_bytes()),
            Err(71)
        );
        receive(&mut h, CREDIT, id, &4u32.to_le_bytes()).unwrap();
        assert_eq!(send(&mut h, DATA, id), b"tail");
        send(&mut h, CLOSE, id);
        assert_eq!(h.bridge_counts().sent, LOCAL_CAPACITY as u64 + 4);
    }
}
