# Native application-thread manager

This component starts the real application-thread registration path needed for
APK lifecycle support. `crates/bndr-sm/src/application_lifecycle.rs` owns launch
admission and lifecycle state. The Rust service links this allocation-free
crate directly and uses Bionic for the Android ABI.
Android Binder does not maintain a second permission or application database.

The service registers `activity` with the original ServiceManager and implements
the original `IActivityManager.attachApplication` transaction. It retains the
application's original `IApplicationThread` Binder and checks authenticated UID,
native launch profile and the supervisor-selected start sequence. Unknown
operations return `STATUS_UNKNOWN_TRANSACTION`; they are not successful no-ops.

The admitted thread receives `IApplicationThread.schedulePing(RemoteCallback)`.
Its original ActivityThread handler must run on the main Looper and send the
callback before native state becomes `Responsive`. The adapter authenticates the
callback's UID/profile and the per-launch endpoint/sequence. Standard Binder
oneway callbacks report PID zero, so the callback does not claim a PID that the
transport did not supply. The synchronous attach retains the actual process PID.
Death notifications carry the retained endpoint and launch sequence, preventing
stale notifications from revoking a later PID/endpoint reuse.
Application death also clears the shared readiness property before publication
of the terminal state, so the resident manager does not advertise a dead thread.

The current manager has one immutable launch permit per process.
The [default kernel profile](../../../docs/milestones/androidbox/APK_BINDING.md#reusable-apk-kernel)
binds the five manager identity arguments from a bounded host boot record.
The manager's credentials, service policy and executable remain compiled
into the guest. The native
policy library supports authorizing a later sequence after death; exposing that
through the resident supervisor/package catalog remains further work. Only Init
holds native process creation/termination authority. The Android adapter cannot
spawn or kill other native processes.

## Integration mode

ActivityThread's certificate-provider initialization loads Conscrypt JNI before
`attachApplication`. Extend the frozen Framework/service inputs from the same
installed SDK image (requires erofs-utils and e2fsprogs):

```sh
python3 scripts/extract-activitythread-inputs.py \
  --runtime .bndroid/runtime-inputs/framework \
  --system-image "$ANDROID_SDK_ROOT/system-images/android-36.1/google_apis_playstore/arm64-v8a"
```

This preserves the baseline receipt, verifies the SDK image hash and original
app_process/Conscrypt-jar anchors, then unwraps the factory compressed APEX in a
temporary directory. Only the original JNI dependency closure is added. The SDK
image is read only, and the original linker namespace policy stays unchanged.
Packaging refuses an incomplete Conscrypt closure before booting the guest.

```sh
BNDROID_ART_MODE=framework-activitythread scripts/check-art-runtime.sh
```

This launches original ServiceManager (UID 1000), native application manager
(1001), original `app_process64` with entry `android.app.ActivityThread` (10000),
and an owned controller (1002). There is no repository-owned Java entry or DEX in
this rootfs. AIDL transaction numbers and method signatures are extracted from
the verified frozen Framework DEX; the receipt records its source hash. Original
Framework binaries and service-context files are unchanged. An owned product
context overlay declares only the native application-control service.

The controller first verifies that its own identity cannot attach an application
thread. It then waits on the manager's granted readiness property and reads the
native responsive state. Init reaps the controller, terminates/reaps its own
application process, and waits for the manager to observe the genuine Binder
death. `--exit-on-death` ends the demonstration manager normally; otherwise it
retains its terminal state and continues serving queries. Init finally stops
its daemon. Evidence distinguishes two normal exits from two forced exits.

`Responsive` proves original ActivityThread registration and main-Looper message
dispatch. The attach-only profile stops there.

## Roles and spelling

The Android 16 `RoleManager` and `TextServicesManager` clients use
separate Binder endpoints. The build checks the AIDL signatures and
transaction IDs in the verified Framework and the permission APEX.
The manager can register the services and the app can find them.
The parser and display controller receive no grants to either one.

The offline session has no role controller or default handlers. Its
user-zero role availability and membership queries return false.
Membership also requires the caller's installed package name. The
default SMS package query returns a null string for user 0. The
spelling service has no enabled provider, current checker or subtype.
The enabled-checker list is empty. There is no spell-checking session,
role assignment, cross-user lookup or change to the input method.

With `./Bndroid.command --demo address --capture`, contact card v3
checks the dialer role, spelling setting, current checker and list
of providers. Its report requires the manager's transactions in order
and the result from the app process. The existing checks for edits,
notifications, clipboard operations and deletion run afterward.
The [SDK Contacts capture](../../../docs/milestones/androidbox/APK_PREVIEW.md#original-sdk-contacts)
also checks the default SMS package lookup when showing contact details.
No SMS activity or messaging service is installed.

## Launch requests

[The Rust preparer](../stage/src/spec.rs) decodes a bounded launch request
from the read-only session properties. It checks the request digest,
the selected public, enabled and permission-free component in the
default process, and the same parsed filter for DEFAULT and Android
IntentFilter.match. [The task builder](../stage/src/tasks.rs) sends
the explicit ACTION_VIEW, ACTION_SEND or ACTION_SEARCH with NEW_TASK
in a platform LaunchActivityItem. The template for a subsequent
same-app handoff excludes user extras. No new Binder endpoint or
grant is involved. Plain MAIN launches retain their existing path.

[Preview](../../android-preview/Preview.java) verifies the first Activity's actual
Intent before calling the app's onCreate. Its marker includes the
component, kind and digest. The host binds it to the application PID,
the parser receipt and the interval between dispatch and the first
frame. See the [launcher options](../../../docs/milestones/androidbox/APK_PREVIEW.md#open-an-app-with-a-request)
for limits and storage precautions.

## Read-only document provider

With [`--open-file`](../../../docs/milestones/androidbox/APK_PREVIEW.md#open-a-read-only-file),
the host puts one verified snapshot at a fixed read-only guest path.
The package parser checks the bytes, length and UTF-8 display name,
confirms that the launch request points to that content hash, and
rejects a duplicate authority or a mapped TCP session.

[LocalProvider](../../android-preview/LocalProvider.java) installs an in-process
ContentProvider transport in ActivityThread. The document and contacts
adapters share this registration path. [LocalDocument](../../android-preview/LocalDocument.java)
matches a single content URI. It answers getType and OpenableColumns
queries and returns a fresh seekable ParcelFileDescriptor in read mode.
The display name and URI cannot select a different path. The provider
exposes neither an external storage path nor a writable descriptor.
The target process has the read-only copy, so this is suitable only for
an app trusted with the whole input.

The preview logs the first successful open separately from registration.
Both receipts contain hashes and metadata. No display name or payload is
required in either marker. The notebook reads through ContentResolver,
decodes UTF-8 on a worker and checks the restored text after a save.

An explicit temporary media request also registers the media authority
for the session. The package parser verifies the declared platform
permissions and passes the read grants through the version 31 handoff.
The provider exposes a single row with ID 1 and an alias for the same
read-only snapshot. It supports a small set of equality predicates.
No host gallery is mounted.

## Task overview

[PhoneShell](../../android-preview/PhoneShell.java) owns the edge gestures in interactive
windows and in the dedicated gesture capture. The bottom swipe requests
a pause on the current top token. The manager waits for the application
to acknowledge pause and stop before exposing the overview. A tap sends
the matching resume transaction. On long swipes the foreground Activity
calls `moveTaskToBack(true)` through Android's original client controller.
An app can make that call directly once the shell has a display. The
manager validates the token, task depth, caller and idle state. The
pre-pause callback distinguishes this request from ordinary child
navigation. [Home](../../android-preview/TaskHome.java), the calculator, Control Center
and Recents share one stopped task. Changing tools does not trigger
spurious resumes. The stopped window returns to the same Activity and
editor. A card dismissal resumes and then finishes
that Activity through the normal lifecycle. The preview keeps a scaled
in-memory thumbnail unless the window or an active panel uses FLAG_SECURE. It releases the
thumbnail on return or detach.

In a paired session each task has its own display broker. The broker
submits a 128 × 128 icon and an optional 468 × 1040 RGBA preview. Only
the icon can be read by the other owner. The kernel copies the preview
directly to the [device scene](../../../kernel/src/linux_recents.rs) after
the app buffer has been consumed. It clips the rounded corners, applies
the same dimming and restricts the other card to the carousel track.
Presentation requires both tasks to be stopped. Resuming, retiring or
replacing a task clears its retained preview. This protects the other
task's memory from the foreground APK. A compromised app could still
forge its own preview because the adapter runs in its process.

## Replacing the caller

If an Activity launches another page and immediately calls finish, the
manager can retire the caller during the pending transition. The Rust
lifecycle policy binds this request to the caller and child tokens. It
requires pause, stop and destruction callbacks in order before promoting
the child. The original display stays attached. A parent below the retiring
Activity retains its token. Replacement is disallowed for unresolved
result requests. The window check accounts for each promotion separately
from normal child attachment.

## Session photo album

[LocalAlbum](../../android-preview/LocalAlbum.java) serves the verified numbered images
from the temporary read-only volume to the app's MediaStore client.
[AlbumFilter](../../android-preview/AlbumFilter.java) implements a limited predicate
grammar. Unsupported selections return no rows. The same guest paths work
with directory-based decoders. They expose only staged bytes and are
independent of host filenames. This gives the app access to any EXIF data
in the selected photos. See [album usage](../../../docs/milestones/androidbox/APK_PREVIEW.md#temporary-photo-album).

## Session document picker

The [document panel](../../android-preview/DocumentPicker.java) routes implicit
OPEN_DOCUMENT, GET_CONTENT and image selections with a result request
from the current Activity. It uses ActivityThread to deliver the result
to the original token, result recipient and request code. Filtered slots
keep the original ordering in the list. Multiple choices preserve tap
order in ClipData. Cancellation returns no URI.

The Rust preparer verifies up to eight explicit source snapshots against their
size, digest, display name and MIME type. The APK cannot enumerate the
backing paths. Only the manager reopens a numbered input for reading.
The chooser, provider and APK share a process, so any selected APK must
be trusted with **every** staged file even when the chooser is dismissed.

With temporary document creation enabled, the private provider can return
a new read/write URI. Android mode flags apply to a fresh private file.
Grants retained by the provider last until process exit. They never extend
to an imported file's host path, nor are they reloaded across boots.
Optional export uses one fixed temporary volume leaf and the same
independent size and digest validation as outgoing shares. User-supplied
display names and APK-supplied titles never become host file paths.

## Package lifecycle

The [APK binding profile](../../../docs/milestones/androidbox/APK_BINDING.md)
adds a privileged parser and two native package interfaces. The manager
checks the parser identity separately from application authority. It admits
one publication while awaiting attachment, then retains the app, package,
launcher and bind parcels. Parcel ownership keeps shared memory alive after
the parser's VM exits. Unknown transactions fail. The app may read its own
record and the platform split-permission metadata. Only the controller and
the parser may discover the private control service.

Before parsing, the staging VM checks [factory Aconfig defaults](../../../docs/milestones/androidbox/APK_BINDING.md#factory-feature-flags).
It reads a bounded sample from the SDK through the public Android
flag API. This runs once in the short-lived parser. The target app
starts its own Framework on the same read-only tables. The host checks
that both processes report the same flag packages from all 23 APEX
modules before application attachment. The permission service uses the
same defaults for [target SDK permission splits](../../../docs/milestones/androidbox/APK_BINDING.md#target-sdk-permission-splits).
The parser passes implicit declarations through to PackageInfo. The
session grant checks remain separate.

The version 31 handoff includes a verified [session catalog](../stage/src/catalog.rs).
For larger apps the [parcel writer](../stage/src/parcel.rs) splits the completed
handoff at record boundaries, including between complete Activity
destinations. Each part carries up to 512 KiB. The manager
accepts up to eight consecutive parts from one authenticated parser PID,
with a total limit of 2 MiB. It duplicates Binder references and descriptors
with Parcel.appendFrom, verifies offsets and total bytes and runs the
ordinary package validator only after complete reassembly. An incomplete
transfer never registers an application. Smaller apps use a single transaction.
The Binder window and per-record limits stay unchanged.

Framework verifies the signing history before publication and compares the
current signers with the SDK verifier. The manager supports self-only UID,
installation and certificate queries. The parser receives only the split
permission query on the permission endpoint. The attached app may inspect
permission descriptions and denial state. The platform callback handles
unrequestable permissions without posting a grant request to another app.
The catalog also holds plain same-package Activity, provider, receiver
and service resolutions. Discovery grants no launch or binding rights.
The package parser serializes the
selected launcher’s matching MAIN queries. The same portrait and single-touch
features populate both the application shared memory and Binder service.
See [package queries](../../../docs/milestones/androidbox/APK_BINDING.md#session-package-queries).

A capture can opt into [View checks](../../android-preview/Flow.java) through a
[digest-bound script](../../../docs/milestones/androidbox/APK_PREVIEW.md#opencalc-and-local-interaction-scripts).
Normal window sessions do not construct a script observer. Activity display
preferences are stored per current token. This always-on virtual display
has no host wake, lock or unlock capability.

[Split verification](../stage/src/splits.rs) checks the original package parser's
ordered split paths, DEX flags, feature dependencies, configuration
parents and isolation policy against the host receipt. The original
Framework resolves the class loaders and assets for each Activity.
[Install-time features](../../../docs/milestones/androidbox/APK_BINDING.md#install-time-feature-modules)
may supply the launcher, same-package Activities, services, receivers
and providers within the admitted process.

The installed catalog includes Framework-encoded StorageVolume and
VolumeInfo records for one primary emulated volume. The application
can discover its [temporary directories](../../../docs/milestones/androidbox/APK_PREVIEW.md#temporary-application-files)
via StorageManager and Context. The kernel creates and enforces the
package roots. The mount service cannot write on a caller’s behalf.

[Local Android services](src/services.rs) handle explicit starts and bindings
from the attached application. The parser supplies an additional list of
eligible ServiceInfo indices, Android's compatibility record and exact
typed Intent templates. Service declarations with separate processes,
component permissions or special execution flags other
than FLAG_STOP_WITH_TASK remain outside that list. The manager checks
the calling application, user, declared component and optional Activity
token before issuing transactions on IApplicationThread.

The [lifecycle owner](../../../crates/bndr-sm/src/android_service.rs) tracks
eight live instances with up to 32 pending starts and eight connections
per instance. Repeated starts have ordered IDs. Clients share one published
Binder per explicit component, including null publications. The first bind
supplies the Intent. The last unbind may request onRebind. Stop requests
retain bound instances until the final client leaves. On root finish,
the manager drains service destruction acknowledgements before scheduling
the final Activity pause. There is no foreground-service notification,
isolated service, restart after process death or cross-app connection.

[Offline services](src/system/mod.rs) serve AppOps, legacy identifier denial,
TrafficStats and ConnectivityManager in a guest with no network adapter.
Only the manager may publish those endpoints. The attached application
may discover them, subject to its manifest grant for network state.
The [network stage](../stage/src/network.rs) encodes a default request
template when the app has that grant. Each listener uses a distinct ID.
Release compares the full request before dropping the retained Binder
objects. In [mapped sessions](../../../docs/milestones/androidbox/APK_BINDING.md#virtual-android-network)
the catalog also holds a Network, NetworkInfo, NetworkCapabilities,
LinkProperties and an IMessenger callback template. The manager patches
the matching request ID into the callback before one-way delivery.
The kernel remains responsible for every socket destination.

The package stage sends a separate decision for the normal INTERNET
permission. After verifying the Looper callback the manager issues
one [process-local socket decision](../../../docs/milestones/androidbox/APK_BINDING.md#process-private-loopback)
before `bindApplication`. This permits an application's own threads
to exchange streams. The default build keeps all traffic inside the
guest. An explicit [TCP mapping](../../../docs/milestones/androidbox/APK_BINDING.md#one-tcp-service)
also requires this grant. The manager cannot add a destination or
change the endpoints selected by the launcher. In that profile, the
same grant permits Bionic to [resolve the selected names](../../../docs/milestones/androidbox/APK_BINDING.md#host-names-and-https).
Android still owns TLS verification and app-specific trust rules.
The manager reads aggregate [mapped traffic counts](../../../docs/milestones/androidbox/APK_BINDING.md#traffic-accounting)
from the kernel. Only the calling UID can query its per-UID counters.

The session exposes its own process identity, a singleton running process
list, no prior exits and up to 64 manifest ServiceInfo records. No Android
Service is started by these queries. Notification cancellation for the
current user observes an empty set of posted notifications. Wake locks
require the normal WAKE_LOCK permission. The manager holds up to 16 remote
Binder tokens for partial wake locks, releases them on request and drops
any remainder at teardown. The VM stays awake for the session regardless
of these tokens. There is no host wakeup or background execution grant.
The thermal service required by PowerManager reports no guest throttling,
delivers the current state to up to eight registered listeners and returns
NaN for hardware headroom forecasts. No host temperature is read.

The handoff also includes a bounded directory of same-process providers.
Exported and multiprocess flags are retained as metadata for providers in
the default process. Only that process installs a copy. All live endpoints stay local.
The manager validates ordered provider publication against the
trusted parser records and the attached thread before finishing the bind.
It serves package queries from those records and never exposes live
provider handles. The preview separately admits one input method client
on display 0. The client and fallback connection are released at teardown.
[WindowInput](../../android-preview/WindowInput.java) dispatches the same pre-focus,
post-focus and dismissal hooks as the frozen Android 16 ViewRootImpl.
InputMethodManager creates the editor connection and manages restarts.
A process-local adapter answers only startInputOrWindowGainedFocus
with the platform's NO_IME result and the client's own start sequence.
It keeps editor metadata and surrounding text in the app process.
Other client operations still go through the original service. The
keyboard borrows the connection only for a matching, active, main-thread
editor. Framework owns deactivation. Each window's InsetsController
tracks requested visibility separately from delivered inset geometry.
The preview handles visibility updates for its own display. When the
Framework supplies a tracking token, the display acknowledges it after
presentation, or cancels the request if superseded or focus is lost.
The [composition strip](../../android-preview/CompositionBar.java) is opt-in for
ordinary text fields. Pinyin stays in the preview until a selection.
[Japanese romaji](../../android-preview/Kana.java) and [Korean two-set](../../android-preview/Hangul.java)
use setComposingText on the focused connection. A change of focus finalizes
inline text, discards uncommitted Pinyin and resets the input mode. The
preview checks the live TextView transformation and input flags before
displaying candidates. The software ViewRootImpl publishes a bottom IME
source for the visible keyboard and its controls. Framework inset dispatch
updates app listeners and attached window state. The floating keyboard at
the opposite edge has no bottom inset. This covers the local Android 16
software windows. It does not install or bind an external IME service.

The preview also registers the platform `input` service. Only the admitted
app can enumerate its two static devices, query keyboard capabilities and
register a change listener. No hardware handles are exposed. The parser
builds a virtual US keyboard and a 720 × 1600 touch device on display 0.
[Input setup](../stage/src/input.rs) encodes the Android 16 key map, reads it
back with the original native KeyCharacterMap creator and checks its
modifier behavior. The app verifies those devices through the platform
InputManager before the first frame. Android menu panels and the focused
editor use the same key map. There is no global injection or hotplug
support.

The [Activity stage](../stage/src/display.rs) also supplies the window
service with a Framework-serialized display size, stable insets and
InsetsState. Only display 0 exists. A window query with a token must
refer to this launch's root or current child. Tokenless display contexts
may read the same static geometry. No record grants access to a window
session or display surface. The preview applies this geometry to Android's
InsetsController and checks both current and maximum WindowMetrics before
showing each new decor. Keyboard and pointer navigation use the display's
session-local touch mode.

After the original handler acknowledges the ping, the manager changes
Responsive (3) to BindingApplication (5), supplies the timestamps and sends
bindApplication. Only the matching synchronous finishAttachApplication
transaction can enter Bound (6) and publish readiness. Death can interrupt
either phase. A new sequence cannot use an earlier completion or death
callback. See the Rust lifecycle tests for stale, foreign, duplicate and
out-of-order transitions.

In a software window, the manager also retains separate pause, stop
and destroy transactions. After the Activity reaches Started (8), a
synchronous finish request for the resumed task enters Pausing (9).
The original ActivityThread reports activityPaused synchronously and
activityStopped and activityDestroyed through one-way callbacks. Each
accepted report advances one phase through Stopping (10), Destroying
(11) and Finished (12). The manager publishes completion on the same
protected property. The controller waits for both window release and
that completion before exiting. Death during any step fails the session.

The root Activity has no result recipient. The manager
rejects a result Intent and discards the bounded final stop record.
Back uses the application's IRequestFinishCallback, allowing the Activity
to consume Back before Android requests completion.

## Empty user profile and component overrides

The authenticated app can ask the original Android AccountManager for user
0's accounts and authenticators. Both collections are empty. A feature query
receives an IAccountManagerResponse callback with a Framework-encoded typed
array under KEY_ACCOUNTS. The app-side AccountManager posts the local listener
update. No account credentials, authenticators, secondary profiles or mutable
sync sources are present. CrossProfileApps reports no targets or interaction
rights. The content service requires the corresponding manifest-declared
READ_SYNC_SETTINGS or READ_SYNC_STATS normal permission for protected reads.
No write permission or external sync operation is supported.

UserManager returns the sole enabled user with serial 0. RestrictionsManager
and UserManager both expose empty restriction Bundles for the admitted
application. The UI mode service mirrors the launch configuration and
accepts the Framework's USER_NULL sentinel for global contrast. Mode changes
and approval requests are unavailable. These services hold no host data.

The parser records up to 512 distinct component class names before filtering
launch targets. The manager accepts default, enabled and disabled settings only
for these names, the calling package and user 0. Overrides affect matching
component queries and new Activity or Service requests. Disabled entries are
visible to MATCH_DISABLED_COMPONENTS queries. Existing Service instances can
still stop. The original installation snapshot and running components are not
rewritten or restarted. Enabling a component cannot add launch rights or
templates excluded at installation. Overrides disappear at shutdown.

## Temporary AppSearch

Before Application.onCreate in a display session, [LocalSearch](../../android-preview/LocalSearch.java)
attaches a process-local Android 16 IAppSearchManager to a Binder in
the service cache. The Framework still creates AppSearchManager,
AppSearchSession and SearchResults and dispatches their callbacks.
Each call checks the attributed package, UID, user and target package.
There is no remote service publication or external index. Unsupported
operations return failures through the Android result or batch callback.

[SearchIndex](../../android-preview/SearchIndex.java) holds up to eight temporary
databases per process. Each accepts up to 64 schema types within 128 KiB,
256 documents, 64 KiB per document and 512 KiB of serialized document
data. Documents are keyed by namespace and ID. The adapter validates
property types and cardinalities, expires TTLs, checks incompatible
schema changes and copies document parcels on input and output.
A direct executor can call the service again from a result callback.
Callbacks run after releasing the index lock.

Queries support words, field-qualified terms, exact or prefix matching
on indexed strings, filters, top-level projections and basic score,
time and usage ordering. A global query covers the caller's own databases.
There are eight live page cursors per process. Android closes or advances
each cursor by token. This is a bounded in-memory scan. It has no Icing
backend, advanced query language, detailed relevance scoring, external
visibility, durable indexes, observer registration or blob service.
The [notebook](../../../docs/milestones/androidbox/APK_PREVIEW.md#find-a-saved-version)
rebuilds its session index from committed SQLite rows.

## Temporary contact permissions

The optional [temporary address book](../../../docs/milestones/androidbox/APK_PREVIEW.md#temporary-address-book)
adds a three-bit grant mask to the verified catalog for screen sessions.
The parser checks the requested platform permissions and their protection
levels. An opt-in session needs READ_CONTACTS. WRITE_CONTACTS and GET_ACCOUNTS
are independent. AppOps, permission queries and the installed package flags
agree on the requested subset. A declared authority or class collision
aborts installation. The adapter has no host bridge or external provider.

The preview attaches a non-exported Android ContentProvider before
Application.onCreate. ActivityThread holds its local transport. The same
process owns all rows. [ContactStore](../../android-preview/ContactStore.java) uses
an in-memory SQLite database with foreign keys, strict query builders
and transactional writes. Provider metadata, observer routing and write
access are confined to this installation. The session logs grants and
operation markers without recording field values in the adapter.

The [vCard option](../../../docs/milestones/androidbox/APK_PREVIEW.md#import-selected-vcards)
feeds a checked, length-prefixed UTF-8 payload through the same temporary
image as the signed application. The parser and preview recheck the digest.
[ContactImport](../../android-preview/ContactImport.java) commits all initial rows in
one transaction before the provider is visible to the app. Read-only apps
can inspect those rows but their writes still require WRITE_CONTACTS.
Directory and filter queries that combine personal and managed contacts
return local data only. Work-profile-only endpoints have no rows. An
address book index follows the cursor's selection, sort and limit.
PhoneLookup reports the contact ID and data ID separately. On inserts
and edits that omit a normalized number, the provider derives it from
the phone field. This does not overwrite DATA4 on other MIME types.

## Content and time observers

The [content endpoint](src/system/content.rs) checks caller identity, user 0, target SDK
and the package's provider authorities. It permits registration on read-only
settings. A notifyChange call must name only installed provider authorities.
The [Uri decoder](../../../crates/bndr-sm/src/android_content.rs) matches complete
path segments and rejects ambiguous authorities, escaped separators and
embedded objects. At most 32 registrations and 16 changed URIs per request
are supported. All URIs pass validation before the first onChangeEtc.
The callback carries only the matches for this registration. There is
no external sync or cross-package dispatch.

When a coroutine releases its observer after the last Activity's
destruction, the dispatcher still allows the same live process to
unregister it. This requires the exact PID, UID, launch sequence and
profile. The normal interface and payload checks still apply, including
the sync permission check. The exception grants no new subscriptions
or change notifications and expires at process death.

[Dynamic receivers](src/events/receivers.rs) are bounded to 32 application endpoints.
For user 0 the manager parses actions, categories, schemes, MIME types,
scheme-specific parts, authorities and paths. The guest emits broadcasts
without data or categories. Subscriptions requiring data receive none of
these, even for a sticky query. Separate filters on the same endpoint
retain their own matching actions. IntentFilter extras and relative URI
groups remain unsupported. The manager dispatches TIME_TICK
on minute changes, using the verified Framework Intent, the guest wall
clock and the app's scheduleRegisteredReceiver endpoint. The only sticky
Intent is BATTERY_CHANGED. Querying it with a null receiver returns the
same power source as the initial registered callback. The session uses
external power and has no battery. Charge estimates and battery properties
are unavailable. No host power information is connected.
A TextClock registers for time and time-zone changes and for the read-only
format setting. Its own Handler drives normal display updates.

Local [broadcast filters](../../../crates/bndr-sm/src/android_broadcast.rs)
store exact action names under the attached package prefix. Each receiver
can hold 64 actions within 4 KiB. Registering another filter extends the
set atomically. One unregister releases the whole set. The parser supplies
an implicit and a package-scoped Intent template. The manager substitutes
a checked String8 action, validates the optional scalar Bundle and compares
all other bytes. An unprivileged app cannot send a system event through
this path. Only the attached application thread receives callbacks.
The manager records counts without action names or extra values.

An unordered package-targeted send with no installed recipient can complete
without delivery. The Rust parser compares the binder-free parcel against
the original external Intent template. It checks the two String8 fields,
routing flags, null component and remaining fields. The normal broadcast
tail must still name user 0 and exclude permissions and callbacks. This
path never looks up a local receiver and cannot create a PendingIntent.

The [alarm endpoint](src/events/alarms.rs) supports up to 32 live one-shot listener
alarms on RTC or elapsed time. The manager includes the nearest deadline
in its Binder wait. It supports replacement and cancellation, delivers
IAlarmListener.doAlarm and releases each in-flight callback on completion
or timeout. Session exit drops all alarms.

Explicit manifest broadcasts use the original scheduleReceiver transaction.
The manager selects from a maximum of 64 same-process enabled receiver
templates with no permission or split requirement. An explicit target
replaces dynamic matching. The parser supplies both ActivityInfo and
CompatibilityInfo. The Android framework constructs the receiver and
posts it to the main Looper with unordered delivery and no result handshake.
The receiver's enabled setting is checked again at delivery.

[Immutable PendingIntent broadcasts](src/events/senders.rs) use up to 32 independent
Binder tokens owned by the same application manager. Request code, action,
component, identifier, one-shot status and package scoping determine identity. Only an authenticated
call from the attached app can obtain, cancel, query or send a token. The
manager stores the verified flat Intent and looks up receivers at delivery.
Each token may carry one non-wakeup, inexact RTC or elapsed-time deadline.
Canceling a deadline keeps the token usable. Canceling a token drops both.
The session cannot wake processes, repeat alarms or change the wall clock.

## Foreground-only work

The [offline service adapters](src/system/mod.rs) also export JobScheduler and
ShortcutManager through the original service registry. Only the package
process can call them. The app can list and cancel jobs in named and
default namespaces. There are no pending jobs or job history. A job
submission returns RESULT_FAILURE and releases the parcel without
executing the target or retaining callbacks. An invalid job ID has reason
-2. Dynamic and pinned shortcut lists are empty. Enabling, disabling or
removing IDs checks the calling package and user 0. There are no matching
records to change. Disabled messages may use plain text. The session cannot
publish launcher shortcuts or accept a pin request.

AppWidgetManager has no active host, enabled widget registry or RemoteViews
cache. Same-package widget ID and option lookups are empty, and the manager
does not accept pinning. The original Framework probes inheritance in a
background task. The service accepts only the empty component array produced
by an empty provider listing. The staged catalog can retain up to 64
same-package widget declarations, each with up to 32 metadata keys. A
provider can select an alternative declared resource or restore the
default with a null key. An unknown key, disabled provider or foreign
package leaves the selection unchanged. The selection expires with the
session. No widget host or RemoteViews is created.

## Session configuration

The privileged parser checks the selected locale and effective Android
time zone against the launch specification. The same Configuration
supplies the bind and launch transactions. The current display is locked
to daytime. Application mode requests for daytime or following the local
policy keep this configuration. Forcing night mode is unsupported.
Preview records the first
Activity's effective values separately. The manager accepts the original
one-way reportActivityFullyDrawn call from the top token. That app signal
does not replace the display broker's frame acknowledgment.

## Foreground panels

The [panel host](../../android-preview/PanelHost.java) adapts the framework's WindowManager
interface to the foreground software display. Activity and application
context popups share one owner list. Additional ViewRootImpl trees have
their own bounds, focus, dirty rectangles and drawing callbacks. No remote
window session, graphics allocator or application input-channel grant is
needed for this subset. See [application panels](../../../docs/milestones/androidbox/APK_PREVIEW.md#application-panels).

## Session clipboard

The [clipboard endpoint](src/system/clipboard.rs) is registered by the manager. Only
the admitted application can discover it. Each synchronous request checks
the authenticated process and profile, package, user 0 and device 0. A
single 64 KiB flat request can carry one plain-text item. The manager
excludes Binder objects and file descriptors before the [Rust decoder](../../../crates/bndr-sm/src/android_clip.rs)
checks TextUtils strings, null termination, MIME type, description and item
fields. Text from an Editable can have a span terminator but no serialized
spans. The manager timestamps accepted writes, marks classification as
unavailable and keeps only the typed clip. It sends change notifications
to at most eight distinct Binder listeners. Clear and process teardown
release the value. No host clipboard or shared device file is involved.

In paired sessions the [guest clipboard](../../../kernel/src/linux_clipboard.rs)
authorizes only the active task's manager. An object-free copy goes into
a versioned snapshot. The other manager receives a pending change when
its task is restored. The kernel drops the snapshot with the last guest
process.

## Paired text sharing

The parser checks the launcher against Android's DEFAULT, SEND and
`text/plain` filter rules. A matching exported, permission-free root gets
a separate NewIntentItem template with the peer as its referrer. Only
the receiving manager can register this destination on a stopped root.
The sending manager can submit a single Bundle containing a String with
the key `android.intent.extra.TEXT`. Both the Binder adapter and the
[kernel handoff](../../../kernel/src/linux_share.rs) exclude object transfers.
The kernel validates the complete Bundle, holds one pending payload and
waits for the sender to stop before switching foreground ownership.
The receiving manager consumes the payload once. It patches its own
template and schedules NewIntentItem followed by ResumeActivityItem.
The [share sheet](../../android-preview/ShareSheet.java) runs inside the sending app.
Use trusted software since this UI is not a separate security boundary.

## Session notification channels

The [channel adapter](src/system/channels.rs) retains up to 16 ungrouped channel records
and 48 KiB of flat Parcel data. The [Rust decoder](../../../crates/bndr-sm/src/android_channels.rs)
validates a complete inline list before any update becomes visible. It checks
the Android 16 channel class, text, sound, audio attributes, single-channel
boundaries and list terminator. The adapter clears the bypass-DND field and
rejects remote list retrieval, objects, conversation metadata, nested bundles
and vibration effects. Reusing an ID replaces its in-session record. There
are no persistent user settings or deleted-channel history. Queries and
deletion are package-local for user 0. Posting stays disabled by default.

A worker may still be creating channels when its last Activity is
destroyed. While the original process is draining, the same synchronous
caller and launch sequence can finish channel creation and read channel
or group metadata. The normal decoder, package check and session bounds
still apply. This allowance excludes deletion, posting, cancellation,
toasts and display operations. Death of the registered Binder endpoint
ends the allowance.

An explicit local notification session requires the installed manifest
to request Android's POST_NOTIFICATIONS permission. The native service
checks calling credentials, package, operation package and user, then
stores up to eight notifications and 48 KiB total. Replacement uses the
nullable tag and ID. Only this app can query its records through
NotificationManager. The service forwards the original parcel to that
same caller, so application objects are decoded in the app process.
The [shade](../../android-preview/NotificationShade.java) filters channels, shows
plain text and can invoke immutable in-package broadcast tokens.
It never inflates RemoteViews or forwards data to the host. All records
are released when the package exits.

## Foreground text toasts

The [notification endpoint](src/system/notifications.rs) supports the Android 16
INotificationManager text toast protocol for the admitted package on
display 0. It validates a flat TextUtils payload independently of the
token and callback objects. A FIFO holds up to five tokens. The display
adapter [draws the head](../../android-preview/ToastOverlay.java) on the software Canvas
after the app decor and never creates another input target. The preview
grant reports only changed text. Acknowledging presentation starts a
monotonic two or three-and-a-half second timer. Cancellation or expiry
requires a clean frame before onToastHidden and queue advancement. The
manager drops pending tokens on cancellation or teardown. Toast delivery
does not confer posting rights or policy access. Custom Toast windows are
unavailable.

## Same-package navigation

In preview mode the manager also registers `activity_task`. The parser
records up to 24 enabled, non-alias Activities in the same package,
UID and process. Standard and singleTop are allowed throughout the
task. A singleTask entry or an ordinary same-affinity singleTask
destination is eligible. Targets requiring a permission are excluded.
Each record includes a Framework-serialized explicit Intent, ActivityInfo
and a launch transaction. The manager validates the caller, package, foreground
token and entire Intent before accepting a start. It returns Android's
class-not-found result to an invalid destination.

For a [package-directed action](../stage/src/intents.rs), the parser
matches default filters using the platform's IntentFilter before selecting
eligible targets. A second matching Activity invalidates the action.
Each admitted row holds three Android encodings, for PackageManager lookup,
start and explicit delivery. Only a verified scalar Bundle can move from
the start template into the delivery template. The action and package
survive delivery, and Android receives the resolved ComponentName.
The manager links the row to an existing task destination and checks the
current component state at every start. The startup exception for a nested
MAIN Intent applies only to a direct component call.

An explicit child of a resumed Activity can also receive a
[local content URI](../../../docs/milestones/androidbox/APK_PREVIEW.md#local-content-addresses).
The adapter isolates the flat action, address, MIME and identifier
prefix. The [Rust decoder](../../../crates/bndr-sm/src/android_content.rs)
checks the Android 16 String8 encodings, padding, URI kind and path.
The manager matches the authority to an enabled installed provider
or an admitted temporary provider. The remaining bytes still have to
match both sides of the parser's Bundle slot, including the component
and flags. Startup, result and action-only templates stay separate.
The manager logs a successful data start without its URI or values.

Version 30 uses one [measured Intent template](../stage/src/filters.rs)
per explicit target. The parser compares the Framework's typed Parcels
with and without extras and with a known flag mask. Both pairs must
differ at exactly the same aligned word. The manager checks that slot,
applies the [Rust launch policy](../../../crates/bndr-sm/src/android_navigation.rs)
and matches the rest of the Parcel against the installed template. A
validated URI prefix can change the position of the word on input.
A new launch flag combination does not need its own template.

For [singleTop](../../../docs/milestones/androidbox/APK_PREVIEW.md#reusing-the-foreground-activity)
delivery, the Rust owner requires the resumed token and an idle task.
The manager holds one verified Intent through a pause and reuses the
same token for NewIntentItem and ResumeActivityItem. The parser creates
the ReferrerIntent with the installed package and a null caller token.
The adapter replaces only its typed Intent prefix. The original launch
and result request stay in the task. The existing software window gets
focus again after resume. This works at the stack limit because no
child is allocated. A second transition during delivery is rejected.

For [singleTask](../../../docs/milestones/androidbox/APK_PREVIEW.md#returning-to-the-task-root)
the parser and manager check eligibility against the installed entry
and ordinary task affinity independently. Once the caller matches, the explicit route adds
`NEW_TASK` to the delivery copy at the measured flag offset. For
package-directed actions the Framework makes that copy during staging.
For a resumed caller, the existing root must still have the requested
component. On initial creation a splash screen may instead open a distinct
ordinary destination with no result or nested forward. If the splash finishes,
the destination receives a new root token after the splash is destroyed.
A miss never pushes a duplicate instance or creates a task in another process.

The install record includes the [ordinary task](../../../crates/bndr-sm/src/android_navigation.rs)
bit for every candidate. A paired `NEW_TASK | CLEAR_TASK` can replace
a matching local task after resume. The manager validates the current
root's affinity as well as the destination and checks every live result
link. The clearance state machine retires the root last. The old token,
window preferences, description and size record are dropped. The new root
enters with the requested extras, component and flags, even if that
component also occurred higher in the old stack.

An explicit `FLAG_ACTIVITY_CLEAR_TOP` searches for the nearest existing
target in the task. With `singleTop` or `FLAG_ACTIVITY_SINGLE_TOP` the
manager removes the intervening children, then delivers a new Intent to
the original instance. A standard target is destroyed and relaunched
with a fresh token at the same depth. Each removed Activity acknowledges
destruction, including stopped ancestors. No intervening Activity receives
an artificial resume. A transition that would discard a pending result
is rejected.

[Reordering](src/tasks/reorder.rs) selects the nearest existing instance
of the explicit destination for `FLAG_ACTIVITY_REORDER_TO_FRONT`. The
manager waits for the old top's pause and stop before changing the order.
The new top keeps its original Binder token, preferences, Activity and
window. Moving the root promotes the first child. The original root's
token remains the template for patching transactions. An affected
pending result blocks a move. A miss launches a new instance. Clear-top
takes priority over reorder. `FLAG_ACTIVITY_NO_ANIMATION` may accompany
any of these starts. The guest uses software windows without a separate
Activity transition animator. See the [APK checks](../README.md#run-and-verify).

Each new visit gets a fresh child token. One foreground task admits the root
and up to seven more Activities. The Rust owner enforces one transition at
a time and only allows pushes from the resumed top. The adapter checks
every token slot against the parser template, including both slots of a
result and resume transaction. A stopped parent retains its software
window without focus or input. The manager checks the immediate parent's
pause and stop, the child's resume, finish, pause, stop and destruction,
then the parent's resume before releasing the child. Only completion of
the root can close the display session.

A nonnegative request code selects delivery of an Activity result.
The child can query the calling component and package. A result goes
to the immediate caller's token and request code. Android processes
ActivityResultItem and ResumeActivityItem in the same client transaction.
A normal start without a request code has no result recipient.

For launch and result data, the parser writes two Intent templates,
one without extras and one with a sample Bundle. The adapter compares
all fields on either side of the sample slot and isolates flat bytes
through the Binder marshaller. The [Rust decoder](../../../crates/bndr-sm/src/android_extras.rs)
checks the map length, magic, ordered unique keys, scalar types, UTF-16
strings, padding and trailing nested-Intent flag before the manager
copies data. It consumes at most 16 KiB and 32 entries. Untrusted code
cannot supply transaction types or choose a result recipient.
At initial launch, the application may start one same-process destination
before its first resume. The adapter retains the request until the main
Looper replies. If the launcher also finishes in onCreate without a result
recipient, the supervisor replaces the original token and callback.
The old Looper reply can only schedule the old Activity's destruction.
Its destroy acknowledgment starts the destination. Only the replacement's
resume and new Looper reply may publish readiness. All later task steps
substitute the live root token into the original verified templates.

This startup request can include a single Parcelable of the exact class
android.content.Intent under a printable ASCII key. Its action, component,
flags and all fields outside its flat scalar extras must match the
Framework-encoded MAIN entry. The outer creator-token directory, when
enabled, must describe that one key with no creator binder. Other
Parcelables, recursive Intents, URI grants, options, separate tasks and
background execution remain outside this path.

After the final destroy acknowledgment, the same live PID, UID, profile
and launch sequence retain synchronous package, component and permission
checks while the supervisor reaps the process. A dead process, a one-way
sender or a stale launch cannot use that exception. It does not admit
new starts, permission grants or changes to the component catalog.

### Android volume, player and sensor services

The Rust services for [volume statistics](src/system/storage.rs),
[audio players](src/system/audio.rs) and [native sensor discovery](src/system/sensors.rs)
share the same checked Binder caller. The [kernel](../../../kernel/src/process.rs)
reports counts for the manager's assigned volume. A null storage UUID
denotes the private internal volume. Android `getTotalBytes` and `getFreeBytes`
use the same block accounting as `statfs`, bounded by the session quota.
No client can ask this service to enumerate other packages.

The player registry validates native references and the bounded
`AudioAttributes` layout before assigning per-session player IDs. It
tracks player events and release without opening an audio device.
The QEMU profile exposes zero sensors using
[Android's native sensor transaction format](https://android.googlesource.com/platform/frameworks/native/+/refs/heads/main/libs/sensor/ISensorServer.cpp).
No sensor samples or microphone grants are synthesized.

A launch scheduled before the parent draws is allowed to cover the
parent only after it has an authenticated initial surface. On return,
a parent may queue one ordinary new child while its resume callback is
in flight. A session stop suppresses a parent trying to reopen the
same introduction screen during teardown. A normal Back remains separate.
The host [checks both windows](../../../tools/bndroid/src/windows.rs)
against the task steps, display dimensions and process identity.

A provider can send an explicit app widget update with an empty
`appWidgetIds` integer array. Only the exact installed receiver frame and
empty array are accepted on this path. With zero hosted widgets there
is nothing to refresh. The operation is never routed to another package.
