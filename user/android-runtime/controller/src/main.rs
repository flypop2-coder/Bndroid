//! Controller for ActivityThread and the optional single-window broker.
#[cfg(target_os = "android")]
mod device;
mod focus;
#[cfg(any(target_os = "android", test))]
mod opening;
mod input;
#[cfg(target_os = "android")]
mod surface;
#[cfg(target_os = "android")]
use bndr_binder::{codes::*, *};
#[cfg(target_os = "android")]
fn authority_probe(api: Platform, apk: bool) -> Result {
    let activity = api.discover(c"activity", Class::define(ACTIVITY_DESCRIPTOR)?, false)?;
    let fake = Class::define(THREAD_DESCRIPTOR)?.token()?;
    let mut input = activity.prepare()?;
    input.put_binder(Some(&fake))?;
    input.put_long(1)?;
    activity
        .transact(ACTIVITY_ATTACH, input)?
        .exception(Security)?;
    if apk {
        let mut input = activity.prepare()?;
        input.put_long(1)?;
        input.put_long(1)?;
        activity
            .transact(ACTIVITY_FINISH_ATTACH, input)?
            .exception(Security)?;
    }
    Ok(())
}
#[cfg(target_os = "android")]
fn run() -> Result {
    use std::time::{Duration, Instant};
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let mode = args.first().map(String::as_str);
    let preview = matches!(mode, Some("--screen" | "--capture" | "--window"));
    let start = preview || mode == Some("--activity");
    let apk = start || mode == Some("--bound");
    if args.len() != usize::from(apk) || uid() != 1002 {
        return Err(BAD_VALUE);
    }
    let interactive = mode == Some("--window");
    let _watch = time::Watchdog::start(
        if interactive {
            surface::WINDOW_SECONDS + 1320
        } else if preview {
            1320
        } else {
            340
        },
        100,
        "ACTIVITY_THREAD_CLIENT",
    );
    let api = Platform::open()?;
    let broker = preview.then(|| surface::Broker::start(api)).transpose()?;
    authority_probe(api, apk)?;
    if preview {
        let since = Instant::now();
        while !matches!(properties::get(READY).as_slice(), b"true" | b"finished") {
            if since.elapsed().as_secs() >= 600 {
                return Err(-libc::ETIMEDOUT);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    } else {
        properties::wait(READY, c"true", if apk { 300000 } else { 180000 })?
    }
    let control = api.discover(CONTROL_SERVICE, Class::define(CONTROL_DESCRIPTOR)?, false)?;
    let mut request = control.prepare()?;
    request.put_int(1)?;
    let reply = control.transact(bndr_binder::CONTROL_STATUS, request)?;
    reply.exception(Success)?;
    let (phase, app, app_uid, profile, sequence) = (
        reply.long()?,
        reply.long()?,
        reply.long()?,
        reply.long()?,
        reply.long()?,
    );
    reply.finish()?;
    drop(reply);
    let closing = preview && (9..=12).contains(&phase);
    let expected = if start {
        8
    } else if apk {
        6
    } else {
        3
    };
    if (!closing && phase != expected)
        || !(1..=i32::MAX as i64).contains(&app)
        || app == pid() as i64
        || app_uid != broker.as_ref().map_or(10000, surface::Broker::uid) as i64
        || profile != 2
        || sequence != 1
    {
        return Err(FAILED);
    }
    if apk {
        println!(
            "APK_CONTROL_OK pid={} app_pid={app} unauthorized_finish=1 phase={phase}",
            pid()
        )
    }
    println!(
        "ACTIVITY_THREAD_CLIENT_OK pid={} uid={} app_pid={app} seq={sequence} unauthorized_attach=1 original_looper=1",
        pid(),
        uid()
    );
    if let Some(broker) = broker {
        broker.run(app as i32, interactive)?;
        properties::wait(READY, c"finished", 30000)?;
        println!(
            "APK_LIFECYCLE_COMPLETE pid={} app_pid={app} seq={sequence}",
            pid()
        );
    }
    Ok(())
}
#[cfg(target_os = "android")]
fn main() {
    if let Err(e) = run() {
        eprintln!("ACTIVITY_THREAD_CLIENT_FAIL code={e}");
        std::process::exit(81)
    }
}
