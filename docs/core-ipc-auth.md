# Core IPC authorization

> Existing API and authorization. Follow [0006](rfcs/0006-core-state.md) for the future Save path and [0009](rfcs/0009-release-and-compatibility.md) for compatibility. Keep peer authentication and bounded requests through the cutover.

The app reaches Core with the in-process UniFFI client
(`crates/core-ffi`, loaded through JNA) over a path socket that core binds **inside the app's
own device-encrypted data dir**. Core is the only writer of the
canonical config, `/proc/vpnhide_ctl`, Zygisk `targets.txt` and the Ports rules.

## Socket placement (`crates/core-daemon/src/app_socket.rs`)

- Path: `/data/user_de/0/dev.okhsunrog.vpnhide/vpnhide-core.sock`
  (core-daemon `app_socket`, from `VPNHIDE_APP_DATA_DIR` set by the Rust service entry; the app
  resolves the same file through `CorePaths.socket`).
  Device-encrypted storage exists at boot, before first unlock. `/data/adb` is `0700` root and
  unreachable from the app.
- Stealth: another app cannot traverse a foreign app's private data dir, so there is nothing to
  probe — no world-visible socket, no abstract name.
- Supervisor: core re-binds whenever the dir exists and the socket is missing (first install,
  reinstall, "clear data"). No restart needed.

## Gates

1. **DAC**: socket owner = the dir's uid/gid, mode `0600`.
2. **SELinux**: core copies the dir's label (`app_data_file` + the app's MLS categories) onto the
   socket, so the inode is ordinary app data. `core/module/sepolicy.rule` grants only
   `connectto` from `untrusted_app_all` onto the root manager's domain (`magisk`, `ksu`, `su`).
3. **SO_PEERCRED**: `Allowlist::AppOwner` admits root and the uid that owns the app data dir,
   re-resolved on every accept (a reinstall's new uid is followed automatically). Nothing is
   written by the app; there is no uid file.

APatch 11307 rejects a trailing semicolon in a module rule and can still
report successful ZIP installation. Keep one statement per line in
[`sepolicy.rule`](../core/module/sepolicy.rule). A running worker and a
correctly labelled socket can coexist with a denied `connectto`. Verify
the APK connection after reboot when changing the module policy.

The Rust client also validates the server's peer UID before sending the hello,
including on reconnect. Android expects the privileged Core peer; the app-owned
pathname alone is not server authentication. Host fixtures bind an explicit
same-user contract. Protocol compatibility is checked on each new transport.

Plain runs (no `VPNHIDE_APP_DATA_DIR`) default to the effective UID and socket mode
`0600`. `VPNHIDE_CORE_ALLOW_UIDS` accepts a nonempty comma/whitespace-separated list
of decimal UIDs; malformed, overflowing or non-UTF-8 values fail startup before
opening durable state. Root is not implicitly added to an explicit UID list.
`VPNHIDE_CORE_SOCKET_OWNER_UID` and octal `VPNHIDE_CORE_SOCKET_MODE` are validated
plain-socket overrides. AppOwner takes precedence over these plain-only settings
and derives placement, ownership and mode together in `EndpointConfig`.
There is no environment-selected Open policy; explicit Open library callers exist
for tests. This is IPC configuration, not a filesystem or process sandbox.

`service` and `service-worker` replace inherited `VPNHIDE_*` settings with compiled
production values before starting threads; PATH and root-manager variables remain.
Process integration tests instead clear inherited environment and explicitly supply
fixture paths and flags. Crash/delay injection is compiled out on Android; host
integration binaries retain it (they are built without `cfg(test)`).

Binding acquires endpoint ownership, binds, completes mandatory DAC/label preparation,
and only then starts accepting. Failed preparation closes/unlinks the endpoint and
releases its lock. The app-socket supervisor retries without restarting core or
replaying boot effects. An already-correct SELinux label needs no relabel syscall.
Known missing xattr support is allowed on hosts or Android without mounted SELinux;
with Android SELinux present, a missing/wrong label must be repaired and verified.
Other read/write errors propagate. Peer authorization remains required in every case.

## Resource bounds

| Bound | Value |
|-------|--------|
| Max frame | `MAX_FRAME_BYTES` = 1 MiB (`LengthDelimitedCodec`) |
| Resulting canonical config | 512 KiB each for disk and normalized RPC JSON (shared `core-rpc::canonical::MAX_CONFIG_BYTES`; Core checks both encodings, APK imports/SAF and intent preview consume the shared limit) |
| Concurrent connections | `MAX_CONCURRENT_CONNECTIONS` = 8 |
| State long-poll | `STATE_HOLD` / `STATE_POLL_DEADLINE` |
| Writer queue | 16 tasks; overload returns Busy |
| RPC requests / driver futures | 16 / 32 per connection; 128 / 256 globally at 8 connections |
| Physical RPC blocking workers | 6 ordinary + 2 recovery + 2 recording-status; permits survive waiter cancellation |
| Held state polls | 2 per connection; extra polls return current publication |
| RPC writer queue wait | 2 seconds before start; expired/cancelled commands cannot execute later |
| Diagnostic collections | 2 forensic; standalone read-only RootSnapshot has 1 active + 1 pending request. Pending admission respects its RPC deadline and the shared snapshot runtime cap. At most 32 probes and 4 workers per collection. |

Core accepts the Ports phase sequence only from the live, admitted diagnostics
process with the current session and epoch after its collector acknowledgement. The worker
submits fixed-size observations. Core chooses all four loopback endpoints and
derives the firewall UID from the peer. The app supplies neither rules nor a
target UID.

Core's kernel-only diagnostic collector uses an inherited private socket pair.
Core derives its UID and GID from the diagnostic app's private directory and
checks its birth, single-thread identity, credentials, SELinux context and
network namespace before and after reading both fixtures. This child has zero
effective, permitted, inheritable and ambient capabilities and
`no_new_privs`. With a kernel backend this child owns all native observations.
The Android worker acknowledges the Core-owned assignment without submitting
native data. Its authenticated RPC continues to run
Java/LSPosed and Ports. With Zygisk, native observations still belong to the
Android worker and its collector thread is authenticated separately. Core rejects
reports or collector admissions inconsistent with the issued assignment.

## APK connection and save path

- One process-retained UniFFI `CoreSession` owns a shared multiplexed connection.
  `awaitState(epoch, revision)` long-polls core publications; reads and commands use
  the same handle. Every newly connected transport passes the protocol handshake.
- `core-client` owns transport generation without a watch-state mirror. Kotlin's
  single reducer owns current/last-good publication, fencing generations, request
  success/failure order, epochs and revisions.
  Disconnect withdraws current evidence; reconnection retries reads, not writes.
- RPC53 sends ordinary field batches through `save` with an epoch and base
  revision. No durable ID is allocated for Save. A lost response uses a
  writer barrier and current-state read, without resubmitting the edit.
- `reconcile_policy` accepts an epoch, base revision and one of two actions.
  Repair reapplies current policy. Managed target preparation derives the
  change in Core. Both return current results directly. Only an explicit
  `RecoveryRequired` reply, before any effects, routes the client to a
  durable recovery command. A timeout uses the writer barrier, never this
  handoff. Core rechecks the request on the writer.
- Import, activation recovery, credentials, cleanup, reset and other
  specialized commands retain `submit_command` and operation lookup by ID.
  Core owns all root phases.
- Editor drafts, UI preferences and app-context measurements remain in Kotlin.

See [current core architecture](core-architecture.md) and
[app configuration intents](config-coordinator.md).

## Device validation still required

Host tests cover label decision/error cases, preparation ordering, endpoint retries,
app-directory disappearance and dynamic owner lookup. They do not verify Android
SELinux policy. Real label copying, `connectto` under Magisk/KernelSU/APatch, first
install, clear-data and reinstall with a changed UID still require device acceptance.

## Root work: typed probes and effects

The optional [direct installer](core-maintenance.md#installation-from-the-apk)
can invoke the root manager before a socket exists. It grants no access to the
session. Runtime reads and effects use typed RPC on the same socket with peer
credential checks.

- `collect_diagnostics(DiagnosticsRequest { probes, clear_dmesg })` runs a fixed probe
  set (`DiagnosticProbe`: root/debug snapshots, hook counters, dmesg, logcat by app tags /
  LSPosed boot / since a validated timestamp, kernel partitions and images, the LSPosed
  modules db and ground-truth forensic checks). Probes are Rust in
  core (`crates/core-daemon/src/device_probes`, run as core's own bounded
  `vpnhide-core probe …` child; no shell); there is no way to pass a command. The kernel log is cleared (`klogctl`) only when `clear_dmesg` is set. Output up to 64 KiB is inline;
  larger output and artifacts are written to `<app data dir>/vpnhide-core-export/`, owned
  by the app uid (0600/0700) with the dir's SELinux label, and the report carries paths.
- `submit_command(op, CoreCommand)` admits `RecoverActivation`, `ImportLegacyTargets`,
  `SetSuperkey`, `ClearSuperkey`, import with optional legacy cleanup, cleanup
  and FullReset. Privileged effect
  phases require the service's `VPNHIDE_ROOT_EFFECTS=1`. Credentials are never
  journaled; the journal stores non-secret metadata and phase outcomes.
- `remove_vpn_hide(epoch, base)` requests [full removal](core-module-lifecycle.md#disable-and-removal).
  It takes no path, manager command or other module identifier. The existing
  maintenance reset command remains a data operation and cannot mark Core.
- Generic expiring debug leases are core-owned and share durable logging
  restoration obligations. Logcat has a separate durable session lifecycle.

All these APIs cross the shared UniFFI session as generated records, enums and
errors. There are no hand-written JSON control codecs or manual FFI entry points.
Probe content and import/export files may still contain JSON. Non-root probes
remain in the real app process and run alongside the core request.
