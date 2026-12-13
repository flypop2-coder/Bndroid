//! Session-local Bionic dnsproxyd getaddrinfo replies. Only the configured
//! names and localhost can resolve. No guest string is sent to a host resolver.
use alloc::vec::Vec;

pub const MAX_NAME: usize = 253;
const MAX_REQUEST: usize = 384;
const AI_CANONNAME: i32 = 2;
const AI_NUMERICHOST: i32 = 4;
const AI_NUMERICSERV: i32 = 8;
const AI_ADDRCONFIG: i32 = 0x400;
const NONAME: u32 = 8;

pub fn valid_name(name: &[u8]) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name.contains(&b'.')
        && !name.ends_with(b".localhost")
        && name.iter().all(|b| !b.is_ascii_uppercase())
        && name
            .rsplit(|b| *b == b'.')
            .next()
            .is_some_and(|tld| tld.iter().any(u8::is_ascii_alphabetic))
        && name.split(|b| *b == b'.').all(|s| {
            (1..=63).contains(&s.len())
                && s[0] != b'-'
                && s[s.len() - 1] != b'-'
                && s.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'-')
        })
}

pub const MAX_ROUTES: usize = 16;
pub const MAX_POLICY_BYTES: usize = 5 + MAX_ROUTES * (7 + MAX_NAME);

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Route<'a> {
    pub ip: [u8; 4],
    pub port: u16,
    pub name: &'a [u8],
}

#[derive(Debug)]
pub struct Routes<'a> {
    entries: [Route<'a>; MAX_ROUTES],
    count: usize,
}

impl<'a> Routes<'a> {
    pub const fn empty() -> Self {
        Self {
            entries: [Route {
                ip: [0; 4],
                port: 0,
                name: b"",
            }; MAX_ROUTES],
            count: 0,
        }
    }
    pub fn entries(&self) -> &[Route<'a>] {
        &self.entries[..self.count]
    }

    pub fn parse(bytes: &'a [u8]) -> Result<Self, i64> {
        let mut result = Self::empty();
        // 0xff cannot be the first byte of a legacy unicast address.
        if let Some(body) = bytes.strip_prefix(b"\xffBR2") {
            let (&count, mut rest) = body.split_first().ok_or(22)?;
            if !(2..=MAX_ROUTES).contains(&(count as usize)) {
                return Err(22);
            }
            for _ in 0..count {
                let n = 7 + *rest.get(6).ok_or(22)? as usize;
                let entry = rest.get(..n).ok_or(22)?;
                result.push(Route {
                    ip: entry[..4].try_into().unwrap(),
                    port: u16::from_be_bytes([entry[4], entry[5]]),
                    name: &entry[7..],
                })?;
                rest = &rest[n..];
            }
            if !rest.is_empty() {
                return Err(22);
            }
        } else {
            if bytes.len() < 6 {
                return Err(22);
            }
            result.push(Route {
                ip: bytes[..4].try_into().unwrap(),
                port: u16::from_be_bytes([bytes[4], bytes[5]]),
                name: &bytes[6..],
            })?;
        }
        Ok(result)
    }
    pub fn push(&mut self, route: Route<'a>) -> Result<(), i64> {
        let Route { ip, port, name } = route;
        if self.count >= MAX_ROUTES
            || port == 0
            || ip[0] == 0
            || ip[0] == 127
            || ip[0] >= 224
            || ip == [10, 0, 2, 15]
            || (!name.is_empty() && !valid_name(name))
        {
            return Err(22);
        }
        for old in self.entries() {
            // No duplicate socket, no aliased names and no different
            // addresses for the same DNS name on different ports.
            if (ip == old.ip && (port == old.port || name != old.name))
                || (!name.is_empty() && old.name == name && ip != old.ip)
            {
                return Err(22);
            }
        }
        self.entries[self.count] = route;
        self.count += 1;
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    Mapped,
    Local,
    Rejected,
}

struct Query<'a> {
    name: &'a str,
    port: u16,
    flags: i32,
    family: i32,
}
fn query(bytes: &[u8]) -> Result<Query<'_>, u32> {
    let text = core::str::from_utf8(bytes).map_err(|_| NONAME)?;
    let mut fields = text.split(' ');
    if fields.next() != Some("getaddrinfo") {
        return Err(NONAME);
    }
    let host = fields.next().ok_or(NONAME)?;
    let service = fields.next().ok_or(NONAME)?;
    let mut number = || {
        fields
            .next()
            .and_then(|s| s.parse::<i32>().ok())
            .ok_or(NONAME)
    };
    let (mut flags, mut family, mut kind, mut protocol) =
        (number()?, number()?, number()?, number()?);
    // Both the implicit default and an explicit android.net.Network
    // select the same immutable per-boot table.
    let net = fields.next().ok_or(NONAME)?;
    if (net != "0" && net.parse::<u32>() != Ok(crate::linux_fwmark::NETWORK))
        || fields.next().is_some()
    {
        return Err(NONAME);
    }
    if (flags, family, kind, protocol) == (-1, -1, -1, -1) {
        (flags, family, kind, protocol) = (0, 0, 0, 0);
    }
    if flags & !(1 | AI_CANONNAME | AI_NUMERICHOST | AI_NUMERICSERV | AI_ADDRCONFIG) != 0 {
        return Err(3);
    }
    if flags & AI_NUMERICHOST != 0 {
        return Err(NONAME);
    }
    if !matches!(family, 0 | 2 | 10) {
        return Err(5);
    }
    if !matches!(kind, 0 | 1) || !matches!(protocol, 0 | 6) {
        return Err(10);
    }
    let port = match service {
        "^" => 0,
        "http" if flags & AI_NUMERICSERV == 0 => 80,
        "https" if flags & AI_NUMERICSERV == 0 => 443,
        s if s.bytes().all(|b| b.is_ascii_digit()) => s.parse::<u16>().map_err(|_| 9u32)?,
        _ => return Err(9),
    };
    Ok(Query {
        name: host.strip_suffix('.').unwrap_or(host),
        port,
        flags,
        family,
    })
}

fn add(out: &mut Vec<u8>, q: &Query<'_>, ip: &[u8], canonical: bool) {
    let (family, offset, len) = if ip.len() == 4 {
        (2u16, 4, 16)
    } else {
        (10, 8, 28)
    };
    // Bionic reads a big-endian presence marker, four addrinfo integers,
    // then two sized blobs. sockaddr itself uses the native ABI.
    for value in [1u32, q.flags as u32, family as u32, 1, 6, len as u32] {
        out.extend_from_slice(&value.to_be_bytes());
    }
    let mut addr = [0u8; 28];
    addr[..2].copy_from_slice(&family.to_le_bytes());
    addr[2..4].copy_from_slice(&q.port.to_be_bytes());
    addr[offset..offset + ip.len()].copy_from_slice(ip);
    out.extend_from_slice(&addr[..len]);
    if canonical && q.flags & AI_CANONNAME != 0 {
        out.extend_from_slice(&((q.name.len() + 1) as u32).to_be_bytes());
        out.extend_from_slice(q.name.as_bytes());
        out.push(0);
    } else {
        out.extend_from_slice(&0u32.to_be_bytes());
    }
}

fn resolve(bytes: &[u8], routes: &Routes<'_>, out: &mut Vec<u8>) -> Result<Answer, u32> {
    let q = query(bytes)?;
    let local = q.name.eq_ignore_ascii_case("localhost");
    let mapped = if local {
        [127, 0, 0, 1]
    } else {
        routes
            .entries()
            .iter()
            .find(|r| !r.name.is_empty() && q.name.as_bytes().eq_ignore_ascii_case(r.name))
            .ok_or(NONAME)?
            .ip
    };
    if q.family == 10 && !local {
        return Err(7);
    }
    out.extend_from_slice(b"222\0");
    if local && q.family != 2 {
        let mut v6 = [0u8; 16];
        v6[15] = 1;
        add(out, &q, &v6, true);
    }
    if q.family != 10 {
        add(out, &q, &mapped, !local || q.family == 2);
    }
    out.extend_from_slice(&0u32.to_be_bytes());
    Ok(if local { Answer::Local } else { Answer::Mapped })
}

pub fn write(
    state: &mut crate::linux_control::State,
    bytes: &[u8],
    routes: &Routes<'_>,
) -> Result<Option<Answer>, i64> {
    if state.response.is_some() {
        return Err(32);
    }
    if bytes.len() > MAX_REQUEST - state.request.len() {
        return Err(90);
    }
    if let Some(i) = bytes.iter().position(|b| *b == 0)
        && i + 1 != bytes.len()
    {
        return Err(22);
    }
    state.request.try_reserve(bytes.len()).map_err(|_| 12)?;
    state.request.extend_from_slice(bytes);
    let Some(request) = state.request.strip_suffix(&[0]) else {
        return Ok(None);
    };
    let mut out = Vec::new();
    out.try_reserve_exact(MAX_NAME + 128).map_err(|_| 12)?;
    let result = resolve(request, routes, &mut out).unwrap_or_else(|code| {
        out.extend_from_slice(b"401\0");
        out.extend_from_slice(&code.to_be_bytes());
        Answer::Rejected
    });
    state.response = Some(out);
    Ok(Some(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux_control::State;
    fn board() -> Routes<'static> {
        Routes::parse(b"\x0a\x00\x02\x02\x01\xbbboard.bndroid.test").unwrap()
    }
    const NAME: &[u8] = b"board.bndroid.test";

    fn reply(query: &[u8]) -> (Answer, Vec<u8>) {
        let mut state = State::default();
        let answer = write(&mut state, query, &board()).unwrap().unwrap();
        (answer, state.response.unwrap())
    }

    #[test]
    fn libc_framing_supports_split_requests_and_canonical_names() {
        let mut state = State::default();
        assert_eq!(write(&mut state, b"getaddrinfo BoArD.", &board()), Ok(None));
        assert!(state.response.is_none());
        assert_eq!(
            write(&mut state, b"bndroid.test. 443 1026 0 1 0 0\0", &board()),
            Ok(Some(Answer::Mapped))
        );
        let bytes = state.response.as_ref().unwrap();
        assert_eq!(&bytes[..4], b"222\0");
        for (i, val) in [1u32, 1026, 2, 1, 6, 16].iter().enumerate() {
            assert_eq!(bytes[(i + 1) * 4..(i + 2) * 4], val.to_be_bytes());
        }
        assert_eq!(
            bytes[28..44],
            [2, 0, 1, 187, 10, 0, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(&bytes[44..48], &19u32.to_be_bytes());
        assert_eq!(&bytes[48..], b"BoArD.bndroid.test\0\0\0\0\0");
        assert_eq!(write(&mut state, b"other", &board()), Err(32));
    }

    #[test]
    fn java_lookup_and_no_hints_use_stream_results() {
        let (kind, bytes) = reply(b"getaddrinfo board.bndroid.test ^ 1024 0 1 0 0\0");
        assert_eq!(kind, Answer::Mapped);
        assert_eq!(bytes.len(), 52);
        assert_eq!(bytes[30..36], [0, 0, 10, 0, 2, 2]);
        let (kind, bytes) = reply(b"getaddrinfo localhost https -1 -1 -1 -1 0\0");
        assert_eq!(kind, Answer::Local);
        assert_eq!(bytes.len(), 108);
        assert_eq!(bytes[28..32], [10, 0, 1, 187]);
        assert_eq!(bytes[51], 1);
        assert_eq!(bytes[84..92], [2, 0, 1, 187, 127, 0, 0, 1]);
    }

    #[test]
    fn explicit_network_uses_the_same_dns_table() {
        assert_eq!(
            reply(b"getaddrinfo board.bndroid.test ^ 1024 0 1 0 100\0"),
            reply(b"getaddrinfo board.bndroid.test ^ 1024 0 1 0 0\0")
        );
        assert_eq!(
            reply(b"getaddrinfo other.bndroid.test ^ 1024 0 1 0 100\0").0,
            Answer::Rejected
        );
    }

    #[test]
    fn unsupported_networks_services_and_names_fail_locally() {
        for query in [
            "getaddrinfo other.bndroid.test ^ 1024 0 1 0 0",
            "getaddrinfo board.bndroid.test ^ 1024 0 1 0 42",
            "getaddrinfo board.bndroid.test ^ 1024 10 1 0 0",
            "getaddrinfo board.bndroid.test ^ 4 0 1 0 0",
            "getaddrinfo board.bndroid.test 65536 0 0 1 0 0",
            "getaddrinfo board.bndroid.test http 8 0 1 0 0",
            "getaddrinfo board.bndroid.test ^ 0 0 2 17 0",
            "getaddrinfo board.bndroid.test ^ 0 0 1 0 0 extra",
            "gethostbyname 0 board.bndroid.test 2",
        ] {
            let (kind, data) = reply(alloc::format!("{query}\0").as_bytes());
            assert_eq!(kind, Answer::Rejected);
            assert_eq!(&data[..4], b"401\0");
            assert_eq!(data.len(), 8);
            assert_ne!(data[7], 0);
        }
    }

    #[test]
    fn route_table_enforces_name_and_endpoint_uniqueness() {
        let policy = b"\xffBR2\x02\x0a\0\x02\x02\x01\xbb\x06a.test\x0a\0\x02\x03\x01\xbb\x06b.test";
        for i in 0..policy.len() {
            assert!(Routes::parse(&policy[..i]).is_err());
        }
        let mut extra = policy.to_vec();
        extra.push(0);
        assert!(Routes::parse(&extra).is_err());
        let mut routes = Routes::parse(policy).unwrap();
        let mut state = State::default();
        assert_eq!(
            write(&mut state, b"getaddrinfo B.TEST 443 0 2 1 6 0\0", &routes),
            Ok(Some(Answer::Mapped))
        );
        assert_eq!(state.response.unwrap()[32..36], [10, 0, 2, 3]);
        let second = routes.entries()[1];
        assert_eq!(routes.push(second), Err(22));
        assert_eq!(
            routes.push(Route {
                port: 8443,
                ..second
            }),
            Ok(())
        );
        assert_eq!(
            routes.push(Route {
                ip: [10, 0, 2, 4],
                ..second
            }),
            Err(22)
        );
        assert_eq!(
            routes.push(Route {
                name: b"a.test",
                port: 80,
                ..second
            }),
            Err(22)
        );
        assert_eq!(
            routes.push(Route {
                name: b"",
                port: 80,
                ..second
            }),
            Err(22)
        );
        for i in 3..MAX_ROUTES {
            routes
                .push(Route {
                    port: i as u16,
                    ..second
                })
                .unwrap();
        }
        assert_eq!(routes.push(Route { port: 20, ..second }), Err(22));
    }

    #[test]
    fn bounded_records_and_boot_names() {
        assert!(valid_name(NAME));
        for bad in [
            "",
            "host",
            ".bad.test",
            "bad..test",
            "bad-.test",
            "-bad.test",
            "bad.test.",
            "a.123",
            "a:b.test",
            "a\n.test",
            "A.t",
        ] {
            assert!(!valid_name(bad.as_bytes()));
        }
        let mut state = State::default();
        assert_eq!(write(&mut state, b"x\0y", &board()), Err(22));
        assert_eq!(write(&mut state, &[5; MAX_REQUEST + 1], &board()), Err(90));
        assert!(state.request.is_empty());
    }
}
