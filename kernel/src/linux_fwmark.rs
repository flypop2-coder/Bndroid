//! Android 16 libnetd_client's per-socket fwmarkd exchange. One guest
//! descriptor identifies an existing TCP socket. It never leaves the caller's
//! descriptor table and no new route can be installed through this interface.

pub const NETWORK: u32 = 100;

#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    pub fd: u64,
    pub command: u32,
    pub network: u32,
}

fn word(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

fn field(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

pub fn receive(
    address: u64,
    mut read: impl FnMut(u64, &mut [u8]) -> Result<(), i64>,
) -> Result<(Request, u64), i64> {
    // arm64 msghdr, one SCM_RIGHTS cmsg and either one or two iovecs.
    let mut msg = [0u8; 56];
    read(address, &mut msg)?;
    let count = word(&msg, 24);
    if word(&msg, 0) != 0
        || field(&msg, 8) != 0
        || !(1..=2).contains(&count)
        || word(&msg, 40) != 24
    {
        return Err(22);
    }
    let mut control = [0u8; 24];
    read(word(&msg, 32), &mut control)?;
    if word(&control, 0) != 20 || field(&control, 8) != 1 || field(&control, 12) != 1 {
        return Err(22);
    }
    let mut vectors = [0u8; 32];
    read(word(&msg, 16), &mut vectors[..16 * count as usize])?;
    let extra = word(&vectors, 24);
    if word(&vectors, 8) != 16 || !matches!(extra, 0 | 36) {
        return Err(22);
    }
    let mut cmd = [0u8; 16];
    read(word(&vectors, 0), &mut cmd)?;
    if extra != 0 {
        // FwmarkConnectInfo is advisory. Never route using its copy of
        // the address. connect(2) independently checks the real sockaddr.
        read(word(&vectors, 16), &mut [0u8; 36])?;
    }
    if word(&cmd, 8) != 0 {
        return Err(95);
    }
    let req = Request {
        fd: u64::from(field(&control, 16)),
        command: field(&cmd, 0),
        network: field(&cmd, 4),
    };
    Ok((req, 16 + extra))
}

impl Request {
    pub fn apply(&self, hub: &mut crate::linux_poll::Hub, id: u64) -> Result<(), i64> {
        hub.tcp_domain(id)?;
        match (self.command, self.network) {
            // ON_ACCEPT, ON_CONNECT, ON_CONNECT_COMPLETE. There is no
            // per-UID policy change or second default route in this guest.
            (0 | 1 | 8, 0) => Ok(()),
            (2, 0 | NETWORK) => hub.bind_network(id, self.network),
            (2, _) => Err(64), // ENONET
            _ => Err(95),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux_poll::{Hub, inet::IPV4};

    fn message() -> [u8; 164] {
        let mut data = [0; 164];
        for (at, value) in [
            (16, 56u32),
            (24, 2),
            (32, 88),
            (40, 24),
            (56, 112),
            (64, 16),
            (88, 20),
            (96, 1),
            (100, 1),
            (104, 17),
            (112, 2),
            (116, NETWORK),
        ] {
            data[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        data
    }

    fn decode(data: &[u8]) -> Result<(Request, u64), i64> {
        receive(0, |pos, dst| {
            let at = usize::try_from(pos).map_err(|_| 14)?;
            dst.copy_from_slice(data.get(at..).and_then(|s| s.get(..dst.len())).ok_or(14)?);
            Ok(())
        })
    }

    #[test]
    fn exact_socket_control_and_optional_connect_info() {
        let mut msg = message();
        let (request, size) = decode(&msg).unwrap();
        assert_eq!(
            (request.fd, request.command, request.network, size),
            (17, 2, NETWORK, 16)
        );
        for at in [0, 8, 24, 32, 40, 56, 64, 80, 88, 96, 100, 120] {
            let mut bad = msg;
            bad[at] = 255;
            assert!(decode(&bad).is_err());
        }
        msg[72] = 128;
        msg[80] = 36;
        msg[112] = 1;
        msg[116] = 0;
        assert_eq!(decode(&msg).unwrap().1, 52);
        assert_eq!(decode(&msg[..163]), Err(14));
    }

    #[test]
    fn selecting_a_network_never_adds_an_endpoint() {
        let mut hub = Hub::new();
        let id = hub.tcp(1, IPV4).unwrap();
        let (mut req, _) = decode(&message()).unwrap();
        assert_eq!(req.apply(&mut hub, id), Err(64));
        hub.bridge_install(crate::linux_dns::Routes::parse(b"\x0a\0\x02\x02\x01\xbb").unwrap())
            .unwrap();
        req.apply(&mut hub, id).unwrap();
        assert_eq!(hub.tcp_option(id, 1, 36, None), Ok(100));
        assert!(hub.tcp_option(id, 1, 36, Some(7)).is_err());
        req.network = 101;
        assert_eq!(req.apply(&mut hub, id), Err(64));
        req.command = 9;
        assert_eq!(req.apply(&mut hub, id), Err(95));
        assert_eq!(
            hub.bridge_connect(id, &[2, 0, 1, 187, 10, 0, 2, 3, 0, 0, 0, 0, 0, 0, 0, 0]),
            Err(101)
        );
        assert_eq!(hub.bridge_counts().attempts, 0);
        req.command = 2;
        req.network = 0;
        req.apply(&mut hub, id).unwrap();
        assert_eq!(hub.tcp_option(id, 1, 36, None), Ok(0));
    }
}
