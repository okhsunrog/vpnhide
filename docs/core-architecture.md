# Core architecture

**Implementation reference.** Read the [architecture map](architecture.md)
and [0006](rfcs/0006-core-state.md) before extending this implementation. The
ordinary command journal still exists. Its planned retirement changes both
the writer and its consumers. The [December snapshot](archive/2026-12-15-core-architecture.md)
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
  RPC47, journal21 with older readers. New releases will follow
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

A Save currently follows this path:

1. Kotlin's [coordinator](config-coordinator.md) protects drafts and computes
   typed edits through shared Rust. It requests a durable ID then submits one
   command with its base revision. Candidate checks in the APK are previews.
2. [CommandEngine](../crates/core-daemon/src/command_engine.rs) serializes
   mutations on a bounded writer thread. RPC waits for admission, internal work
   can wait for completion. Cancelled or expired queued tickets cannot start.
3. [Server](../crates/core-daemon/src/server.rs) checks identity, conflicts,
   capacity and the command plan. [Config storage](../crates/core-daemon/src/config_file.rs)
   uses an atomic replacement, Android reader metadata and directory sync.
   [Execution](../crates/core-daemon/src/operation.rs) distinguishes Persist,
   Secret, Cleanup, Native and Ports. A confirmed write survives a later
   activation failure. Known Native failure can still permit Ports.
4. The client observes progress and reads the terminal record. A lost
   acknowledgement is queried with the original ID. The result distinguishes
   confirmed, known failure, unknown and unattempted phases.

## Durability and recovery

[Journal](../crates/core-daemon/src/journal.rs) syncs intent before effects,
retains candidates and terminal records, and tracks separate startup,
maintenance, grant and recovery state. [Recovery](../crates/core-daemon/src/recovery.rs)
can compare the actual config to the intended candidate after a crash. A prior
receipt or presence of a firewall chain alone cannot prove current delivery.
Unsupported or corrupt files are distinct from absence. Startup can publish a
degraded read-only state. Do not delete the journal as a recovery procedure.

Current coupling to remove under 0006:

- [Native delivery](../crates/core-daemon/src/native_status.rs) and Ports evidence
  now come from live phase progress and completion within one worker epoch.
  Restart retains command lookup and ownership but starts without delivery
  evidence. Pruning command history does not revoke a current apply.
  [Ports UI](../lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/CoreDashboardData.kt)
  matches a receipt to the entire config revision. The writer may reapply both
  channels on changes unrelated to either.
- Core and the app use the same [maintenance guard](../crates/core-rpc/src/recovery.rs)
  for recovery commands. An unverified managed install or withdrawal blocks
  Repair, credential changes, Cleanup and FullReset. A retained confirmed
  installation still prevents Cleanup and FullReset. This guard does not
  resolve an unknown installer result.
  [Boot](../crates/core-daemon/src/boot.rs) can exit before independent phases
  if self-target preparation or maintenance fails. Verify advertised recovery
  against real command admission, including [maintenance holds](../crates/core-rpc/src/recovery.rs).
- Do not retire ordinary receipts until reset tools, startup, lease restoration,
  migration, update and Zygisk consumers have their required evidence.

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
