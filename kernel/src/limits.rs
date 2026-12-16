// Kernel-wide process/scheduler capacity contract.
//
// A dynamic process slot owns the scheduler context, object-wait state, and
// kernel stack with the same zero-based dynamic index.  Keeping this limit in
// one module prevents the process table from accepting an identity for which
// the scheduler cannot construct (or later prove stopped) an execution slot.
// Four resident roles, the optional isolated renderer, and the worker
// pool. The short-lived package stage is replaced by the owning app.
#[cfg(feature = "apk-workers")]
pub(crate) const DYNAMIC_PROCESS_CAPACITY: usize = 5 + bndr_abi::android::installer::workers::SLOTS;
#[cfg(all(
    feature = "resident-platform-shutdown-runtime",
    not(feature = "apk-workers")
))]
pub(crate) const DYNAMIC_PROCESS_CAPACITY: usize = 9;
#[cfg(all(
    not(any(
        feature = "resident-platform-shutdown-runtime",
        feature = "apk-workers"
    )),
    feature = "androidbox-process0"
))]
pub(crate) const DYNAMIC_PROCESS_CAPACITY: usize = 8;
#[cfg(all(
    not(any(
        feature = "resident-platform-shutdown-runtime",
        feature = "apk-workers"
    )),
    not(feature = "androidbox-process0"),
    not(any(feature = "input-server-runtime", feature = "apk-pair"))
))]
pub(crate) const DYNAMIC_PROCESS_CAPACITY: usize = 7;
#[cfg(all(
    not(any(
        feature = "resident-platform-shutdown-runtime",
        feature = "apk-workers"
    )),
    not(feature = "androidbox-process0"),
    any(feature = "input-server-runtime", feature = "apk-pair")
))]
pub(crate) const DYNAMIC_PROCESS_CAPACITY: usize = 8;
pub(crate) const PROCESS_CAPACITY: usize = 1 + DYNAMIC_PROCESS_CAPACITY;
