//! Verified bindings for app-private service processes. Only a manifest
//! index and its authenticated process name may select a worker.
use super::*;
use bndr_abi::android::installer::workers;

struct Entry {
    installed: usize,
    process: String,
    intent: Filter,
}

#[derive(Default)]
pub struct WorkerCatalog {
    entries: Vec<Entry>,
    bind: Option<Frame>,
    compatibility: Option<Frame>,
}

impl WorkerCatalog {
    pub(super) fn read(p: &Parcel, id: &Identity, catalog: &Catalog) -> Result<Self> {
        let count = bounded(
            p,
            0,
            if id.screen {
                catalog.services.len() as i32
            } else {
                0
            },
        )?;
        if count == 0 {
            return Ok(Self::default());
        }
        let bind = item(p)?;
        bind.seek(0)?;
        check(bind.name()? == id.name && bind.remaining() > 0)?;
        let tail = bind.take_slice(bind.remaining())?;
        let compatibility = item(p)?;
        let mut entries = Vec::new();
        let mut last = -1;
        for _ in 0..count {
            let index = bounded(p, last + 1, catalog.services.len() as i32 - 1)?;
            let installed = index as usize;
            let process = p.name()?;
            check(
                workers::private_name(&id.name, &process)
                    && catalog.local.iter().all(|s| s.installed != installed),
            )?;
            let intent = Filter::read(p)?;
            entries.push(Entry {
                installed,
                process,
                intent,
            });
            last = index;
        }
        println!("APK_WORKER_INDEX services={count}");
        Ok(Self {
            entries,
            bind: Some(tail),
            compatibility: Some(compatibility),
        })
    }

    pub fn empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn service(&self, pkg: &Package, p: &Parcel) -> Result<(usize, Frame)> {
        pkg.data()?.catalog.service(
            &pkg.id.name,
            p,
            false,
            self.entries
                .iter()
                .map(|entry| (entry.installed, &entry.intent)),
        )
    }
    pub fn process(&self, target: usize) -> Result<&str> {
        self.entries
            .iter()
            .find(|e| e.installed == target)
            .map(|e| e.process.as_str())
            .ok_or(BAD_VALUE)
    }
    pub fn compatibility(&self) -> Result<&Parcel> {
        self.compatibility.as_deref().ok_or(BAD_VALUE)
    }
    pub fn attach(&self, thread: &Handle, target: usize) -> Result {
        let name = self.process(target)?;
        let body = self.bind.as_ref().ok_or(BAD_VALUE)?;
        thread.oneway(APPLICATION_BIND, |tx| {
            tx.put_name(name)?;
            tx.copy(body)?;
            tx.put_long(time::elapsed())?;
            tx.put_long(time::uptime())
        })
    }
}
