use super::*;

#[test]
fn pipe_atomic_writes_eof_and_edge_notifications() {
    let mut hub = Hub::new();
    let [a, b] = hub.local_pair(LocalKind::Pipe).unwrap();
    let ep = hub.epoll().unwrap();
    hub.control(ep, 1, 4, a, IN | EDGE, 11).unwrap();
    assert_eq!(hub.local_write_ready(a, 1), Err(9));
    assert_eq!(hub.local_read_ready(b), Err(9));
    assert_eq!(hub.peek_local(a, &mut [0; 3]), Ok(None));
    let fill = alloc::vec![7; LOCAL_CAPACITY - 2];
    assert_eq!(hub.write_local(b, &fill), Ok(Some(fill.len())));
    assert_eq!(hub.write_local(b, b"abc"), Ok(None));
    assert_eq!(hub.local_available(b), Ok(fill.len()));
    let event = hub.prepare(ep, 1).unwrap()[0];
    assert_eq!(event.mask, IN);
    hub.commit(ep, event).unwrap();
    assert!(!hub.epoll_ready(ep).unwrap());
    hub.consume_local(a, fill.len() - 1).unwrap();
    assert_eq!(hub.write_local(b, b"xyz"), Ok(Some(3)));
    let mut out = [0; 4];
    assert_eq!(hub.peek_local(a, &mut out), Ok(Some(4)));
    assert_eq!(out, [7, 120, 121, 122]);
    hub.close(b);
    assert_eq!(hub.prepare(ep, 1).unwrap()[0].mask, IN | HUP);
    hub.consume_local(a, 4).unwrap();
    assert_eq!(hub.peek_local(a, &mut out), Ok(Some(0)));
    assert_eq!(hub.mask_using(a, |_| 0), Ok(HUP));
    hub.close(a);
    hub.close(ep);
    assert_eq!(hub.stats().local, 2);
    assert_eq!((hub.stats().live, hub.stats().watches), (0, 0));
}

#[test]
fn pipe_reader_close_wakes_full_writer_and_reports_error() {
    let mut hub = Hub::new();
    let [a, b] = hub.local_pair(LocalKind::Pipe).unwrap();
    assert_eq!(
        hub.write_local(b, &alloc::vec![7; LOCAL_CAPACITY]),
        Ok(Some(LOCAL_CAPACITY))
    );
    assert!(!hub.local_write_ready(b, 1).unwrap());
    hub.close(a);
    assert_ne!(hub.mask_using(b, |_| 0).unwrap() & ERR, 0);
    assert_eq!(hub.write_local(b, b"!"), Err(32));
    assert_eq!(hub.shutdown_local(b, 0), Err(88));
}

#[test]
fn local_stream_half_close_preserves_reply_and_unread_tail() {
    let mut hub = Hub::new();
    let [a, b] = hub.local_pair(LocalKind::Stream).unwrap();
    assert_eq!(hub.write_local(a, b"one"), Ok(Some(3)));
    assert_eq!(hub.shutdown_local(a, 1), Ok(0));
    assert_eq!(hub.write_local(a, b"two"), Err(32));
    assert_eq!(hub.mask_using(b, |_| 0), Ok(IN | RDHUP | OUT));
    let mut bytes = [0; 2];
    assert_eq!(hub.peek_local(b, &mut bytes), Ok(Some(3)));
    assert_eq!(&bytes, b"on");
    hub.consume_local(b, 2).unwrap();
    assert_eq!(hub.local_available(b), Ok(1));
    assert_eq!(hub.write_local(b, b"ok"), Ok(Some(2)));
    hub.close(b);
    assert_eq!(hub.peek_local(a, &mut bytes), Ok(Some(2)));
    assert_eq!(&bytes, b"ok");
    assert_ne!(hub.mask_using(a, |_| 0).unwrap() & HUP, 0);
    hub.consume_local(a, 2).unwrap();
    assert_eq!(hub.peek_local(a, &mut bytes), Ok(Some(0)));
}

#[test]
fn packet_boundaries_zero_records_and_truncated_reads() {
    for kind in [LocalKind::Datagram, LocalKind::SeqPacket] {
        let mut hub = Hub::new();
        let [a, b] = hub.local_pair(kind).unwrap();
        assert_eq!(hub.local_write_ready(a, LOCAL_CAPACITY + 1), Err(90));
        assert_eq!(hub.write_local(a, b"abc"), Ok(Some(3)));
        assert_eq!(hub.write_local(a, b""), Ok(Some(0)));
        assert_eq!(hub.write_local(a, b"defg"), Ok(Some(4)));
        let mut bytes = [0; 2];
        assert_eq!(hub.peek_local(b, &mut bytes), Ok(Some(3)));
        assert_eq!(hub.local_available(b), Ok(3));
        assert_eq!(&bytes, b"ab");
        hub.consume_local(b, 2).unwrap();
        assert_eq!(hub.peek_local(b, &mut bytes), Ok(Some(0)));
        hub.consume_local(b, 0).unwrap();
        assert_eq!(hub.peek_local(b, &mut bytes), Ok(Some(4)));
        assert_eq!(&bytes, b"de");
        hub.consume_local(b, 2).unwrap();
        assert_eq!(hub.peek_local(b, &mut bytes), Ok(None));
        for _ in 0..64 {
            hub.write_local(a, b"").unwrap().unwrap();
        }
        assert!(!hub.local_write_ready(a, 0).unwrap());
        hub.consume_local(b, 0).unwrap();
        assert!(hub.local_write_ready(a, 0).unwrap());
    }
}

#[test]
fn local_pair_allocation_does_not_orphan_the_first_end() {
    let mut hub = Hub::new();
    for _ in 0..MAX_OBJECTS - 1 {
        hub.epoll().unwrap();
    }
    assert_eq!(hub.local_pair(LocalKind::Pipe), Err(23));
    assert_eq!(hub.stats().live, MAX_OBJECTS - 1);
    assert_eq!(hub.stats().local, 0);
}

#[test]
fn timers_wake_nested_edge_watches_and_disappear_on_last_close() {
    use crate::linux_timerfd::Setting;
    let mut h = Hub::new();
    let timer = h.timerfd(1).unwrap();
    let inner = h.epoll().unwrap();
    let outer = h.epoll().unwrap();
    h.control(inner, 1, 3, timer, IN | EDGE | ONESHOT, 91)
        .unwrap();
    h.control(outer, 1, 4, inner, IN | EDGE, 92).unwrap();
    h.set_timer(
        timer,
        0,
        Setting {
            value: 20,
            interval: 0,
        },
        0,
        0,
    )
    .unwrap();
    h.advance_timers(19, 100);
    assert!(!h.epoll_ready(outer).unwrap());
    h.advance_timers(20, 100);
    let event = h.prepare(outer, 1).unwrap()[0];
    h.commit(outer, event).unwrap();
    let event = h.prepare(inner, 1).unwrap()[0];
    h.commit(inner, event).unwrap();
    assert_eq!(h.read(timer), Ok(Some(1)));
    h.set_timer(
        timer,
        0,
        Setting {
            value: 1,
            interval: 1,
        },
        20,
        100,
    )
    .unwrap();
    h.advance_timers(25, 100);
    assert!(!h.epoll_ready(outer).unwrap());
    h.control(inner, 3, 3, timer, IN | EDGE | ONESHOT, 91)
        .unwrap();
    assert!(h.epoll_ready(outer).unwrap());
    assert_eq!(h.read(timer), Ok(Some(5)));
    h.close(timer);
    assert!(!h.has_timers());
    h.close(inner);
    h.close(outer);
    assert_eq!(
        (h.stats().live, h.stats().watches, h.stats().closed),
        (0, 0, 3)
    );
}

#[test]
fn external_readiness_rechecks_context_and_wakes_nested_edge_and_oneshot_watches() {
    let mut h = Hub::new();
    let fd = h.external(99).unwrap();
    let inner = h.epoll().unwrap();
    let outer = h.epoll().unwrap();
    h.control(inner, 1, 3, fd, IN | EDGE | ONESHOT, 123)
        .unwrap();
    h.control(outer, 1, 4, inner, IN | EDGE, 456).unwrap();
    h.sync_external(1);
    assert!(!h.epoll_ready_using(outer, |_| 0).unwrap());
    assert!(
        h.epoll_ready_using(outer, |key| if key == 99 { IN } else { 0 })
            .unwrap()
    );
    let parent = h.prepare_using(outer, 1, |_| IN).unwrap()[0];
    h.commit(outer, parent).unwrap();
    let event = h.prepare_using(inner, 1, |_| IN).unwrap()[0];
    h.commit(inner, event).unwrap();
    assert_eq!(h.stats().external_delivered, 1);
    h.sync_external(2);
    assert!(!h.epoll_ready_using(outer, |_| IN).unwrap());
    h.control(inner, 3, 3, fd, IN | EDGE | ONESHOT, 123)
        .unwrap();
    assert!(h.epoll_ready_using(outer, |_| IN).unwrap());
    // A speculative prepare neither consumes the notification nor reuses a
    // different calling thread's readiness mask.
    assert!(h.prepare_using(inner, 1, |_| 0).unwrap().is_empty());
    assert_eq!(h.prepare_using(inner, 1, |_| IN).unwrap().len(), 1);
    h.close(fd);
    assert!(h.prepare_using(inner, 1, |_| IN).unwrap().is_empty());
    h.close(inner);
    h.close(outer);
    assert_eq!(
        (
            h.stats().external,
            h.stats().closed,
            h.stats().live,
            h.stats().watches
        ),
        (1, 3, 0, 0)
    );
}
fn take(h: &mut Hub, ep: u64, n: usize) -> Vec<Event> {
    let events = h.prepare(ep, n).unwrap();
    for e in &events {
        h.commit(ep, *e).unwrap();
    }
    events
}
#[test]
fn counters_block_without_overflow_and_semaphore_consumes_one() {
    let mut h = Hub::new();
    let fd = h.eventfd(0, false).unwrap();
    assert_eq!(h.read(fd), Ok(None));
    assert!(h.write(fd, MAX_COUNTER).unwrap());
    assert!(!h.write(fd, 1).unwrap());
    assert_eq!(h.write(fd, u64::MAX), Err(22));
    assert_eq!(h.read(fd), Ok(Some(MAX_COUNTER)));
    assert!(h.write(fd, 0).unwrap());
    assert_eq!(h.read(fd), Ok(None));
    let semaphore = h.eventfd(3, true).unwrap();
    for _ in 0..3 {
        assert_eq!(h.read(semaphore), Ok(Some(1)));
    }
    assert_eq!(h.read(semaphore), Ok(None));
    let ep = h.epoll().unwrap();
    h.control(ep, 1, 3, fd, IN | OUT, 3).unwrap();
    assert_eq!(take(&mut h, ep, 1)[0].mask, OUT);
    h.write(fd, 1).unwrap();
    assert_eq!(take(&mut h, ep, 1)[0].mask, IN | OUT);
    h.write(fd, MAX_COUNTER - 1).unwrap();
    assert_eq!(take(&mut h, ep, 1)[0].mask, IN);
    h.close(ep);
    h.close(fd);
    h.close(semaphore);
    assert_eq!((h.stats().live, h.stats().watches), (0, 0));
}
#[test]
fn level_edge_oneshot_and_failed_copy_keep_distinct_delivery_state() {
    let mut h = Hub::new();
    let fd = h.eventfd(0, false).unwrap();
    let ep = h.epoll().unwrap();
    h.control(ep, 1, 3, fd, IN, 0x1122334455667788).unwrap();
    assert!(take(&mut h, ep, 8).is_empty());
    h.write(fd, 2).unwrap();
    for _ in 0..2 {
        assert_eq!(take(&mut h, ep, 1)[0].data, 0x1122334455667788);
    }
    h.control(ep, 3, 3, fd, IN | EDGE, 4).unwrap();
    let prepared = h.prepare(ep, 1).unwrap();
    assert_eq!(prepared.len(), 1);
    // A failed user copy never commits the prepared notification.
    assert_eq!(h.prepare(ep, 1).unwrap()[0].data, 4);
    h.commit(ep, prepared[0]).unwrap();
    assert!(take(&mut h, ep, 1).is_empty());
    h.write(fd, 1).unwrap();
    assert_eq!(take(&mut h, ep, 1).len(), 1);
    h.control(ep, 3, 3, fd, IN | ONESHOT, 9).unwrap();
    assert_eq!(take(&mut h, ep, 1)[0].data, 9);
    h.write(fd, 1).unwrap();
    assert!(take(&mut h, ep, 1).is_empty());
    h.control(ep, 3, 3, fd, IN | ONESHOT, 10).unwrap();
    assert_eq!(take(&mut h, ep, 1)[0].data, 10);
}
#[test]
fn dup_registration_uses_open_file_and_number_and_last_close_detaches() {
    let mut h = Hub::new();
    let fd = h.eventfd(1, false).unwrap();
    let ep = h.epoll().unwrap();
    h.control(ep, 1, 3, fd, IN, 30).unwrap();
    h.control(ep, 1, 4, fd, IN, 40).unwrap();
    assert_eq!(h.control(ep, 1, 3, fd, IN, 99), Err(17));
    let replacement = h.eventfd(0, false).unwrap();
    h.control(ep, 1, 3, replacement, IN, 50).unwrap();
    assert_eq!(take(&mut h, ep, 8).len(), 2);
    h.close(fd);
    assert!(!h.epoll_ready(ep).unwrap());
    assert_eq!(h.stats().watches, 1);
    assert_eq!(h.control(ep, 2, 4, replacement, 0, 0), Err(2));
    h.write(replacement, 1).unwrap();
    assert_eq!(take(&mut h, ep, 8)[0].data, 50);
    h.control(ep, 2, 3, replacement, 0, 0).unwrap();
    assert_eq!(h.stats().watches, 0);
    h.close(ep);
    h.close(replacement);
    assert_eq!(h.stats().live, 0);
}
#[test]
fn fairness_preserves_unreturned_events_and_ignores_drained_edges() {
    let mut h = Hub::new();
    let ep = h.epoll().unwrap();
    let a = h.eventfd(1, false).unwrap();
    let b = h.eventfd(1, false).unwrap();
    h.control(ep, 1, 3, a, IN, 1).unwrap();
    h.control(ep, 1, 4, b, IN, 2).unwrap();
    for expected in [1, 2, 1, 2] {
        assert_eq!(take(&mut h, ep, 1)[0].data, expected);
    }
    h.control(ep, 3, 3, a, IN | EDGE, 1).unwrap();
    h.control(ep, 3, 4, b, IN | EDGE, 2).unwrap();
    h.read(a).unwrap();
    h.read(b).unwrap();
    assert!(!h.epoll_ready(ep).unwrap());
    h.write(a, 1).unwrap();
    let event = take(&mut h, ep, 1)[0];
    assert_eq!((event.mask, event.data), (IN, 1));
    assert!(!h.epoll_ready(ep).unwrap());
}
#[test]
fn nested_readiness_tracks_child_consumption_and_cycles_fail_atomically() {
    let mut h = Hub::new();
    let a = h.epoll().unwrap();
    let b = h.epoll().unwrap();
    let fd = h.eventfd(0, false).unwrap();
    h.control(b, 1, 3, fd, IN | EDGE, 3).unwrap();
    h.control(a, 1, 4, b, IN | EDGE, 4).unwrap();
    assert_eq!(h.control(b, 1, 5, a, IN, 5), Err(40));
    assert_eq!(h.stats().watches, 2);
    h.write(fd, 1).unwrap();
    assert_eq!(take(&mut h, a, 1)[0].data, 4);
    assert_eq!(take(&mut h, b, 1)[0].data, 3);
    assert!(!h.epoll_ready(a).unwrap());
    h.write(fd, 1).unwrap();
    assert!(h.epoll_ready(a).unwrap());
    h.close(fd);
    assert!(!h.epoll_ready(a).unwrap());
    h.close(a);
    h.close(b);
    assert_eq!((h.stats().live, h.stats().watches), (0, 0));
}
#[test]
fn nested_depth_and_registration_limits_have_no_partial_publication() {
    let mut h = Hub::new();
    let mut child = h.eventfd(1, false).unwrap();
    for _ in 0..MAX_DEPTH {
        let parent = h.epoll().unwrap();
        h.control(parent, 1, 3, child, IN, 0).unwrap();
        child = parent;
    }
    let excessive = h.epoll().unwrap();
    assert_eq!(h.control(excessive, 1, 3, child, IN, 0), Err(40));
    assert_eq!(h.stats().watches, MAX_DEPTH as usize);
    assert_eq!(h.control(child, 1, 3, child, IN, 0), Err(22));
    assert_eq!(
        h.control(excessive, 1, 3, child, IN | (1 << 28), 0),
        Err(22)
    );
    assert_eq!(h.prepare(excessive, 0).err(), Some(22));
}

#[test]
fn readiness_only_visits_the_requested_tree_and_expires_after_each_call() {
    use core::cell::Cell;
    let mut h = Hub::new();
    let stale = h.external(9).unwrap();
    let leaf = h.external(1).unwrap();
    let child = h.epoll().unwrap();
    let parent = h.epoll().unwrap();
    let spare = h.epoll().unwrap();
    h.control(child, 1, 3, leaf, IN, 3).unwrap();
    h.control(parent, 1, 4, child, IN, 4).unwrap();
    h.control(parent, 1, 5, child, IN, 5).unwrap();
    h.control(spare, 1, 7, stale, IN, 7).unwrap();
    let queries = Cell::new(0);
    let events = h
        .prepare_using(parent, 8, |key| {
            assert_eq!(key, 1);
            queries.set(queries.get() + 1);
            IN
        })
        .unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(queries.get(), 1);
    assert_eq!(h.mask_using(parent, |_| 0), Ok(0));
    h.close(stale);
    assert_eq!(h.mask_using(parent, |_| IN), Ok(IN));
    h.close(leaf);
    assert_eq!(h.mask_using(parent, |_| IN), Ok(0));
}

#[cfg(feature = "apk-expanded-rootfs")]
#[test]
fn large_guests_can_wait_on_hundreds_of_independent_loopers() {
    let mut hub = Hub::new();
    let mut pairs = Vec::new();
    for i in 0..340 {
        let wake = hub.eventfd(0, false).unwrap();
        let wait = hub.epoll().unwrap();
        hub.control(wait, 1, 3, wake, IN, i).unwrap();
        pairs.push((wake, wait));
    }
    assert_eq!(hub.stats().live, 680);
    let (wake, wait) = pairs[333];
    hub.write(wake, 1).unwrap();
    assert_eq!(hub.prepare(wait, 1).unwrap()[0].data, 333);
    assert!(!hub.epoll_ready(pairs[332].1).unwrap());
    for (wake, wait) in pairs {
        hub.close(wake);
        hub.close(wait);
    }
    assert_eq!((hub.stats().live, hub.stats().watches), (0, 0));
}
