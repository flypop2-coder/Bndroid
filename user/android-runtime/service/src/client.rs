//! Native controller and restart probe. The Java Framework client exercises
//! the same endpoint through Android's own Parcel and Looper implementation.
use bndr_binder::*;
use bndroid_runtime_service::*;

fn request(b: &Handle, code: u32, version: i32, extra: bool, expected: Exception) -> Result<Frame> {
    let mut input = b.prepare()?;
    input.put_int(version)?;
    if extra {
        input.put_int(99)?
    }
    let reply = b.transact(code, input)?;
    reply.exception(expected)?;
    Ok(reply)
}
fn snapshot(b: &Handle) -> Result<u64> {
    let reply = request(b, SNAPSHOT, VERSION, false, Success)?;
    reply.expect(VERSION)?;
    let id = reply.long()? as u64;
    let uptime = reply.long()?;
    let provider = reply.int()?;
    reply.expect(1001)?;
    reply.expect(pid())?;
    reply.expect(uid() as i32)?;
    if id == 0
        || uptime <= 0
        || uptime > time::nanos(libc::CLOCK_BOOTTIME)?
        || provider <= 0
        || provider == pid()
    {
        return Err(BAD_VALUE);
    }
    for name in system()? {
        if reply.name()? != name {
            return Err(BAD_VALUE);
        }
    }
    reply.finish()?;
    Ok(id)
}
fn run() -> Result {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let (controller, managed) = match args.as_slice() {
        [mode] if mode == "framework-controller" => (true, true),
        [mode] if mode == "controller" => (true, false),
        [mode] if mode == "client" => (false, false),
        _ => return Err(BAD_VALUE),
    };
    if uid() != if controller { 1002 } else { 10000 } {
        return Err(PERMISSION_DENIED);
    }
    let _watch = time::Watchdog::start(if managed { 240 } else { 20 }, 10, "SERVICE_BRIDGE");
    let api = Platform::open()?;
    api.single_thread()?;
    let fd = api.start_poll()?;
    let class = Class::define(RUNTIME_DESCRIPTOR)?;
    let b = api.discover(RUNTIME, class, true)?;
    let first = snapshot(&b)?;
    let ms = if managed { 180000 } else { 5000 };
    properties::wait(c"servicemanager.ready", c"true", ms)?;
    let ready = c"bndroid.runtime.client_ready";
    if controller {
        properties::wait(ready, c"true", ms)?;
        request(&b, STOP, VERSION, false, Success)?.finish()?;
        println!(
            "SERVICE_BRIDGE_CONTROLLER_OK pid={} uid={} instance={first} control=authorized",
            pid(),
            uid()
        );
    } else {
        if api.register(&class.token()?, RUNTIME) != Err(Security as i32) {
            return Err(FAILED);
        }
        request(&b, STOP, VERSION, false, Security)?.finish()?;
        request(&b, SNAPSHOT, 99, false, IllegalArgument)?.finish()?;
        request(&b, SNAPSHOT, VERSION, true, IllegalArgument)?.finish()?;
        let watch = DeathWatch::new(&b)?;
        properties::set(ready, c"true")?;
        for _ in 0..500 {
            if watch.count() != 0 {
                break;
            }
            api.dispatch(fd, 10)?
        }
        if watch.count() != 1 || b.ping() != Err(DEAD) || b.alive() {
            return Err(FAILED);
        }
        let replacement = api.discover(RUNTIME, class, true)?;
        let second = snapshot(&replacement)?;
        replacement.ping()?;
        if second == first || replacement == b || b.ping() != Err(DEAD) || watch.count() != 1 {
            return Err(FAILED);
        }
        println!(
            "SERVICE_BRIDGE_CLIENT_OK pid={} uid={} first={first} second={second} facts=1 identity=1 add_denied=1 stop_denied=1 malformed=1 death=1 stale=1 rediscovery=1 daemon_ready=1",
            pid(),
            uid()
        );
    }
    Ok(())
}
fn main() {
    if let Err(code) = run() {
        eprintln!("SERVICE_BRIDGE_FAIL code={code} uid={}", uid());
        std::process::exit(81)
    }
}
