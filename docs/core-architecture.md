# Core architecture

**Implementation reference.** Read the [architecture map](architecture.md)
and [0006](rfcs/0006-core-state.md) before extending this implementation. The APK uses direct Save results for
field changes. Specialized commands still use durable receipts. The [December snapshot](archive/2026-12-15-core-architecture.md)
preserves detailed engineering history and prior section anchors.

## Owners and boundaries

- [Core worker](../crates/core-daemon/src/main.rs) owns privileged work,
  canonical config, backend selection, policy delivery, Ports, observation and
  diagnostic runs. The supervisor owns worker lifetime. A worker restart can
  occur within one Linux boot.
- Kotlin holds UI state, drafts, Android observations and platform interfaces.
  The APK calls generated UniFFI → `core-client` → `core-rpc` over a local Unix
  socket. No shell command or privileged engine is exposed to the APK.
  See [IPC and authentication](core-ipc-auth.md).
- [Canonical JSON](storage.md) is package-keyed and portable. LSPosed reads it
  directly from system_server. The activator library resolves UIDs and derives
  the one selected Native policy and the Ports rules. The separately versioned
  [backend wire](protocol.md) is independent of APK RPC.
- [Build constants](../crates/build-contract/src/lib.rs) currently specify
  RPC57 for the automatic selection experiment and journal schema 23.
  Core reads schemas 1 through 23. New releases follow
  [0009](rfcs/0009-release-and-compatibility.md).

## Connection and app replica

A process-owned session multiplexes tarpc requests. [Hello](../crates/core-daemon/src/server.rs)
requires equal RPC versions. Each channel carries the running worker's build
from that handshake. The APK shows it only while its publication is current.
Unstamped builds and the old `0.0.0` placeholder are unknown. A root manager's
`module.prop` can describe a different installation during an update. Neither
build label determines RPC compatibility or authorizes code. A channel failure
cannot invalidate a newer connection.
[Publisher](../crates/core-daemon/src/publisher.rs) exposes a watch
snapshot, long-polled with `state_since(epoch, revision)`. Publication progress
and config revision are distinct. A new epoch invalidates stale joins even if
the config revision matches. Reconnecting retries reads. Never replay a mutation
just because a channel disappeared.

[Root observations](observation-coordinator.md) supply package inventory, counters
and forensic details. They are joined to an accepted Core publication. Disconnect
withdraws currentness while the app can retain the previous display. Bounded
snapshots may omit receipt history. Query a retained operation by ID when needed.
Transport and command size limits are documented in [limits](limits.md).

## Commands, admission and execution

1. The [APK coordinator](config-coordinator.md) sends ordinary typed field
   batches through [Save](../crates/core-rpc/src/save.rs) with an epoch and
   base revision. [Reconcile](../crates/core-daemon/src/server/reconcile.rs)
   handles explicit Repair and preparation of the managed target. Broad import
   remains a specialized operation.
2. The bounded [writer](../crates/core-daemon/src/command_engine.rs) orders
   edits. [Save](../crates/core-daemon/src/server/save.rs) checks conflicts,
   conditionally checks Native capacity and atomically replaces changed JSON.
   A post-rename sync failure requires readback and a successful directory
   sync. Otherwise the worker freezes writes. The file is authoritative at
   restart. A configuration revision is meaningful within its worker epoch.
   The [edit guard](../crates/core-daemon/src/config_edit.rs) starts at that
   epoch's recovered revision. Older bases require a fresh read. Later
   independent field changes merge until the bounded index is compacted.
   Receipt retention has no effect on editor admission.
3. The writer publishes the committed settings and invalidates affected
   delivery. Matching delivered policies survive unrelated Java edits. A changed
   Ports policy has independent IPv4 and IPv6 results. A Native change on an
   active Zygisk recipient still uses a specialized durable grant operation.
4. The RPC returns a typed result directly. `settings_changed` records whether
   this request committed a new configuration. A current configuration can
   still require policy delivery. No ordinary operation ID or history lookup
   is required. On transport loss the client waits behind admitted work
   with `writer_barrier` and reads current state. This never replays an edit or
   reconstructs a lost historical answer.

## Durability and recovery

The [journal](../crates/core-daemon/src/journal.rs) syncs the identity and
input of specialized operations before effects. The writer updates phases
on the admitted record. It does not reconstruct the request at each boundary.
Startup ownership, maintenance, grants and logging recovery have separate
evidence. [Recovery](../crates/core-daemon/src/recovery.rs) can compare the
actual configuration to an interrupted write. A prior receipt or presence
of a firewall chain alone cannot prove current delivery.

[Schema 23](../crates/core-daemon/src/journal/receipt.rs) stores a typed
command identity. New receipts omit `edit`. Explicit recovery, authorization
and logging have distinct identities. Logging records the requested value
and whether Core is acquiring, restoring or retrying restoration. Credential
commands never store a secret or a verifier for one. The writer derives
candidate settings and conflict paths directly from the action. Legacy
package merge checks only changed roles. Full import and reset still
protect all settings domains.

Import records a SHA-256 digest of the requested configuration and the
cleanup choice. A logging lease may change the effective `debug` value.
Deduplication compares the original request, while crash readback compares
the effective candidate. Pending or uncertain writes retain exact candidates.
After a confirmed Zygisk grant, keep the enabled Native package names,
Zygisk overrides, effective debug flag and filesystem setting. Compare those
same fields for older full receipts during installation and migration offers.
Java edits made before installation survive adoption. A concurrent change
during installation still invalidates the file readback. Other eligible
settled candidates become fingerprints.

Receipts from schemas 1–22 retain their historical `edit` evidence, including
the older tagged replacement digest. Only compatibility checks interpret
those values. A schema-22 writer requires that field and cannot safely
resume a schema-23 journal. The APK RPC number remains independent.

Existing supported schemas are read and eligible entries compacted before
the next write. The older writer cannot read the new shape. This storage
boundary is independent of APK RPC. The original signed state and outstanding
effects remain binding. Unsupported or corrupt files are distinct from
absence. Startup can publish a degraded read-only state. Do not delete the
journal as a recovery procedure.

In the schema 21 to 22 comparison, 64 completed imports each contained 500
Java-only packages. A synthetic host
fixture shrank from 11,062,097 to 39,345 bytes using compact JSON on both
sides. All 64 outcomes and the ID floor survived a second read. This is a
storage comparison for imports without grants or uncertainty. Ordinary Saves
create no entry.

During a specialized command the journal can have several in-memory
copies for progress, publication and error recovery. They share immutable
exact inputs through `Arc`. Phase transitions and compaction remain local
to each copy. In a separate schema-22 host fixture with one import in the running
Persist phase and 500 Java-only apps, cloning the journal allocated 502
bytes in 4 requests, down from 355,478 bytes in 1,170 requests. The
173,390-byte journal was byte-identical. The 10- and 100-app cases also
kept identical files. These figures describe a single in-memory clone,
excluding initial construction, serialization and storage.

## Current delivery and remaining dependencies

The public [Runtime](../crates/core-rpc/src/runtime.rs) owns Native startup
and attempt evidence, independent observation, current delivery, Zygisk
lifecycle and revocation, and the two Ports family states. Selection follows
the startup decision. Applied identity requires a matching confirmed policy in
this worker. Core never reconstructs that fact from a successful old receipt.
The [read projection](../crates/core-rpc/src/native_status.rs) computes setup,
coverage, display source and filesystem state from one publication at the
consumer boundary. No mutable copy of that projection crosses the socket.
UniFFI exposes one Native model. Kotlin uses its boot and observed facts for
the Dashboard, input joins and export. Direct Save returns
the same types, omitting a component if it had no transition. A new worker starts
with unknown delivery. Active work, unavailability, known failure, uncertain
outcome, successful delivery and restart scope are distinct. The identity
payload stays in Rust. UniFFI carries the corresponding state, typed error or
restart scope. The [Dashboard](../lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/CoreDashboardData.kt)
reads both families directly. An operation ID, a configuration revision or the
existence of a chain cannot establish delivery.

### Native ownership

`NativeRuntime` owns the verified binding, independent inventory and telemetry,
attempt information and grant state. Only a bound `ActiveBackend` can carry
an applied policy. Without a binding the writer can report preparation or
unavailability. Every new binding starts with unknown delivery. The immutable
privileged environment stays in the daemon. A request borrows the current
facts to build a local executor and discards it afterwards. No shared mutable
boot handle exists outside the publication.

`NativeRuntime::state()` derives initializing, starting, running, inactive,
failed, conflicting and unknown conditions from those facts. The boot report
on its own never binds a recipient. A pending record from disk cannot become
a running start. A confirmed loss or conflict invalidates the affected
delivery in the same publication, including attempts that reappear later with
the same family name. An unavailable secondary KPM read does not withdraw a
current kernel observation. `ObservedOwner` distinguishes a missing owner, a
complete live status, KPM inventory without telemetry, query errors and a
conflict. A telemetry record owns its backend identity. A reader cannot pair
one backend's hook mask with another backend's name.

The [KPM inventory](../crates/activator/src/kpm_inventory.rs) probes driver
interfaces independently. [KernelSU](https://github.com/tiann/KernelSU/blob/v3.3.2/uapi/supercall.h)
and [BakaSU](https://github.com/Baka-SU/BakaSU/blob/v1.0.0/uapi/supercall.h)
provide a sized `GET_INFO` with a UAPI version. A valid reply and explicit
`ENOTTY` for both the [SukiSU extension](https://github.com/SukiSU-Nova/SukiSU-Nova/blob/v3.0.0/uapi/extension.h)
and the [Next version tag](https://github.com/KernelSU-Next/KernelSU-Next/blob/v3.5.0/uapi/supercall.h)
rule out that extension. The unversioned legacy layout still requires a valid
Next tag when the extension is unsupported. Denied calls, malformed replies
and unknown extension versions keep competing activation blocked. Extension
ABI 2 still requires enumeration. [SukiSU-Nova 3.0.0](https://github.com/SukiSU-Nova/SukiSU-Nova/blob/v3.0.0/kernel/extension/kpm.c#L56-L79)
registers a KPM handler even when compiled without KPM. Treat this bridge as
absent only if its version request returns `EOPNOTSUPP` and an ABI 2 GET
explicitly reports zero for the supported handler. A failed GET or a zero
value by itself does not establish absence. KPatch-Next and managed runtimes
are checked separately. The installed manager APK cannot determine kernel capabilities.

A failed policy write leaves the startup decision intact. The direct path
and the specialized runner pass the original [delivery result](../crates/core-daemon/src/activation.rs)
to the current recipient. Its attempt can carry a technical message or the
exact [UID capacity report](limits.md). A new attempt or a lost recipient
clears the previous detail. Only the specialized runner records a phase
outcome. A confirmed journal phase alone cannot create a successful policy.

After an explicit kernel write refusal the observer tracks the recipient of
that request. A replaced control node, or an observed conflict or loss
followed by a matching live owner, allows Core to reconcile the current
settings again. Seeing the same rejected recipient again is insufficient.
An ambiguous write does not qualify for this retry. Observation cannot
load a module or issue a Zygisk grant. Filesystem restart advice uses the
active binding's load parameters and current hook observation.

For Zygisk, a successful current delivery and a matching readback of its
authorization establish setup for new processes. The filesystem setting then
reflects the published policy. A missing, stale or different publication
cannot establish readiness. App restart advice survives independently of
setup. In the [direct policy experiment](rfcs/0007-native-lifecycle.md#direct-zygisk-policy-experiment),
Core keeps no inventory of other app processes. The Android worker reports
its own measurements over the existing self-test RPC after publication.

The read model distinguishes unconfirmed explicit Zygisk startup from an
unreadable KPM inventory blocking selection. It uses the current boot's
selection decision, observed owner and preference stage. It does not parse
log text, infer a provider version or schedule a self-test. A pending restart
or an unrelated KPM observation alongside a working Builtin keeps its own
status. The dashboard can show both a setup issue and a measured leak.

[Reconciliation](../crates/core-daemon/src/server/save.rs) compares resolved
policy and receiver on the writer. A request borrows the typed candidate
and prepares only the Native and Ports roles. All selected and staged
recipients share that input, including a validation failure. Bundle selection
also prepares it once for all four candidates. The old schema-1 reader is a
comparison fixture. Canonical file validation and persistence keep the same
disk encoding. Native uses a digest of the projected wire,
the selected family and, for kernel control nodes, the observed device/inode.
Ports uses separate digests of the projected IPv4 and IPv6 rules and the netd
socket identity when observable. `PortsRuntime` also owns the last attempt's
source, target count, netd readiness, log detail and time. Only the two family
states determine delivery. Save, boot and specialized commands share
[one delivery path](../crates/core-daemon/src/ports.rs). Only specialized
commands put the family report in an operation record. A firewall update cannot republish startup Native
facts over a newer observation. A time or log change does not invalidate
diagnostics. An unchanged confirmed family can be skipped
when the other needs repair. If removing the final Ports target fails,
the next unchanged Save or existing observer pass retries the empty rules
for the affected family. A confirmed cleanup disarms the retry. The [observer](../crates/core-daemon/src/observer.rs)
uses its existing 30-second pass. If a change supersedes an in-flight sample,
the observer discards it and waits on the existing publication channel for the
writer to settle. A change of selected family also wakes observation. This
repeats only the read and cannot repeat an activation. The observer checks
metadata for `packages.list` and each user's `package-restrictions.xml`.
Adding a copy of an existing package to another profile can change only
the second file. Core never reads its XML or takes UIDs from this signal.
The observer also checks kernel availability and, for applied families with requested Ports targets, samples
the OUTPUT attachment and the owned rules. A missing attachment or a change
from an earlier sample can invalidate delivery. A failed observation cannot
authorize an empty replacement. A single reconciliation shares a bounded
PackageManager read across the current Native recipient, any staged capacity
check and both Ports families. A failed or incomplete read leaves existing
rules untouched. The affected component reports `PackageInventory`. The
next observer pass retries that component even if `packages.list` never
changes again. A repeated outage does not publish an applying/success cycle.
Successful resolution ends the retry. The `boot_status` file still describes
the initial boot passes, so an earlier `PackageInventory` error can remain
there after recovery. Check the published runtime for current delivery.
See [observation inputs](../crates/core-daemon/src/runtime.rs).

An installed app can return with a new UID while its saved role stays the
same. For Zygisk the observer refreshes only a running recipient with a
matching current policy. If the resolved targets change, the existing writer
publishes the resolved bytes as the next generation. An unchanged confirmed
policy needs no write. A package event cannot select Zygisk, authorize its
first use or recreate a missing or revoked grant. New app processes pick up
the change at startup.

### Remaining limits

- Initial UID invalidation depends on a visible package-list change or a new projection.
  An unobservable change, or an entire replacement between two observations
  with indistinguishable identity, can be missed. The first firewall sample is
  a baseline. It cannot verify every rule retroactively. The worker does not
  assert kernel instance identity from a backend name alone.
- KPM lacks an independent generation token. Absence and return must be
  observed. Refreshing a published Zygisk policy cannot establish whether
  the provider loaded the library in a particular app.
- Native statistics compare the worker epoch and delivery identity. A direct
  attempt reuses the writer's dispatch sequence. A retained command uses its
  own ID. They are distinct types even at the same numeric value. Reapplying
  identical bytes at an unchanged revision cannot qualify an older counter
  sample. These identities never establish runtime health or force a self-test.
  Configuration revision is still available for correlating debug output.
- Core and the app use the same [maintenance guard](../crates/core-rpc/src/recovery.rs)
  for recovery commands. An unverified managed install or withdrawal blocks
  Repair, credential changes, Cleanup and FullReset. A retained confirmed
  installation still prevents Cleanup and FullReset. This guard does not
  resolve an unknown installer result.
  [Boot](../crates/core-daemon/src/boot.rs) allows persistence-only self-target
  preparation and independent Ports under a managed Native hold. Other failed
  prerequisites can still stop startup.
- `reconcile_policy` takes the worker epoch and base revision with no editable
  payload. An explicit Repair forces delivery to configured writers even if
  the policy identity appears current. It leaves the config and revision
  unchanged. A source-bound import, unresolved effect, possible startup
  recovery or Zygisk grant needs a specialized command. The direct call
  returns `RecoveryRequired` before acting. A failed transport cannot authorize
  that transition. The client allocates the ID only for the specialized path.
  `Import` is the explicit broad replacement.
  The old journal entry format stays readable for recovery. The remaining
  [durable actions](../crates/core-daemon/src/server/durable.rs) define their
  own plan. Explicit Repair can reapply Native and Ports. Reset finishes with
  cleanup, and credentials keep the secret outside the journal. Startup
  ownership, loads, grants, pending authentication, logging restoration and
  maintenance still have dedicated recovery needs.

### Save write cost

The [review workload](archive/2026-12-15-architecture-review.md) toggled
`AutoHideName` five times on the host with synthetic Java-only packages.
The new path submitted the following bytes per edit across all five samples,
including the ownership marker. Fresh state and the same state with 64 older
receipts gave the same range. This measures process `wchar`, without Native or
Ports delivery. It does not measure flash wear or Android latency.

| Packages | Review baseline, median-duration edit | Direct Save, range |
|---|---:|---:|
| 10 | 1,502,578 | 1,558–1,559 |
| 100 | 11,801,858 | 12,898–12,899 |
| 500 | 57,576,203 | 63,298–63,299 |

### Idle writer and logging recovery

Only the writer changes logging leases. While a lease or its restore is
pending, the writer checks expiry after commands and on a one-second timeout.
An interrupted capture can require restoration even after its leases have
been retired. Otherwise the writer waits for a command without a timer.

A host fixture with the real writer, a config file and 500 Java-only apps
measured allocator requests over 2.1 seconds without commands after warmup.
At `438891c9` two checks allocated 1,064,924 bytes in 3,500 requests.
The idle writer now made zero requests in the same interval. These are
cumulative Rust allocations in the isolated process. The fixture did not
start Android, RPC, background observers or backend delivery.

Save admission and reconciliation borrow the current publication only for
in-memory checks. The periodic observer takes runtime and revision, leaving
the application map and diagnostics behind. A long poll clones only its
reply. The schema-1 encoder moves the completed app map into the disk
document without a second serialization of each value.

The same fixture toggled AutoHideName ten times per size. Average allocator
bytes requested per Save, including writer housekeeping, fell from 78,957
to 52,477 with 10 apps, 830,304 to 489,594 with 100 and 3,905,304 to
2,238,858 with 500. Both runs produced byte-identical config files at
each size. This measures neither resident memory nor Android latency.

### Typed projection cost

The host comparison used an in-memory UID map with one UID per package.
Each group of ten Java apps contained one Native target and one separate
Ports target. Both paths produced identical kmod control bytes. The JSON
path encoded a schema-1 document and parsed it with the legacy reader.
Both paths used the same current projector.

| Packages | JSON input | Typed input |
|---:|---:|---:|
| 10 | 160 µs | 7 µs |
| 100 | 1,260 µs | 48 µs |
| 500 | 6,554 µs | 237 µs |

Times are medians of 15 batches of ten calls, divided by ten. The Rust
libraries used an unoptimized test build. This measures only projection,
excluding PackageManager, persistence, RPC and delivery.

### Batch editing cost

The [field reducer](../crates/core-rpc/src/config_edit.rs) copies the original
configuration once for a batch. It then applies fields in order to the private
candidate. The writer validates the result before publishing anything.

A host microbenchmark compared the reducer in `4bc72e96` with that change
in one Rust binary at optimization level 1. Start with N Java-only packages
and set Hidden on each in a single batch. Check equal outputs before timing.
Median time per batch over 11 samples, including dropping the result, was
2.53 ms versus 0.091 ms for 100 packages and 57.88 ms versus 0.551 ms for 500.
This excludes RPC, storage, UID lookup and delivery.

## Process and storage lifecycle

The manager starts `service.sh`. The [supervisor](../crates/core-daemon/src/service.rs)
launches the worker with bounded restart policy. The worker takes singleton
locks, loads state and supervises the [app socket](../crates/core-daemon/src/app_socket.rs).
Core reconciles the installation and prepares the managed target from files.
Before Native selection, the boot thread requests a complete PackageManager
observation immediately. Android may answer for the owner and still time out
listing users or packages in another profile. Core discards incomplete reads
and retries outside the writer. The delay starts at one second and doubles up
to the normal observation interval (30 seconds). The app shows the pending
package list while RPC remains available. The platform package `android`
establishes owner readiness even before VPN Hide is installed.
Core checks native ownership and consumes the complete observation for
initial selection. Delivery, explicit recovery
and fallback resolve current UIDs independently. No installation or load is
retried by this wait. Only installed packages contribute UIDs. The existing
package observer picks up a later APK installation. The direct Native
plan supplies the [self-test coordinator](diagnostics.md#evidence-and-ownership)
with the worker UID from the same package inventory, including absence.
This observation is local to the current process.
[Managed target preparation](../crates/core-daemon/src/server/self_target.rs)
uses the writer's persist-only path when existing user choices are available
or the legacy sources are empty. Unchanged settings skip the write. A pending
canonical write still blocks conflicting changes. Actual legacy import retains
its source-bound recovery record.
[Automatic Native delivery](../crates/core-daemon/src/boot.rs) runs on the
writer. For an already selected kernel recipient it uses the same policy
comparison and dispatch as Save. It checks startup holds before making any
changes. It neither allocates an operation nor reads a terminal receipt.
Zygisk authorization and pending KPM authentication keep specialized recovery.
For an unconfirmed first managed Zygisk installation, the boot writer checks
both manager destinations after a different boot. If the two parent directories
are accessible and both entries are absent, it releases the maintenance hold
and keeps the original Unknown receipt. Same-boot failures, partial installs,
legacy transfers and withdrawals stay held. This readback never calls the
manager or changes the user's backend choice.
The diagnostic startup file stays unchanged across ordinary policy deliveries.

The two Ports passes also run on the writer without creating operations or
looking up receipts. Both resolve current settings and package UIDs. As in
[1.3.1](https://github.com/okhsunrog/vpnhide/blob/v1.3.1/crates/activator/src/lifecycle.rs#L650-L680),
the second pass runs after 30 seconds and forces both families because netd
can rebuild chains even with identical policy inputs. A missing inventory
leaves existing rules untouched. Unresolved Persist or Ports work still
blocks automatic Ports delivery. The current [observer](../crates/core-daemon/src/observer.rs)
refreshes backend facts separately from [self-tests](diagnostics.md).

The selected family, current observation, successful delivery and measured
behavior are distinct. Auto prefers compatible Builtin. On a new boot it uses
the last completed Native startup selection as a preference between eligible
kmod and KPM candidates. A missing, uncertain or inconsistent selection gives
no preference. Fresh Auto tries kmod eligibility before KPM. KPM requires an
already available authenticated runtime. The hint affects ranking only.
A fixed request and same-boot restoration retain their existing rules.
If a bundled Auto load fails, the boot writer may try the other kernel
family once. It first commits the [typed refusal](../crates/core-daemon/src/native_boot/evidence.rs)
and requires proof of no effect. It rescans the same boot and bundle, checks
eligibility and ownership again and admits the second attempt under the usual
budget and quarantine. A timeout, uncertain result, manual choice, explicit
repair or failed self-test cannot trigger that transition. A worker restart
restores the recorded outcome, including a refusal, without starting a new
cycle.

The [kmod init contract](../kmod/shared/vpnhide_init_contract.h) excludes
`ENOEXEC`, `ENOKEY` and `EKEYREJECTED` from driver returns. A direct Android
`finit_module` error with one of these values can identify a loader refusal
only for a verified contract-1 payload and clear ownership. This covers the
module format rejection seen with incompatible `module_layout` CRCs. A numeric
process exit or a kernel log line cannot establish it. Older records without
this evidence stay unresolved until explicit recovery.

On a later boot Auto can find the same payload still quarantined. When the
latest attempt for that family has an exact, verified refusal for those
bytes, Core keeps the quarantine, skips that payload and reassesses the
other kernel backend. The alternative must still match the current boot
and bundle and pass ownership, load budget and withdrawal checks. A quarantine
with no retained evidence does not authorize this step. Fixed choices and
explicit repair keep their original behavior.

See the
[selector](../crates/core-daemon/src/payloads/selection.rs), [boot preparation](../crates/core-daemon/src/native_boot/prepared/bundled.rs)
and [0007](rfcs/0007-native-lifecycle.md) for the remaining lifecycle work.

### Backend preference

The APK and staging RPC accept [BackendPreference](../crates/core-rpc/src/backend_choice.rs)
with four possibilities, Auto, Kmod, KPM and Zygisk. An observed Builtin is
never selectable. A confirmed Builtin can temporarily override a stored manual
preference. The preference, its revision and any required capacity check
survive. The next boot uses the saved choice if Builtin is absent and it is
safe and compatible. An explicit return to Auto clears a manual preference.

Leave a Core-authorized Zygisk recipient by choosing Auto, kmod or KPM.
Auto remains available when the kernel has no eligible backend. An explicit
destination must pass the normal eligibility checks before withdrawal. For
the [combined module](core-maintenance.md#conditional-zygisk-directory)
the writer removes the discovery directory with one rename. For the earlier
managed runtime it stages an inert replacement through the root manager.
Kernel admission still requires a new boot and verified ownership.

The existing internal `BackendChoice` encoding still represents exact pins
for restoration in the same boot, including Builtin. Old development records
pinning Builtin map to Auto for future choices. Their original receipt is
unchanged. The effective recipient, options and restart status are derived from
the current binding when producing the app view.

[LoadableKernelBackend](../crates/core-daemon/src/native_boot.rs) restricts
the loader, prepared intents, same-boot attempt budget and quarantine to kmod
and KPM. Both can also be adopted as compatible residents. Builtin and Zygisk
have no kernel payload to load. Valid older records keep their encoding.

## Managed lifecycle writer

The durable writer has production paths for [backend choice](../crates/core-daemon/src/server/backend_choice.rs),
[in-place Zygisk switching](../crates/core-daemon/src/maintenance/zygisk_projection/bundled.rs),
[projection readback](../crates/core-daemon/src/server/projection_boot.rs),
[managed replacement](../crates/core-daemon/src/server/core_maintenance.rs)
and [installer handoff](../crates/core-daemon/src/server/install_continuity.rs).
These callsites do not establish end-to-end migration or provider acceptance.
Read [module lifecycle](core-module-lifecycle.md) and [maintenance](core-maintenance.md)
before changing them. Older standalone modules and an earlier Core's own
autoload layout have different ownership evidence.

## Capture and measurement

Temporary debug leases preserve user intent and impose a restoration obligation
even after a client exits. Logcat and forensic children have separate deadlines
and cleanup. [Debug exports](debug-bundle.md) consume retained results. Their
network observations do not start an autonomous run. Keep credential material
out of receipts and exports. See the [persistent paths](state.md) and
[migration rules](migration.md).
