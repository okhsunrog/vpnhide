# App configuration intents

> Direct Saves and policy reconciliation share typed delivery results. See [0006](rfcs/0006-core-state.md).

Current 2.0 contract. [Core architecture](core-architecture.md) describes the
privileged owner; this document covers app-local intent, drafts and feedback.

## Ownership

`CanonicalConfigRepository` owns one process-lived `ConfigCoordinator`: its
intent queue, pending toggles, registered drafts and one completion per app action.
It observes the shared typed `CoreSession` publication. Core owns durable commands,
phase plans, receipts and restart recovery. The old `CoreConfigIo`,
`ConfigCoordinatorIo`, app phase executor and recovery reducer are removed.

A cancelled waiter detaches without cancelling the action. Activity recreation
keeps the process queue. Local preferences remain in DataStore; app-context
measurements have their own owner.

## Typed edits and drafts

Screens submit field intent or a pure transform. Preparation reads fresh core
state, derives the write set and protects overlapping registered drafts.
`canonicalEdits` preserves unrelated roles and settings. `RemoveApp` has a broader
write set than removing a role. Explicit import uses `Replace`; ordinary edits
become an atomic flat `Batch`.

The coordinator keeps its local UI action ID. Ordinary batches use `saveFields`
with the current worker epoch and base config revision. The APK maps each
request to [fields, reconciliation or specialized work](../lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/CoreWrite.kt).
Repair and managed target preparation call `reconcilePolicy` first. Only
specialized commands allocate a durable Core operation ID. The client may
take that path after a direct request only on an explicit
`RecoveryRequired` reply from Core. It must not infer the decision from
a local snapshot, timeout or transport failure.
Core merges unrelated changes against fresh state and refuses stale overlapping
fields. Kotlin never sends a screen snapshot as an ordinary full replacement.
The pure reducer, field diff/write paths and candidate validation live in
`core-rpc::config_edit`. Local generated UniFFI calls use that implementation for
draft preparation; Kotlin only maps UI records and retains draft/intent state.
Explicit same-value writes remain intent even when the field diff is empty.
These calls perform no socket IO or effects. Core repeats validation and capacity
admission against its fresh state before persistence.

Role-set reconstruction, picker Save projection and manual/automatic hidden-set
reconciliation live in `core-rpc::config_selection`. Android supplies package
signals and scan completeness; local FFI returns the candidate without a root
request. Missing rows retain independent roles and overrides. A partial scan
retains unseen auto-hidden members; observed packages are recomputed against the
current rules. Re-enabling a role resets stale hook overrides, while roles that
stay enabled retain their overrides. These projections preserve `debugSwitch`
independently of effective capture logging.

The **Unavailable apps** dialog and `removeConfiguredPackages` share
`forgetAppSettings`. The dialog keeps only a temporary set of package names
and submits one batch on confirmation. The shared Rust reducer for
`RemoveApp` removes the package from `apps`, `autoHiddenPackages`,
`autoHideExcludedPackages` and any automatic role exceptions. Its write paths include each affected set
member. Updating a single role never implies this action. See
[Forget settings](rfcs/0006-core-state.md#forget-settings--28-december-2026).

Ports rules, preset materialization and agent policy intents share
`core-rpc::port_policy`. The disk codec uses the same checked range parser and
normalizer; UI/agent adapters call it through local typed FFI. Normalization
removes only exact duplicates, preserving equal TCP/UDP ranges. Preset identifiers
in stored config do not regenerate or replace its explicit rules. All/Preset
agent intents ignore unrelated custom-rule arguments as before. These previews
perform no RPC or effects; the writer independently rejects invalid candidates.
The editor retains its text drafts, formatting and confirmation UI.

Editor ViewModels retain drafts through recreation. Acknowledgement removes only
submitted revisions, preserving typing during Save. A draft registered after
dispatch remains visible and is reported as an overlapping UI edit; it cannot
cancel accepted root work.

## Automatic app selection

The APK sends a standalone `RussianApps` field edit with the desired roles
and a one-time choice for installed matches. The coordinator retains that
choice because a field diff cannot reconstruct it. Core computes additions
and exceptions against its current settings and one complete UID map.
The [pure rule](../crates/core-rpc/src/automatic_apps.rs) only adds missing
roles. Existing masks, port policies and the list of hidden VPN packages
remain independent. Manual edits also update the exception for that role.
Only the resulting ordinary app settings are needed by the Java hooks.

While the rule is enabled, the existing observer watches
the [global and per-profile package files](core-architecture.md) for direct writes and replacement. It arms
before sampling and re-arms on the next pass. If that file cannot be
watched, the ordinary 30-second pass still compares metadata. A new
configuration revision also triggers evaluation, covering worker restarts,
imports and capacity changes. An unsuccessful read does not acknowledge the
event. A concurrent boot delivery can supersede a scan without changing
the selected backend. Core resamples when the writer settles, using the
existing publication channel. A failed PackageManager read still waits for
the next package event or periodic observation. The writer uses the same
inventory for Native and Ports. A rejected expansion keeps the original
selection and updates the UIDs of existing targets. An explicit Save reports
the refusal directly. The selected receiver also reports a background
refusal in Native status.

Without a selected receiver, the writer reuses the known package map and
refuses an expansion that would exceed every family's UID limit. The smallest
overflow determines the explanation. A missing backend alone does not
prevent saving. Core checks again when a receiver becomes available.

## Results and uncertainty

The failure snackbar and the blocked-settings dialog use the current
`canRepair` from Core. An apply failure alone cannot offer Repair. A changed
permission replaces the notice and each click checks the latest state.
The writer independently rechecks admission before execution.

[Completion](../lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/ConfigOperationData.kt)
distinguishes a direct reply, a command receipt and no reply. A direct reply
names storage errors or carries `settingsChanged`, the current revision and any
Native, IPv4 and IPv6 delivery results, including the error or restart scope.
The flag describes the actual write on the writer. It stays false for
unchanged settings and for Repair, even when policy had to be redelivered.
The editor acknowledges confirmed settings. The bridge and automatic
materialization use the explicit change flag. Only specialized commands
produce a phase map. Component states are serialized at the JSON boundary.
After losing a Save response, wait for the writer and read the latest state.
Release the local hold after that read without clearing newer drafts or marking
the lost result successful.
SuperKey changes and import with optional legacy cleanup are durable Core
commands. Secret values are not stored in the command journal.

[Managed target preparation](../crates/core-daemon/src/server/self_target.rs)
preserves configured choices. At boot a fresh installation or an existing
user configuration uses the ordinary writer with delivery deferred to startup.
No receipt is created. If a legacy source might contribute settings, Core
requires a complete source-bound import and preserves the sources. The base
revision fences a concurrent reset. APK startup uses the same Core path with
broad draft protection and no replacement payload. A lost direct response
uses writer readback. A lost legacy import response uses the operation ID.

A lost **durable command** response is recovered by querying the same operation ID, even
when publication advanced past its in-flight state before the app observed it.
No automatic resubmission under a fresh ID is permitted. Unavailable readback does
not turn uncertain dispatch into known failure. Core reports field Save eligibility
separately from recovery. A Native hold need not block independent edits.
Original Unknown receipts stay Unknown.

Credentials remain saveable after a known activation error or capacity refusal.
Resetting appearance edits only the UI preference keys and resets the app
language. **Reset hiding settings** builds the default configuration from a fresh
read using the shared [Rust preview](../crates/core-ffi/src/migration.rs).
The app submits one revision-checked replacement with the managed self-target
and existing credential and logging preferences. Core reconciles Native and
Ports as for import. Both rule reset and removal protect unsaved drafts.

[Full removal](core-module-lifecycle.md#disable-and-removal) is explicit.
The APK requests removal once through the existing coordinator and presents
the typed result. An unconfirmed reply does not trigger a second attempt or
open the Android uninstall prompt.

## Publications, logging and capture

The publication updates confirmed config and effective app logging. One reducer
fences connection generations, request ordering, epochs and revisions. Current and
last-good state remain distinct; disconnect never becomes empty config or disabled
protection.

Core owns generic capture leases and restores the previous logging intent after
the last release/expiry. Forensic actions run in process scope, renew leases and
release in a noncancellable finalizer. Logcat recording survives APK death. The
journal's restoration obligation survives recording acknowledgement/deletion.
There are no app-local logging-token writes alongside core's writer.

Configuration feedback has one owner across navigation: pending switches, quiet
success, failure Snackbar, activation repair and a read/recheck gate. Desired
state, delivery evidence and actual diagnostic measurements stay separate.

Device-local next-boot kernel selection uses `StageBackendChoice` through this
same coordinator and operation-ID recovery path. It has no canonical edits,
protects drafts during preparation, and reports the actual Core Maintenance
receipt. Saving a choice is distinct from applying a backend; the publication
shows PendingRestart or Unverified separately from current confirmed delivery.
No automatic restart or optimistic per-toggle Save change is introduced.
