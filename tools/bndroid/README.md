# Bndroid host tools

The host has a separate [Cargo workspace](Cargo.toml) and lockfile.
Choose the local desktop triple explicitly because the repository
defaults to bare metal. No host crate links into the kernel.

~~~sh
host="$(rustc -vV | awk '/^host:/ {print $2}')"
export CARGO_TARGET_DIR="$PWD/target/bndroid-tools"
cargo test --locked --manifest-path tools/bndroid/Cargo.toml --target "$host"
cargo clippy --locked --manifest-path tools/bndroid/Cargo.toml --target "$host" --all-targets -- -D warnings
~~~

## Source ownership

| Binary | Responsibility | Platform boundary |
| --- | --- | --- |
| [launch](src/bin/launch/main.rs) | Parse the public CLI, Finder drops and four-language menu | Resolves one typed operation before a guest starts |
| [package-host](src/bin/package-host.rs) | Stage a signed application, select an indexed package set or copy a snapshot | Reads one JSON request. Uses local Build Tools for certificate verification and manifest inspection |
| [device-host](src/bin/device-host.rs) | Discover the SDK or own one temporary device until the client closes | Private stdin and stdout. No public listening socket |
| [build-shell](src/bin/build-shell.rs) | Rebuild the Home, Preview and Transfer APKs from source | Uses the installed SDK and JDK, plus Rust's linker for the launcher library |
| [framework-contract](src/bin/framework-contract.rs) | Read DEX interfaces and validate AIDL transaction IDs | Reads the local framework JARs against a reviewed schema |
| [check-windows](src/bin/check-windows.rs) | Validate ordering and ownership of window changes | Reads receipts from an AndroidBox run |
| [check-navigation](src/bin/check-navigation.rs) | Exercise the actual three-activity navigation APK on the custom kernel | Checks callbacks, depths, frame content and teardown |

The [architecture tests](src/architecture.rs) check component direction and
keep host and SDK dependencies out of the platform-independent Rust crates.
Built-in Android apps live in their own packages under `user`.
Host scenario scripts invoke these tools and assemble the reports.

## Front door

Both `.command` files call the same Rust executable. The second shortcut adds
the Android SDK selection and keyboard when opening dropped files. The
[argument grammar](src/bin/launch/options.rs) and [routing rules](src/bin/launch/route.rs)
are shared by both shortcuts. All 35 menus use the same operation table
and a [label catalog](src/bin/launch/labels.tsv) with four columns.

The adapter receives a single JSON plan through an unlinked descriptor.
The descriptor closes before the adapter starts any guest process.
This keeps the original standard input available for interactive choices
and keeps the plan out of the adapter's argument list. Command history
and the original command line can still contain the user's input.

## Package staging

[Snapshots](src/packages/snapshot.rs) open regular files without following a
final symlink, compare size and modification time and compute SHA-256 during
a bounded copy. The caller supplies an empty per-package directory, discards
it on failure and installs only the returned paths. Member names never form
destination paths. A separate module handles each of these steps.

1. [Container](src/packages/container.rs) reads a single APK, a directory,
   APKS, APKM or XAPK. Outer archives allow up to 128 entries. The
   [ZIP reader](src/packages/archive.rs) checks classic single-disk ZIP
   counts before accepting the archive. ZIP64 input is unsupported.
2. [Index](src/packages/index.rs) decodes a bounded build result from
   `toc.pb` with a dedicated [wire reader](src/packages/wire.rs).
   [Targeting](src/packages/target.rs) handles Android 16, arm64-v8a,
   320 dpi and the selected locale. Unrecognized targeting fails closed.
3. [SDK inspection](src/packages/sdk.rs), [signers](src/packages/signers.rs)
   and [manifests](src/packages/manifest.rs) check signed identities, versions
   and split relationships. AndroidBox rechecks the package with the guest
   Framework. An APK signature does not authenticate external OBB data.

The AndroidBox profile allows up to 128 MiB packed, 384 MiB unpacked and
160 MiB including extracted libraries, subject to the remaining image space.
The SDK profile allows 1 GiB per application and 3 GiB unpacked. The desktop
limits an SDK session to 16 external packages and 2 GiB of installation input.
Use only trusted applications and files. See the [input guide](../../docs/milestones/androidbox/APK_BINDING.md).

## Session ownership

[Configuration](src/avd/config.rs) defines a private AVD directory, a random
device name and a free console pair. [Startup](src/avd/setup.rs) waits for
Android and the package manager, checks API 36, applies the locale and
confirms gesture navigation. By default it also checks offline settings
before the first install. The original SDK image is opened read-only.

[Transport](src/avd/transport.rs) selects the session serial explicitly
and checks the matching AVD name before issuing a command. ADB remains
a local SDK dependency. The client cannot provide an emulator executable
or change the serial. [Framing](src/avd/protocol.rs) uses a JSON line and
explicit byte lengths. Binary replies such as PNGs are never interpreted
as text. Only the Transfer provider accepts input streams.

The [child owner](src/avd/process.rs) reaps its own emulator before
discarding the disk on normal exit, error or client EOF. This does not
guarantee cleanup after a host crash or forced termination of the supervisor.
Only the user-requested exports, host build cache and reports persist.
See [the SDK device guide](../../docs/milestones/androidbox/ANDROID_SDK.md)
for launch commands and Android-specific behavior.
