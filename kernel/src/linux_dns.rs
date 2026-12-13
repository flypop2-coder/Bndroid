//! Session-local Bionic dnsproxyd getaddrinfo replies. Only the configured
//! name and localhost can resolve. No guest string is sent to a host resolver.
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
    // netId 0 is Android's default network. No alternate networks exist.
    if fields.next() != Some("0") || fields.next().is_some() {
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

fn resolve(bytes: &[u8], name: &[u8], mapped: &[u8; 4], out: &mut Vec<u8>) -> Result<Answer, u32> {
    let q = query(bytes)?;
    let local = q.name.eq_ignore_ascii_case("localhost");
    if !local && (name.is_empty() || !q.name.as_bytes().eq_ignore_ascii_case(name)) {
        return Err(NONAME);
    }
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
        add(
            out,
            &q,
            if local { &[127, 0, 0, 1] } else { mapped },
            !local || q.family == 2,
        );
    }
    out.extend_from_slice(&0u32.to_be_bytes());
    Ok(if local { Answer::Local } else { Answer::Mapped })
}

pub fn write(
    state: &mut crate::linux_control::State,
    bytes: &[u8],
    name: &[u8],
    ip: &[u8; 4],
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
    let result = resolve(request, name, ip, &mut out).unwrap_or_else(|code| {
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
    const IP: [u8; 4] = [10, 0, 2, 2];
    const NAME: &[u8] = b"board.bndroid.test";

    fn reply(query: &[u8]) -> (Answer, Vec<u8>) {
        let mut state = State::default();
        let answer = write(&mut state, query, NAME, &IP).unwrap().unwrap();
        (answer, state.response.unwrap())
    }

    #[test]
    fn libc_framing_supports_split_requests_and_canonical_names() {
        let mut state = State::default();
        assert_eq!(
            write(&mut state, b"getaddrinfo BoArD.", NAME, &IP),
            Ok(None)
        );
        assert!(state.response.is_none());
        assert_eq!(
            write(&mut state, b"bndroid.test. 443 1026 0 1 0 0\0", NAME, &IP),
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
        assert_eq!(write(&mut state, b"other", NAME, &IP), Err(32));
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
        assert_eq!(write(&mut state, b"x\0y", NAME, &IP), Err(22));
        assert_eq!(write(&mut state, &[5; MAX_REQUEST + 1], NAME, &IP), Err(90));
        assert!(state.request.is_empty());
    }
}
