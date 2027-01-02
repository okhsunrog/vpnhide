# Persistent state - every path the project touches

> Paths used by current code. See [0006](rfcs/0006-core-state.md) for intended lifetimes. Do not remove live recovery records based on the future model.

Reference catalogue for answering "where is this stored?", "who reads X?",
and "what survives a reboot?". The storage source of truth is now the canonical
JSON config; native runtime channels use the control-v2 / telemetry-v1 text wire
from [protocol.md](protocol.md).

For each entry: format, writer, reader, lifetime, and permissions when relevant.

> SELinux contexts shown here are AOSP/default-root-manager expectations. Custom
> ROMs may relabel paths; if a write fails, check `dmesg | grep avc`.

---

## 1. Canonical Config

### `/data/system/vpnhide_config.json`

The single managed desired-state file.

- Format: JSON object, `version: 1`, `debug: Boolean`, `apps: { package ->
  roles }`, `settings.rememberSuperkey: Boolean`,
  `settings.optionalFeatures: [feature name]`,
  `settings.autoHideVpnServices: Boolean`, `settings.autoHideVpnName: Boolean`,
  `settings.autoHideExcludedPackages: [package]`,
  `settings.autoHiddenPackages: [package]`.
  The [automatic app selection experiment](config-coordinator.md#automatic-app-selection)
  also uses optional `settings.russianApps`. Its `roles` list and per-package
  `excluded` lists accept `java`, `native`, `appHiding` and `ports`.
  An empty rule with no exceptions is omitted. Existing files enable no rules.
- Roles per package: `java`, `native` (`Boolean` or hook-name array),
  `appHiding`, `ports`, and the app-owned extension `hidden`.
- Writer: VPN Hide Core only (`vpnhide-core`, `crates/core-daemon`). The app
  submits edits over the core socket (typed field batches / explicit repair) on Save,
  startup self-target preparation, the debug toggle and the APatch SuperKey
  setting. [Direct Core installation](core-maintenance.md#installation-from-the-apk)
  has no config write path.
- Readers:
  - Core, which projects it onto the selected native backend and Ports (the
    1.x per-backend activator binaries are gone; `crates/activator` is now a
    library core links).
  - LSPosed hooks in `system_server` (`SystemServerConfigCache`) directly.
  - App UI caches (`TargetsCache`, `DashboardData`), through core's published state.
- Permissions: `0640 root:system`, SELinux `system_data_file`.
- Lifetime: persistent across reboot, module reinstall, and app reinstall.

The process-owned `CanonicalConfigRepository` submits field intent to the Core
writer. Ordinary Save replaces changed JSON atomically with file and directory
sync. It returns a direct result without a retained operation. An absent file
requires explicit bootstrap, import or managed self-target preparation.
The writer keeps conflict paths in memory for the current epoch. Old
`field_revisions` and `conflict_floor` keys are ignored on read and omitted
on the next write. Specialized admission records retain their own write sets
for uncertain persistence readback and ownership validation.

### Core socket and operation journal

- `/data/user_de/0/dev.okhsunrog.vpnhide/vpnhide-core.sock`: core's tarpc socket,
  bound inside the app's device-encrypted data dir with that dir's owner and
  SELinux label, peer-checked with `SO_PEERCRED`. Only the release package in user
  0 has it; the `.dev` sandbox build and secondary-user installs cannot reach core.
- `/data/adb/vpnhide/core/operations.json`: retained specialized commands,
  legacy receipts and maintenance recovery. See section 3.
- `/data/system/vpnhide_config.json.lock` and
  `/data/adb/vpnhide/core/operations.json.lock`: permanent root-only regular
  lockfiles. Core holds both flocks from before load until shutdown. Alternate
  state paths cannot bypass ownership of either resource. FullReset preserves them.
  Only [explicit full removal](core-module-lifecycle.md#disable-and-removal)
  unlinks them as the final writer action after manager marking.
- `<app data dir>/vpnhide-core.sock.lock`: root-owned socket lifetime lock,
  preventing another server from unlinking a live socket. The app need not open it.

The 1.x root mutation transport (`/data/adb/vpnhide/app-state/`, the staged
`vhhelper-<sha256>` executable and its lane lock) is gone; Full Reset removes a
leftover `app-state/` with the rest of `/data/adb/vpnhide/` except `core/`.

### Pre-1.0 Config Files (import inputs)

Nothing writes these; up to 0.7.1 they *were* the user's config. 1.0.0 folded
them into the canonical JSON on first launch, 1.2.0 dropped that fold (and the
cleanup with it), so a device upgrading 0.7.x → 1.2.x kept the files and lost
the settings. Core maintenance captures these fixed sources; shared Rust
migration policy derives the import and Kotlin supplies previews/dialogs:

- `/data/adb/vpnhide_kmod/targets.txt`, `…_kpm/targets.txt`,
  `…_zygisk/targets.txt` — native role, package names.
- `/data/adb/vpnhide_lsposed/targets.txt` — Java role, package names.
- `/data/adb/vpnhide_ports/observers.txt` — ports role, package names.
- `/data/system/vpnhide_hidden_pkgs.txt` — hidden packages, package names.
- `/data/system/vpnhide_observer_uids.txt` — app-hiding role, **UIDs**, mapped
  back through the current `pm list packages -U` inventory.
- `/data/system/vpnhide_uids.txt` — derived from the LSPosed list by the old
  `service.sh`; deleted with the rest, never read back.

Bootstrap, merge, replace and explicit discard use typed Core commands. Core
captures complete available profile/UID inventory and binds sources by identity
and content. Persist precedes archive cleanup. Unresolved UIDs, malformed lines,
changed or unreadable inputs remain preserved. Successful complete import retains
a private verified snapshot and retired original inode; it does not erase evidence.
No missing source or old app-supplied eligibility flag authorizes deletion.
See [migration boundary](migration.md).

Absence of the files is the "already imported" marker. The banner's *Hide*
button only sets `legacyImportDismissed` in the app's `ui_settings` DataStore:
files stay, and the Settings entry keeps every action reachable.

`/data/adb/vpnhide_kpm` survives: it carries the live `ctl.lock`.

---

## 2. Module Install Dirs

Module directories are manager-owned installation state, replaced/staged by
Magisk/KernelSU/APatch. Users install one full Core ZIP. Its `service.sh` directly
execs the Rust service; `customize.sh` selects the daemon ABI at install time.
Installer/recovery shims are not runtime activators. See
[module lifecycle](core-module-lifecycle.md).

| Module/layout | Contents and current scope |
| --- | --- |
| `vpnhide_core` | Daemon, service/policy/module metadata, manifest, seven ko candidates, KPM and passive Zygisk ABI pair |
| Core `payloads/zygisk/` | One passive pair in the ZIP. An explicit Native Zygisk choice publishes matching copies under the installed Core's `zygisk/` directory. |
| Legacy `vpnhide_kmod`, `vpnhide_kpm`, `vpnhide_zygisk` | Explicit inventory/migration/recovery compatibility; not required separate installs for the unified bundle |

Earlier installations may still have a managed `vpnhide_zygisk_runtime`
entry. Its [compatibility path](core-maintenance.md#managed-zygisk-companion)
is separate from [normal switching](core-maintenance.md#conditional-zygisk-directory).
Never infer hook activity from directory presence.

The in-tree (`CONFIG_VPNHIDE=y`) backend has no module: core adopts it when
`/proc/vpnhide_ctl` reports backend `0x4`.

---

## 3. Persistent `/data/adb` State

### `/data/adb/vpnhide/core/`

Mode `0700`, root-only. Journal, ownership markers, `core.log`, plus:

| File | Format | Writer | Reader | Lifetime |
|---|---|---|---|---|
| `operations.json` | Private journal schema 23. New commands omit the legacy edit field. Startup ownership and load budgets, manager transitions, grant evidence, backend preferences, maintenance, logging restoration and bounded receipts. | Core writer, atomic rename and directory sync | Recovery reads schemas 1–23. Earlier writers require the legacy edit field. Corruption or an unsupported version refuses mutation. | Preserved by reset. 64 terminal receipts plus pinned records. Expired unresolved effects retain holds and pending write evidence. See [retention](core-architecture.md#durability-and-recovery). |
| `operations.json.lock` | permanent empty regular inode, mode `0600`, exclusive flock | core lifetime owner | another core refuses ownership before load/boot/bind | preserved by FullReset; never unlink a live lockfile |
| `diagnostic-rules.json` | root-private bounded JSON with boot, network namespace and exact inert rule identities | Core applies atomic no-clobber publication with file and directory sync before netlink creation | Core checks both dump actors before exact deletion and after teardown | held until confirmed absent; another boot retires the intent without sending any deletions |
| `diagnostic-ports.json` | root-private JSON with boot and network namespace identity | Core syncs before adding worker-UID rules in the dedicated `vpnhide_diag_ports` chain beneath `vpnhide_out` and `vpnhide_out6` | Core reads back both chains during cleanup and restart recovery | removed after confirmed same-namespace cleanup or on a different boot |
| `install-handoff/intent.json`, `published.json`, `installer.lock` | immutable bounded JSON capture / completed companion readback (each at most2MiB), private permanent installer lock; directory0700 and capture files0600 | root-only incoming install helper, intent synced before atomic grant-free publication; never canonical/journal writer | new-boot existing writer checks actual incoming/running Core and active pair before inherited receipt; malformed or interrupted state refuses or permits readback only | preserved across updates/reset; never replay publication or erase ambiguous evidence |
| `maintenance-packages/<sha256>.zip`, `copy-<operation>`, `staging.lock` | private authenticated ZIP cache (at most2 final packages, each256MiB), bounded inert temporary copies, permanent flock inode | Core replacement preparation outside writer; exclusive floor/staging leases and per-instance preparation permit | durable replacement executor through retained read-only FD; full ZIP and actual-byte checks | active/accepted package retained; only known inert prior ZIPs released with no retained work; no journal or user-config deletion |
| `maintenance-floor.json` | private schema1 accepted replacement sequence/hash, at most1KiB | replacement command writer after durable admission and before dispatch, atomic file/parent sync | package preparation under its lease; malformed/unsafe state refuses rather than becoming zero | outside receipt pruning and replaceable modules; preserve across reset/update |
| `maintenance-floor.lock` / `maintenance-floor.next` | private regular flock inode / bounded inert interrupted write | maintenance floor component | same component; unsafe leftovers refuse | lock inode persists; only safe regular temporary files are recovered under the lease |
| `supervisor.lock` | permanent root-only regular inode and exclusive flock | service supervisor | duplicate service invocation refuses | supervisor lifetime; inode persists |
| `manager-live-install.json` | root-private same-boot KernelSU install receipt with staged image identity, compatibility versions and previous update marker | root-only incoming install helper after continuity admission | supervisor rechecks manager completion and the staged image before a Builtin worker handoff | replaced on a later compatible install, ignored across boot |
| `supervisor_status` | running/restarting/stopped status and retry delay | service supervisor | diagnostics/manual inspection | overwritten as worker lifecycle changes |
| `native_boot.json` | JSON containing `status` (`NativeBootStatus` with `boot_id`) and optional `selection` | core, after the startup decision | historical debug output only. The private journal owns re-adoption. Read live delivery over RPC from Runtime. | replaced on the next boot's scan |
| `export-staging/vpnhide-probe-*` | private 0700 directories with captured artifacts | root probe children only | root publication through pinned descriptors | removed on completion/error/timeout; interrupted directories removed at daemon startup under lifetime state locks |
| `boot_status` | `key=value` boot pass report | core boot passes | debug export | overwritten each boot |
| `boot_phase` | `boot_phase=service` | `vpnhide-core service` | debug export | overwritten each boot |
| `logcat/session-<id>.log` | raw `logcat -b all -v threadtime` (0600) | core's logcat session child, through core (capped at 64 MiB / 30 min including suspend, using CLOCK_BOOTTIME) | core, which copies it to the app's export dir on Stop | kept until delivered: deleted on the app's ack, on discard, and by the next Start; kept across a core restart while undelivered |
| `logcat/session.json` | serde JSON session record (0600): id, start, limits, end state, debug status and `delivered` | core, atomically with directory fsync | core at start (`recover`: end an unfinished session as `core_restarted`, release its generic lease, keep an undelivered recording) | latest session only; discard/next Start/delivered cleanup may delete it; the independent restoration obligation stays in `operations.json` |

The per-backend `load_status` / `load_dmesg` files (`/data/adb/vpnhide_kmod/`,
`…_builtin/`, `…_kpm/`) are gone: a kmod load failure's insmod exit, stderr and
matching kernel log lines live in `NativeBootOutcome::LoadFailed`.

### `/data/adb/vpnhide_kpm/`

| File | Format | Writer | Reader | Lifetime |
|---|---|---|---|---|
| `ctl.lock` | empty advisory-lock inode, mode `0600` | core | core serializes ctl0 config/status/stats calls with `flock` | while the module is installed |

### `/data/adb/vpnhide/superkey`

- Format: APatch SuperKey as a plain text file with trailing newline.
- Writer: VPN Hide Settings when `settings.rememberSuperkey` is enabled.
- Reader: core (KernelPatch authentication for the KPM).
- Permissions: `0600 root:root`.
- Lifetime: persistent, root-only, direct-encrypted storage readable at boot.

The key is intentionally not stored inside the canonical JSON because that file
is exportable and readable by `system_server`.

---

## 4. system_server Files

### `/data/system/vpnhide_lsposed_state`

- Format: protocol-shaped readback: `vpnhide 1 status` plus LSPosed `meta`
  records (`version`, `boot_id`, `timestamp`, `aosp_sdk`, optional
  `broken_fields`) and `vpnhide 1 stats` sparse counters.
- Writer: LSPosed hooks in `system_server`.
- Reader: app dashboard via root snapshot.
- Permissions: default root/system-server write behavior; the app reads it through core's root snapshot.
- Lifetime: per boot.

`/data/system/vpnhide_hook_active` is the retired status-only marker. The Full
Reset action removes it if it remains from an old installation.

The canonical config is also in `/data/system`, but it is covered in section 1
because it is the storage root for every layer.

---

## 5. Native Runtime Channels

### `/proc/vpnhide_ctl`

Created by kmod and Builtin at init. Mode `0600`, root-only.

| Direction | Format | Writer/Reader |
|---|---|---|
| write | `vpnhide 2 config` text snapshot: `debug` + grouped `targets <hookmask> <uid>...` + `end` | core writes; kernel parses via shared protocol code |
| write | `vpnhide 3 raw` command (arm, activate, renew, revoke, status) | Core controls one diagnostic thread |
| read | `status` + `raw-state` + `stats` text response | Core reads and validates |

The state is in-kernel and per-boot. The proc write replaces the whole config,
so core delivers one bounded snapshot.

### `/proc/vpnhide_diag`

Created by the `.ko` backend alongside the control node, read-only, root-only.
Diagnostic surface only: it is **not** part of the frozen control/telemetry wire
and nothing parses it. It reports what `/proc/vpnhide_ctl` cannot — per-probe
registration, kretprobe/kprobe `nmissed` counters (so an exhausted
`VPNHIDE_KRETPROBE_MAXACTIVE` is visible), the active vs installed hook masks,
and the live `is_vpn_ifname()` verdict for every netdev in the reader's netns.
The verdict is reported as-is, bugs included, so a false-positive interface match
shows up instead of being hidden by a corrected copy of the logic.

The debug bundle cats it verbatim into a `kmod_diag` section. No UI surface.

### KPM Supercall Channel

No file or proc node. Core sends the same `vpnhide 2 config` text
wire through the KernelPatch KPM ctl0 supercall. On APatch/FolkPatch it invokes
the supercall directly with the saved SuperKey when present, otherwise with the
runtime's trusted `su` token when that grant is available. On KPatch-Next it
uses `kpatch kpm ctl0` from the runtime's own CLI. Status/stats use the same
ctl0 request/response channel.

### Zygisk Module-Dir `targets.txt`

Legacy `/data/adb/modules/vpnhide_zygisk/targets.txt` is derived compatibility
state. The bundled contract uses a verified recipient and boot/operation/
generation-bound authorization, with journaled publication/revocation. The
writer reads the new policy back before returning the result of a Save.
The regular observer can detect subsequent changes. A diagnostic worker
is independent of both reads. Removing authorization does not unload
existing process hooks. The [current writer](core-architecture.md#managed-lifecycle-writer)
checks the managed recipient separately from the Core catalog.

---

## 6. LSPosed Runtime Resolution

The LSPosed hooks read canonical JSON directly in `system_server` and resolve
package names to appIds through `/data/system/packages.list`, never through
PackageManager. Caller matching uses `callingUid % 100000`, so all Android user
profiles for the same appId are covered. `java: true` enables every LSPosed VPN
sanitizer for that app; `java: ["hook_name", ...]` enables only the named
LSPosed Java hooks for the app. App-hiding package visibility is controlled by
`appHiding`, not by the Java VPN hook list.

Packages sharing an appId use the **union** of their enabled Java hook lists.
A disabled Java role (or empty list) contributes no hooks; it does not veto
another package's selection. Binder cannot distinguish those packages at the
UID boundary, so the union applies to the whole group in every profile. Canonical
JSON still stores each package's intent. The Java hook dialog explains this when
the package inventory identifies a shared appId; the offline guide describes it
regardless of inventory availability.

Inotify invalidates the cache on canonical-config changes. Independently, a
one-second poll fingerprints **both** canonical JSON and `packages.list`, including
device/inode, size and nanosecond modification/change times. A load compares both
fingerprints before and after reading, and publishes only under the same
invalidation generation. A late invalidation cannot be overwritten by a reader.
Each call attempts at most two reads. If the sources keep changing (or cannot be
statted), it returns the previous coherent snapshot, or an empty fail-open policy
at startup. A separate one-second retry deadline bounds I/O and error reporting,
even if more invalidations arrive; it does not mark the old snapshot as current.
The first call at or after that deadline retries without needing a watcher event.
A stable missing canonical file or explicit empty config replaces the previous policy. Read/parse errors retain the last successful policy (or fail open at startup)
and trigger another read after one second even if metadata did not change. A
blank, malformed or unsupported JSON file is an error; intentional reset is a
valid empty canonical object or removal of the canonical file. LSPosed telemetry
exports `policy_read_status=error` and `policy_read_error` until reading succeeds.
Telemetry uses same-directory atomic rename only; replacement failure preserves
the previous complete file and schedules another write without clearing counters.

---

## 7. iptables

Two chains in the filter/OUTPUT path:

- `vpnhide_out` for IPv4 loopback.
- `vpnhide_out6` for IPv6 loopback.

Core uses `iptables-restore --noflush` and `ip6tables-restore --noflush`.
[PortsRuntime](../crates/core-rpc/src/runtime.rs) owns the IPv4 and IPv6
delivery states and attempt context. A specialized command may also retain
its own historical family report. The root snapshot probe checks chain
existence (`ports_chain`). Presence alone cannot confirm the current policy.

The chains live in the kernel for the current boot. Core applies both families
at startup and forces a second pass 30 seconds later. Save can skip each
unchanged, confirmed family independently. A new UID, an observed rule loss
or a changed recipient can require work without a Save. See
[reconciliation](core-architecture.md#native-ownership).

---

## 8. App-Process State

### App UI language

Settings → Appearance → Language uses AndroidX AppCompat's per-app locales.
An empty locale list follows the system; explicit choices are `en`, `ru`, and
`zh-CN`. On Android 13+ the platform owns persistence and exposes the same
choice in system app-language settings through `res/xml/locales_config.xml`.
On Android 9–12 AppCompat's `autoStoreLocales` stores the choice in app-private
storage. This preference never enters the root canonical config or core.
Activity recreation preserves saveable navigation state. Locale changes update
Dashboard wording and diagnostic labels without invalidating root observations
or requesting another diagnostic run.

### DataStore `ui_settings`

`settings/SettingsRepository.kt` keeps UI preferences other than language in one Preferences
DataStore named `ui_settings` (`filesDir/datastore/ui_settings.preferences_pb`):
theme (`dynamic_color`, `amoled`, `contrast`, `seed_color`, `corner_style`,
`theme_mode`), `animations_enabled`, `haptics_enabled`,
`full_protection_role_labels`, `background_update_checks`,
`agent_control_enabled`, the developer switches `suppress_changelog` and
`ignore_version_mismatch` (both still fall back to `suppress_version_warnings`,
the single key they were split out of, until each is set on its own),
`settings_hint_seen`,
`donate_prompt_dismissed`, `legacy_import_dismissed`, and the update worker's
`last_notified_update_version`. Nothing here affects hiding: the runtime flags
(`debug`, `debugSwitch`) and every role live in the canonical JSON. It survives
reboots and app updates and is wiped on app reinstall; Vector's prefs redirect
does not apply to it.

### SharedPreferences `vpnhide_prefs`

Accessed through `context.getSharedPreferences("vpnhide_prefs", MODE_PRIVATE)`.
Keys currently in use:

- `last_seen_version: String`: changelog dialog.
- `help_collapsed_*: Boolean`: help accordions.

`debug` / `debugSwitch` are not stored here anymore. Diagnostics and debug
capture state comes from core's typed publication, durable leases and recorder
session. Canonical JSON holds the effective runtime logging flags.

Vector LSPosed redirects this storage to:

```sh
/data/misc/<vector-uuid>/prefs/dev.okhsunrog.vpnhide/vpnhide_prefs.xml
```

Writing `/data/data/dev.okhsunrog.vpnhide/shared_prefs/` by hand does not affect
the app when Vector is active.

### `filesDir`

`/data/user/0/dev.okhsunrog.vpnhide/files/vpnhide_zygisk_active`

- Format: `key=value`: `authorization_generation`, `version`, `boot_id`, `pid`, `timestamp`,
  `requested_hooks`, `installed_hooks`, and optional `filesystem_error`.
- Writer: Zygisk module when the current forked target process is the VPN Hide
  app. This is canonical/native self-targeting for the heartbeat, not LSPosed
  module scope.
- Reader: app root snapshot, debug export and startup cleanup.
- Lifetime: per app launch, stale records removed when boot_id changes.

`/data/user_de/0/dev.okhsunrog.vpnhide/cache/vpnhide_zygisk_active`

- The dedicated Zygisk self-test process writes its own one-shot report to
  device-protected cache. Its APK-side Rust client consumes it during the
  existing worker submission. The reader checks boot, PID and process start
  ticks. An interrupted run cannot lend its report to another process.
- Same hook fields plus `start_ticks`. A failed installation reports zero
  installed bits. The [retained report](diagnostics.md#dashboard) contains the
  group masks and policy generation. No raw error text is sent to Core.

Root-differential checks (ground truth, per-app VPN state) run inside core
(`collect_diagnostics` probes `GroundTruthChecks`, `AppVpnState`); a live KPM is
identified by core's boot selection, not by a KPM listing. The 1.x `vhhelper`
staged into `/data/local/tmp` is gone.

### `cacheDir`

Used for temporary debug/export files (core writes oversized probe outputs,
kernel images and the finished `logcat-session-<id>.txt` into the app's export dir,
owned by the app) and a copied read-only
LSPosed config DB:
`vpnhide_lspd_modules_config.db` plus optional WAL/SHM sidecars. These are
deleted after use.

---

## 9. External Paths Read

| Path | Owner | Purpose |
|---|---|---|
| `/data/adb/lspd/config/modules_config.db` | LSPosed/Vector | Dashboard checks module enabled state and System Framework scope |
| `/data/misc/<vector-uuid>/prefs/<pkg>/` | Vector LSPosed | Redirected SharedPreferences |
| `/data/system/packages.list` | Android system | system_server package -> appId resolution |
| `/proc/sys/kernel/random/boot_id` | kernel | Freshness checks for per-boot records |
| `/proc/version`, `/proc/modules`, `/proc/config.gz` | kernel | kmod diagnostics |
| `/proc/net/{route,ipv6_route,if_inet6,tcp,tcp6,udp,udp6,dev,fib_trie}` | kernel | diagnostics and native hiding vectors |
| `/sys/class/net/`, `/sys/class/net/<iface>/operstate` | kernel | native fixtures/hook vectors and explicit forensic observations; no Dashboard VPN gate |

---

## 10. Boot-Time Sequence

```text
Core service:
  establish production paths and lifetime locks
  load/reconcile canonical policy and private journal
  serve app socket independently of slow PackageManager readiness
  prepare verified catalog + UID inventory + full policy outside writer
  writer syncs exact attempt intent before any effect
  execute/reconcile bounded attempt; Unknown retains holds
  confirm terminal evidence before publishing readiness
  apply independent Ports work after its own readiness
  monitor backend facts and own bounded autonomous diagnostics

system_server:
  install LSPosed hooks and report actual installed scope
  self-read canonical JSON + packages.list without PackageManager re-entry

Zygisk (when a supported discovery/authorization path exists):
  Core validates the installed libraries and recipient before publishing
  verify exact current boot/operation/policy authorization before target hooks
  non-target and server callbacks retire the library
  self-test a fresh process after publication; old hooks may outlive revoked authority

```


---

## 11. Lifetime Cheat Sheet

| Lifetime | Examples |
|---|---|
| In-kernel per boot | `/proc/vpnhide_ctl` state, KPM in-kernel state, iptables chains |
| Per boot / last apply files | `/data/adb/vpnhide/core/native_boot.json`, `/data/adb/vpnhide/core/boot_status`, `/data/system/vpnhide_lsposed_state` |
| Per app launch | `filesDir/vpnhide_zygisk_active` |
| Persistent root-managed | `/data/system/vpnhide_config.json`, `/data/adb/vpnhide/superkey` |
| Module-dir derived state | Bound Zygisk authorization; legacy targets file only in compatibility layouts |
| Compatibility leftovers | Only explicit verified cleanup; no speculative next-boot deletion of a removed module's state |
| Source-bound import cleanup | Inputs in section1 are archived with verified identity; incomplete/changed sources remain. FullReset preserves Core journal/retention |
| Wiped on module reinstall | files under `/data/adb/modules/vpnhide_*/` |
| Wiped on app reinstall | app SharedPreferences (except Vector redirects the physical path under `/data/misc/<uuid>/prefs/`) and the `ui_settings` DataStore |

Core owns temporary diagnostic resources and verifies teardown. A managed
TUN has a descriptor and a session-bound identity. Never remove an interface
by name alone. Address, route, rule, framework and Ports fixtures have their
own controls. Preserve pending cleanup across interruption where required.
Run evidence is in memory and expires with the Core epoch. The Android worker
performs bounded unprivileged observations. See the [collector map](diagnostics.md)
for the current split between processes.

`/data/adb/vpnhide/core/maintenance/<operation-id>/` is private persistent source
retention outside replaceable module directories. The legacy maintenance executor
creates exclusive `*.snapshot` files from verified source bytes, fsyncs them, then
moves the bound original inode to `*.retired` with no-replace rename and verifies
its identity/content. The retired inode is retained, so a legacy process still
holding it cannot lose later writes. Source/destination symlinks are refused;
changed sources are preserved/restored without overwriting a new original path.
The journal stores source identity, plan and cleanup results. Older readers
must not reset native attempt limits, exposure or holds. Interrupted cleanup stays Unknown and is never replayed.
FullReset preserves this Core state/retention directory alongside the journal.
Explicit removal erases it after reset and manager marking. Ordinary removal of
the ZIP alone preserves both.

The APK replacement document adapter writes only its app-private
`files/core-maintenance/<signed-hash>.zip`, using a bounded temporary copy and
atomic rename. Accepted or definitively refused submissions release this input;
unknown submissions retain it and query the same operation ID. Core executes only
its independently verified private copy, never this app-writable source path.
