//! Privileged runtime provider. Only the supervisor's controller may stop it.
use bndr_binder::*;
use bndroid_runtime_service::*;
use std::{cell::Cell, rc::Rc};

struct Runtime {
    api: Platform,
    instance: u64,
    stopping: Cell<bool>,
}
impl Runtime {
    fn request(&self, code: u32, input: &Parcel, out: &mut Parcel) -> Result {
        if input.int() != Ok(VERSION) || !input.end() {
            return out.status(IllegalArgument);
        }
        if !self
            .api
            .allowed(RUNTIME_CONTEXT, c"service_manager", c"find")
        {
            return out.status(Security);
        }
        match code {
            STOP => {
                if !self
                    .api
                    .allowed(RUNTIME_CONTEXT, c"bndroid_service", c"stop")
                {
                    return out.status(Security);
                }
                out.success()?;
                self.stopping.set(true);
                Ok(())
            }
            SNAPSHOT => {
                let (Ok(names), Ok(now)) = (system(), time::nanos(libc::CLOCK_BOOTTIME)) else {
                    return out.status(IllegalState);
                };
                out.success()?;
                out.put_int(VERSION)?;
                out.put_long(self.instance as i64)?;
                out.put_long(now)?;
                for value in [pid(), uid() as i32, calling_pid(), calling_uid() as i32] {
                    out.put_int(value)?
                }
                for name in names {
                    out.put_name(&name)?
                }
                Ok(())
            }
            _ => Err(UNKNOWN),
        }
    }
}

fn instance_id() -> Result<u64> {
    let mut bytes = [0u8; 8];
    loop {
        let n = unsafe { libc::syscall(libc::SYS_getrandom, bytes.as_mut_ptr(), bytes.len(), 0) };
        if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        let id = u64::from_ne_bytes(bytes);
        return if n == 8 && id != 0 {
            Ok(id)
        } else {
            Err(FAILED)
        };
    }
}
fn run() -> Result {
    let api = Platform::open().map_err(|_| 71)?;
    api.single_thread().map_err(|_| 71)?;
    let instance = instance_id().map_err(|_| 72)?;
    let state = Rc::new(Runtime {
        api,
        instance,
        stopping: Cell::new(false),
    });
    let service = state.clone();
    let binder = Class::define(RUNTIME_DESCRIPTOR)
        .map_err(|_| 73)?
        .endpoint(move |_, code, input, out| service.request(code, input, out))
        .map_err(|_| 74)?;
    api.require_sid(&binder);
    let fd = api.start_poll().map_err(|_| 75)?;
    api.register(&binder, RUNTIME).map_err(|_| 76)?;
    println!(
        "RUNTIME_SERVICE_READY pid={} uid={} instance={instance}",
        pid(),
        uid()
    );
    while !state.stopping.get() {
        api.dispatch(fd, -1).map_err(|_| 77)?
    }
    // The reply has been flushed before handlePolledCommands returns.
    println!("RUNTIME_SERVICE_STOPPED instance={instance}");
    Ok(())
}
fn main() {
    if let Err(code) = run() {
        eprintln!("RUNTIME_SERVICE_FAILED step={code}");
        std::process::exit(code)
    }
}
