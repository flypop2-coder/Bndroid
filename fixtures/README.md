# Native ABI consumers

The [no_std workspace](Cargo.toml) has five small Rust libraries. A library is
only the compilation unit here. The [host build tool](../tools/bndroid/src/apps/native.rs)
requests one position-independent object, then links the actual executable
or shared object with the installed Android NDK. Kernel types, AndroidBox
service crates and the Rust standard library stay out of these five targets.

| Input | Link contract | Temporary guest check |
| --- | --- | --- |
| [Linux entry](linux-arm64-probe/lib.rs) | Standalone static ELF, direct Linux arm64 SVC, no CRT | `scripts/check-linux-abi-runtime.sh` |
| [Static Bionic](bionic-arm64/lib.rs) | Real API 35 static CRT, Scudo and ELF TLS | `scripts/check-bionic-runtime.sh` |
| [Bionic PIE](bionic-dynamic/lib.rs) | Upstream linker64, libdl, libm and libc | `scripts/check-bionic-dynamic-runtime.sh` |
| [dlopen plugin](bionic-dynamic/plugin/lib.rs) | An independent TLS descriptor for each thread | `scripts/check-bionic-threads.sh` |
| [Counter JNI](art-runtime/app/native/lib.rs) | API 28, 16 KiB segment alignment, Android assets and JNI 1.6 | `python3 scripts/check-android-apk.py` |

The [entry stub](linux-arm64-probe/start.S) passes the original stack to
Rust. [Executable TLS](support/bionic.rs) uses local-exec relocations. The
plugin accesses its TLS via a descriptor that Android resolves at load time.
Stable Rust's standard thread-local runtime would change what these checks
measure. Constructors, destructors, file operations, synchronization and
application JNI methods are Rust. Intentional fault cases execute inside
disposable guest processes.

## Reproduce

Use the pinned Rust toolchain with the Android arm64 target and a local
[NDK](linux-arm64-probe/README.md). The no_std workspace uses pinned
`libc` definitions and `jni-sys`. Its builds are offline. Fetch dependencies
once if the Cargo cache is empty.

```sh
cargo fetch --locked --manifest-path fixtures/Cargo.toml
cargo fmt --manifest-path fixtures/Cargo.toml --all --check
cargo clippy --locked --offline --manifest-path fixtures/Cargo.toml \
  --target aarch64-linux-android --release --workspace --all-features -- -D warnings
```

Run the table commands individually from the repository root. The dynamic
cases require [local Bionic inputs](bionic-dynamic/README.md). The additional
`BNDROID_DYNAMIC_FAULT_CHECK=1 scripts/check-bionic-dynamic-runtime.sh`
case reads a page beyond EOF and checks reclamation. The Counter check
requires [Framework inputs](art-runtime/README.md). It runs a normally
signed APK, terminates a separate negative-case child, then reopens the
original package at a different library base and checks input and cleanup.

## Boundaries

The separate [ART workload workspace](art-runtime/native-probes) uses Rust
std on Android. Its executables query the platform through Binder, properties,
signals and other public entry points. Java files here implement example
Android apps or DEX payloads that exercise the original VM and Framework.
The [architecture tests](../tools/bndroid/src/architecture.rs) distinguish
those inputs from system implementations. Generated ELF files, CRT objects,
runtime images, reference inputs and temporary storage remain local.
