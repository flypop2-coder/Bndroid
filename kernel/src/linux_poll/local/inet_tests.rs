use super::inet::{Address, IPV4, IPV6};
use super::{HUP, Hub, IN, LOCAL_CAPACITY, LocalKind, OUT, RDHUP};
use crate::linux_poll::{EDGE, MAX_OBJECTS};

fn loopback(domain: u16, port: u16) -> Address {
    let mut data = [0; 28];
    data[..2].copy_from_slice(&domain.to_le_bytes());
    data[2..4].copy_from_slice(&port.to_be_bytes());
    if domain == IPV4 {
        data[4..8].copy_from_slice(&[127, 0, 0, 1]);
    } else {
        data[23] = 1;
    }
    Address::decode(&data, domain).unwrap()
}

#[test]
fn wire_requires_loopback_or_wildcard_and_unambiguous_families() {
    for domain in [IPV4, IPV6] {
        let addr = loopback(domain, 0x1234);
        let (mut encoded, len) = addr.encode(domain);
        assert_eq!(encoded[2..4], [0x12, 0x34]);
        assert_eq!(Address::decode(&encoded[..len], domain), Ok(addr));
        assert_eq!(Address::decode(&encoded[..len - 1], domain), Err(22));
        assert_eq!(Address::decode(&encoded, 1), Err(97));
        if domain == IPV6 {
            encoded[24] = 1;
            assert_eq!(Address::decode(&encoded, domain), Err(99));
            encoded[24] = 0;
            encoded[8] = 0x20;
        } else {
            encoded[4] = 10;
        }
        assert_eq!(Address::decode(&encoded, domain), Err(101));
    }
    let addr = loopback(IPV4, 5000);
    let (mut mapped, len) = addr.encode(IPV6);
    assert_eq!(len, 28);
    assert_eq!(Address::decode(&mapped, IPV6), Ok(addr));
    mapped[23] = 2;
    assert_eq!(Address::decode(&mapped, IPV6), Err(101));
}

#[test]
fn pending_accept_supports_queued_data_half_close_and_epoll() {
    let mut h = Hub::new();
    let s = h.tcp(11, IPV6).unwrap();
    let c = h.tcp(11, IPV4).unwrap();
    let ep = h.epoll().unwrap();
    h.control(ep, 1, 4, s, IN | EDGE, 321).unwrap();
    let dest = loopback(IPV4, 42900);
    h.tcp_bind(s, dest).unwrap();
    assert_eq!(h.tcp_pending(s), Err(22));
    assert_eq!(h.tcp_connect(c, dest), Err(111));
    h.tcp_listen(s, 3).unwrap();
    assert_eq!(h.tcp_option(s, 1, 30, None), Ok(1));
    assert_eq!(h.mask_using(s, |_| 0), Ok(0));
    assert_eq!(h.local_read_ready(s), Err(107));
    assert_eq!(h.write_local(c, b"premature"), Err(107));
    assert_eq!(h.tcp_accept(s), Ok(None));
    h.tcp_connect(c, dest).unwrap();
    assert_eq!(h.tcp_connect(c, dest), Err(106));
    assert_eq!(h.write_local(c, b"early"), Ok(Some(5)));
    h.shutdown_local(c, 1).unwrap();
    let event = h.prepare(ep, 1).unwrap()[0];
    assert_eq!((event.mask, event.data), (IN, 321));
    h.commit(ep, event).unwrap();
    assert_eq!(h.epoll_ready(ep), Ok(false));
    let peer = h.tcp_pending(s).unwrap().unwrap();
    assert_eq!(h.tcp_pending(s), Ok(Some(peer)));
    assert_eq!(h.tcp_accept(s), Ok(Some(peer)));
    assert_eq!(h.mask_using(s, |_| 0), Ok(0));
    assert_eq!(h.tcp_address(peer, false), Ok(dest.encode(IPV6)));
    let (addr, len) = h.tcp_address(peer, true).unwrap();
    let remote = Address::decode(&addr[..len], IPV6).unwrap();
    assert_eq!(h.tcp_address(c, false), Ok(remote.encode(IPV4)));
    h.close(s);
    assert_eq!(h.mask_using(peer, |_| 0), Ok(IN | OUT | RDHUP));
    let mut bytes = [0; 5];
    assert_eq!(h.peek_local(peer, &mut bytes), Ok(Some(5)));
    assert_eq!(&bytes, b"early");
    h.consume_local(peer, 5).unwrap();
    assert_eq!(h.peek_local(peer, &mut bytes), Ok(Some(0)));
    assert_eq!(h.write_local(peer, b"42"), Ok(Some(2)));
    h.close(peer);
    assert_eq!(h.peek_local(c, &mut bytes), Ok(Some(2)));
    assert_eq!(&bytes[..2], b"42");
    h.close(c);
    h.close(ep);
    let stats = h.stats();
    assert_eq!(
        (
            stats.live,
            stats.watches,
            stats.closed,
            stats.tcp,
            stats.connects,
            stats.accepts
        ),
        (0, 0, 4, 3, 1, 1)
    );
}

#[test]
fn listener_and_port_ownership_cannot_cross_process_generations() {
    let mut h = Hub::new();
    let s = h.tcp(4, IPV6).unwrap();
    let same = h.tcp(4, IPV6).unwrap();
    let other = h.tcp((1 << 32) | 4, IPV6).unwrap();
    let addr = loopback(IPV6, 23456);
    assert_eq!(h.tcp_bind(s, loopback(IPV6, 80)), Err(13));
    h.tcp_bind(s, addr).unwrap();
    h.tcp_listen(s, 1).unwrap();
    assert_eq!(h.tcp_option(same, 1, 2, Some(1)), Ok(1));
    assert_eq!(h.tcp_bind(same, addr), Err(98));
    assert_eq!(h.tcp_connect(other, addr), Err(111));
    h.tcp_bind(other, addr).unwrap();
    h.tcp_listen(other, 1).unwrap();
    let second = h.tcp(4, IPV6).unwrap();
    h.tcp_connect(same, addr).unwrap();
    assert!(h.tcp_pending(other).unwrap().is_none());
    assert_eq!(h.tcp_connect(second, addr), Err(111));
    h.close(s);
    assert_eq!(h.mask_using(same, |_| 0), Ok(IN | OUT | HUP | RDHUP));
    assert_eq!(h.write_local(same, b"absent"), Err(32));
    assert_eq!(h.tcp_connect(second, addr), Err(111));
    for id in [same, other, second] {
        h.close(id);
    }
    assert_eq!((h.stats().tcp, h.stats().closed, h.stats().live), (5, 5, 0));
}

#[test]
fn wildcard_is_listener_only_and_v6only_cannot_be_bypassed() {
    let mut h = Hub::new();
    let s = h.tcp(1, IPV6).unwrap();
    let c = h.tcp(1, IPV4).unwrap();
    assert_eq!(h.tcp_option(s, 41, 26, Some(1)), Ok(1));
    h.tcp_listen(s, 1).unwrap();
    let (raw, len) = h.tcp_address(s, false).unwrap();
    let any = Address::decode(&raw[..len], IPV6).unwrap();
    assert_eq!(h.tcp_connect(c, any), Err(101));
    assert_eq!(h.tcp_option(s, 41, 26, Some(0)), Err(22));
    let port = u16::from_be_bytes([raw[2], raw[3]]);
    assert!(port >= 49152);
    assert_eq!(h.tcp_connect(c, loopback(IPV4, port)), Err(111));
    let client = h.tcp(1, IPV6).unwrap();
    h.tcp_connect(client, loopback(IPV6, port)).unwrap();
    let peer = h.tcp_accept(s).unwrap().unwrap();
    assert_eq!(
        h.write_local(client, &[1; LOCAL_CAPACITY]),
        Ok(Some(LOCAL_CAPACITY))
    );
    assert_eq!(h.write_local(client, b"!"), Ok(None));
    h.consume_local(peer, 1).unwrap();
    assert_eq!(h.write_local(client, b"!"), Ok(Some(1)));
    assert_eq!(h.tcp_option(client, 1, 3, None), Ok(1));
    assert_eq!(h.tcp_option(peer, 1, 39, None), Ok(10));
    assert_eq!(h.tcp_option(c, 1, 38, None), Ok(6));
    assert_eq!(h.tcp_option(c, 1, 30, Some(1)), Err(92));
    for id in [peer, client, s, c] {
        h.close(id);
    }
    assert_eq!(h.stats().live, 0);
}

#[test]
fn capacity_failure_does_not_publish_a_partial_connection() {
    let mut h = Hub::new();
    assert_eq!(h.local_pair(LocalKind::Tcp), Err(95));
    let addr = loopback(IPV4, 40404);
    let s = h.tcp(7, IPV4).unwrap();
    let c = h.tcp(7, IPV4).unwrap();
    h.tcp_bind(s, addr).unwrap();
    h.tcp_listen(s, 1).unwrap();
    let mut filler = 0;
    for _ in 2..MAX_OBJECTS {
        filler = h.epoll().unwrap();
    }
    assert_eq!(h.tcp_connect(c, addr), Err(23));
    assert_eq!(h.tcp_address(c, true), Err(107));
    assert_eq!(h.tcp_accept(s), Ok(None));
    h.close(filler);
    h.tcp_connect(c, addr).unwrap();
    assert_eq!(h.stats().live, MAX_OBJECTS);
    h.close(s);
    assert_eq!(h.stats().live, MAX_OBJECTS - 2);
}

#[test]
fn tcp_descriptions_reject_binder_transfer_and_retain_shared_status() {
    use crate::{linux_binder::FileTransfer, linux_fd::FileRef};
    let listener = FileRef::try_tcp(14, IPV6, 0x800).unwrap();
    assert!(listener.is_tcp());
    assert_eq!(listener.socket_type(), Ok(1));
    let alias = listener.clone();
    alias.set_socket_timeout(false, 0, 55).unwrap();
    assert_eq!(listener.socket_timeout(false), Ok([0, 55]));
    assert_eq!(FileTransfer::new(0, alias).err(), Some(95));
    assert_eq!(listener.accept_tcp(0x100).err(), Some(22));
    assert_eq!(listener.accept_tcp(0).err(), Some(22));
}
