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
  RPC48, journal21 with older readers. New releases will follow
  [0009](rfcs/0009-release-and-compatibility.md).

## Connection and app replica

A process-owned session multiplexes tarpc requests. [Hello](../crates/core-daemon/src/server.rs)
requires equal RPC versions. A channel failure cannot invalidate a newer
connection. [Publisher](../crates/core-daemon/src/publisher.rs) exposes a watch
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
   base revision. Broad import and Repair are separate commands.
2. The bounded [writer](../crates/core-daemon/src/command_engine.rs) orders
   edits. [Save](../crates/core-daemon/src/server/save.rs) checks conflicts,
   conditionally checks Native capacity and atomically replaces changed JSON.
   A post-rename sync failure requires readback and a successful directory
   sync. Otherwise the worker freezes writes. The file is authoritative at
   restart. A configuration revision is meaningful within its worker epoch.
3. The writer publishes the committed settings and invalidates affected
   delivery. Changes to Java alone leave Native and Ports untouched. A changed
   Ports policy has independent IPv4 and IPv6 results. A Native change on an
   active Zygisk recipient still uses a specialized durable grant operation.
4. The RPC returns a typed result directly. No ordinary operation ID or history
   lookup is required. On transport loss the client waits behind admitted work
   with `writer_barrier` and reads current state. This never replays an edit or
   reconstructs a lost historical answer.

## Durability and recovery

[Journal](../crates/core-daemon/src/journal.rs) syncs specialized intent before effects,
retains candidates and terminal records, and tracks separate startup,
maintenance, grant and recovery state. [Recovery](../crates/core-daemon/src/recovery.rs)
can compare the actual config to the intended candidate after a crash. A prior
receipt or presence of a firewall chain alone cannot prove current delivery.
Unsupported or corrupt files are distinct from absence. Startup can publish a
degraded read-only state. Do not delete the journal as a recovery procedure.

## Current delivery and remaining dependencies

- [Native delivery](../crates/core-daemon/src/native_status.rs) and Ports evidence
  now come from live phase progress and completion within one worker epoch.
  Restart retains command lookup and ownership but starts without delivery
  evidence. Pruning command history does not revoke a current apply.
  [Ports UI](../lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/CoreDashboardData.kt)
  still matches current evidence to a config revision. Ordinary Save compares
  policy inputs, carrying forward only unaffected current evidence. Full
  recipient identity and UID-driven reconciliation are pending.
- Core and the app use the same [maintenance guard](../crates/core-rpc/src/recovery.rs)
  for recovery commands. An unverified managed install or withdrawal blocks
  Repair, credential changes, Cleanup and FullReset. A retained confirmed
  installation still prevents Cleanup and FullReset. This guard does not
  resolve an unknown installer result.
  [Boot](../crates/core-daemon/src/boot.rs) allows persistence-only self-target
  preparation and independent Ports under a managed Native hold. Other failed
  prerequisites can still stop startup.
- The older command endpoint still accepts journaled edits for internal and
  compatibility callers. Its retirement must preserve reset, startup, logging
  restoration, migration, update and Zygisk evidence.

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

## Process and storage lifecycle

The manager starts `service.sh`. The [supervisor](../crates/core-daemon/src/service.rs)
launches the worker with bounded restart policy. The worker takes singleton
locks, loads state and supervises the [app socket](../crates/core-daemon/src/app_socket.rs).
Startup waits for PackageManager, prepares the managed target, checks pending
maintenance and native ownership, selects a backend and applies policy. A later
Ports pass handles netd rebuilding chains. The current [observer](../crates/core-daemon/src/observer.rs)
refreshes backend facts separately from [self-tests](diagnostics.md).

The selected family, current observation, successful delivery and measured
behavior are distinct. Current fresh Auto admits Builtin or kmod. See the
[selector](../crates/core-daemon/src/payloads/selection.rs), [boot preparation](../crates/core-daemon/src/native_boot/prepared/bundled.rs)
and [0007](rfcs/0007-native-lifecycle.md) for the pending policy change.

## Managed lifecycle writer (RPC34 / journal21)

The durable writer has production paths for [backend choice](../crates/core-daemon/src/server/backend_choice.rs),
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
