# VPN Hide 2.0 roadmap

**Development branch.** The [latest released 1.x baseline](https://github.com/okhsunrog/vpnhide/releases/tag/v1.3.1)
is the comparison point for the 2.0 transition. This is the sole current work index.
Read [product goals](docs/product.md), [architecture](docs/architecture.md) and
[decisions](docs/rfcs/README.md) before interpreting the status below.

## Decisions and current priorities

Use a [GitHub Pre-release](docs/releasing.md#20-release-candidates) for
volunteers in the VPN Hide Telegram community. Keep one stable update feed
for the APK. The maintainer decides final scope and timing after seeing results.
Do not publish or message anyone based on this plan. Keep progress distinct
from host tests, device qualification and release signing.

## Current implementation cycle

Review baseline `aafda94c` · APK/Core RPC47, private journal21, canonical JSON
schema 1, native control2/telemetry1. See [build contract](crates/build-contract/src/lib.rs).
Versions here identify the baseline, not a compatibility rule for future releases.

### Where to resume

The current [Core state](docs/rfcs/0006-core-state.md) cutover is closed.
Keep reading journal schemas 1–23. Reopen state work for concrete failures.
The [direct Zygisk policy experiment](docs/rfcs/0007-native-lifecycle.md#direct-zygisk-policy-experiment)
keeps the one-module layout. RPC54 removes per-process loader receipts and
their diagnostic fingerprint fields. RPC55 adds the explicit removal request.
RPC56 adds the legacy active-network observation. Install its APK and Core
together. Field edits still use [Save](crates/core-daemon/src/server/save.rs).
Earlier experimental pairs with the same RPC number could still be incompatible. Follow the
[development policy](docs/development.md#rpc-during-local-development)
before separate distribution.

**Android integration, 16 December.** Pixel 7 Pro, Android 17, KernelSU Next,
bundled kmod, filesystem paths enabled. Debug APK `c0fdfb12` rejected a write
against RPC47 without changing the file. The same APK worked with RPC50 Core
`c0fdfb12` and `43ed9656` via full manager ZIPs with reboot. Checked worker
executable hashes, journal 21 → 23, a Save with Native held and both Ports
families applied, and boot recovery without clearing old operations.
Two worker crashes recovered with the APK running and stopped. Killing the
APK after persistence lost the reply and still left the requested policy
applied. Removal and two reinstalls changed UIDs without another Save.
Checked Native delivery digests against independently supplied package maps,
kernel target counts and both firewall chains. A missing IPv6 rule was
restored without an IPv4 rewrite. The self-test reported 22/22. This covers
the tested kmod combination only. Signed distribution, live replacement,
other managers and provider-specific tests remain separate.

**Native Auto, 16 December.** Core `1ebdd045` retained kmod on two Pixel
boots with identical settings before installing KPatch-Next. Nine
ARM64 tests used fixture inputs on the same phone, including KPM continuity,
eligibility and ownership refusal. Linux QEMU 6.1 passed 43 kmod and 40 KPM
checks. Those runs test the modules separately from Android Core selection.
With KPatch-Next-Module v0.0.1 on Android 17 (6.1.172), the same Core first
loaded kmod. A manual KPM preference kept kmod active until reboot. Returning
to Auto retained KPM across two reboots with unchanged settings. The manager
reported VPN Hide loaded and the kernel module list contained no vpnhide_kmod.
This verifies backend selection and delivery. See the [self-test results](#diagnostic-self-test-simplification)
for the remaining KPM coverage gap.

**Auto fallback, 16 December.** With KernelSU Next and KPatch-Next on the
test Pixel, two isolated test builds dropped the first prepared file descriptor
before loader dispatch. Core recorded the refusal, loaded the other family
in the same boot and applied policy in both directions. Each transition passed
two 22/22 runs. Restarting the worker preserved the attempt history and budget.
The fault injection is absent from the source build. These tests cover
pre-dispatch refusals. No signature rejection or ambiguous live load was
induced on the device. Host and Linux ARM64 QEMU tests cover refusal evidence,
persistence faults, late ownership changes and the two-attempt limit.

Work on one end-to-end change at a time. Update the implementation reference
as each change lands. The [open experiments](#open-experiments) can proceed
independently when a suitable stand is available. Keep the 32-bit device
experiment deferred.

| Area | Current code | Next deliverable |
|---|---|---|
| [Core state](docs/rfcs/0006-core-state.md) | One writer, direct field Save, settled readback, typed per-recipient delivery, specialized receipts. | Integration passed for the tested kmod pair. Keep specialized crash recovery and the historical reader. |
| [Package settings](docs/config-coordinator.md) | Shared edits, role previews and UID capacity accounting. Clearing and rechecking an absent manual package ([377](https://github.com/okhsunrog/vpnhide/issues/377)) verified on Pixel. | See [profile and report tests](docs/archive/2026-12-29-android-qualification.md#reports-and-app-profiles). Verify package changes during an unavailable receiver and compare a real OEM clone profile. |
| [Native selection](docs/rfcs/0007-native-lifecycle.md) | Auto prefers Builtin, then eligible kmod or KPM, retaining the previous compatible kernel choice. A proven no-effect refusal allows one alternative at boot. Manual choices exclude Builtin. | [Builtin takeover](docs/archive/2026-12-29-android-qualification.md#builtin-takeover) passed on Pixel 8 Pro. Verify fresh Auto with only KPM eligible and explain an automatic backend change. |
| [KMI resolution](docs/rfcs/0001-automatic-gki-kmi-selection.md) | [6.12 generations 6 and 7](docs/rfcs/0007-native-lifecycle.md#28-december-2026--experimental-612-generation-selection) in one experimental ZIP. [Linux QEMU selection and Android 17 upgrade](docs/archive/2026-12-28-gki-ddk.md#unified-catalog-experiment) passed on the tested images. [State exports](docs/debug-bundle.md) include page size. | Confirm generation 7 under Android and physical manager upgrades before adoption. Review the [android13-5.10 export limitation](docs/archive/2026-12-28-gki-ddk.md#why-android13-510-rejects-the-module). Experimental preflight remains off in production. |
| [Zygisk](docs/rfcs/0007-native-lifecycle.md#zygisk-packaging-experiment) | [One Core entry](docs/core-maintenance.md#conditional-zygisk-directory), conditional `zygisk/`, direct exit to Auto, kmod or KPM. Previous paired installs keep their compatibility path. | Direct policy and the [worker heartbeat](docs/archive/2026-12-29-zygisk-direct-policy.md#worker-heartbeat-and-layer-results) are in main. Check provider advice on other Android versions. Compare [earlier provider results](docs/archive/2026-12-29-android-qualification.md#provider-differences) and [switch recovery](docs/archive/2026-12-28-zygisk-layout-comparison.md#integrated-switching-and-recovery). Mixed ABI remains separate. |
| [Diagnostics](#diagnostic-self-test-simplification) | Core owns an autonomous run, typed outcomes and publication. | Keep component status, per-check outcomes and support reports distinct. Investigate missing controls and cold starts on slower devices. |
| [Migration and recovery](docs/rfcs/0009-release-and-compatibility.md#installation-and-migration) | [Standalone migration](docs/core-maintenance.md#standalone-upgrades) from released 0.7.1, 1.0.0 and 1.3.1 with Ports exercised on Pixel 7 Pro, Android 17, KernelSU Next. On Magisk 31.1 in Android QEMU, 1.3.1 kmod and Ports migrated in two boots. Target rules followed a new UID after reinstallation. | [Reset and removal](docs/archive/2026-12-29-android-qualification.md#reset-and-removal) checked on Pixel 7 Pro, Magisk and APatch guests. Verify the new UI on Builtin. Qualify other manager migrations and interrupted work. |
| [Versions and updates](docs/rfcs/0009-release-and-compatibility.md) | Dashboard and WorkManager compare the advertised APK and Core separately. [Two feeds](docs/releasing.md#unified-distribution-and-legacy-feeds) share a release tag. [Core installation](docs/core-maintenance.md#installation-from-the-apk) defaults to manager confirmation with direct root access as an option. | Collect feedback on both methods. Review retirement of the previous Core command separately. Verify signed reuse in hosted CI before publishing a component-only release. |
| [2.0 candidates](docs/releasing.md#20-release-candidates) | Rehearsed 1.3.1 → RC.1 → RC.2 → 2.0.0 on ARM64 Android 17 QEMU with Magisk 31.1, Vector and kmod. Local HTTPS and signed test pairs. The app retained rules and offered the next matching Core without an RC feed. | Check the first hosted draft, its Pre-release flag and the three public assets. Verify live downloads only after publication is approved. |
| Installer qualification | Both methods installed the signed Core on Pixel 7 Pro with KernelSU Next 3.4.2. The two paths also covered first install and Core-only updates on Magisk 31.1 and APatch 11307 in ARM64 QEMU. Local feeds, signed test releases, unchanged APK and settings across the updates. | Check the first published pair and real downloads. Verify other manager builds and hardware. Investigate worker start timeouts and incomplete framework controls on cold TCG boots separately. |
| [Setup and UI](docs/product.md) | APK, one public Core ZIP, integrated Ports and offline help. The interim Dashboard groups Checks, Java and Core. | Review the final design separately. Test primary setup without reading the forum. Give one action for each actionable problem. Align RU/EN/ZH with delivered behavior. |

## Temporary adapters still to remove

This is the live removal list for [0006](docs/rfcs/0006-core-state.md) and
[0007](docs/rfcs/0007-native-lifecycle.md). Keep completed retirements in
[the cutover table](#core-state-cutover-and-deletions). A durable action in
today's code does not establish a permanent durability requirement.

| Adapter | Exit condition |
|---|---|
| Zygisk grant receipts | New confirmed grants retain scoped settings. Keep the full reader for interrupted writes and historical receipts pending the prerelease compatibility decision. |
| Specialized command plans and readback | Keep the disk reader and query path for interrupted operations, grant work, migration, credentials, capture, reset and maintenance. Revisit individual flows only after their replacements pass fault tests. |

## Core state cutover and deletions

[0006](docs/rfcs/0006-core-state.md) remains the target. RPC50 is an intermediate
step. For each slice retire the old producers and their consumers together.

| Slice | Remove or replace | Verification |
|---|---|---|
| Worker-local delivery | Removed reconstruction of current delivery by walking retained commands. Keep durable startup ownership. | Restart before new delivery, failed reapply, receipt pruning. |
| Logging maintenance | Removed unconditional one-second writer wakeups and idle copies of the journal and settings. | Restore logging on restart with no incoming command. Check active leases, deadlines, loss of the clock and shutdown. See [measurements](docs/core-architecture.md#idle-writer-and-logging-recovery). |
| Short state reads | Removed whole-publication copies for admission, direct delivery checks and waiting RPC reads. Narrowed periodic samples and moved the app map into disk JSON once. | Compare config bytes and allocations, reject stale samples, retry a missed UID change, check long polls and delivery holds. See [measurements](docs/core-architecture.md#idle-writer-and-logging-recovery). |
| Typed projection | Removed schema-1 re-encoding and parsing from Native and Ports delivery, the unused activator file reader, the family translation and per-family copies of the selection map. | Compare all four Native outputs and both firewall families against the legacy reader. Check invalid ranges, unsupported versions, inactive overrides and shared UIDs. |
| Field batch reduction | Removed a whole-config clone per field and two redundant work copies in the writer. | Compare old and new results for 10, 100 and 500 edits. Verify repeated edits to a single app and an unchanged caller input. See [measurements](docs/core-architecture.md#batch-editing-cost). |
| Direct field Save | Removed APK field Save ID allocation, terminal receipt queries, retained Save candidates and phase syncs on this path. Keep specialized grant and maintenance records. | Fault before/after rename, disconnect, stale editor, storage failure, independent IPv4/IPv6, unchanged journal. |
| Recovery actions | Removed unconditional Apply again from failure notices and unconditional retry advice from translations. | Denied Repair with editable or paused settings, grant withdrawn while the notice is visible, allowed Repair. |
| Runtime and reconciliation | Removed `PolicyChanges::between`, revision forwarding, `ApplyEvidence`, `CoreApplyIdentity`, revision joins in `CoreDashboardData` and receipt-based diagnostic joins. Statistics and export read attempt details from the current binding. | Change resolved UID with identical JSON, recover from unavailable PackageManager without another event, lose one receiver, restart a worker, replace external rules, preserve an unrelated applied policy. |
| Typed results through the APK | Removed `ApplyResult::phase`, delivery phase translation in `CoreSaveReply` and Kotlin phase inference for direct delivery. Retire generic feedback as localized recovery actions replace it. | Carry typed reasons, restart scope and family outcomes through Rust, RPC, UniFFI, UI, bridge and export. |
| Field command retirement | Removed `CoreCommand::Edit`, client and FFI `submit_edit`, arbitrary boot edits, the Kotlin command wrapper and mock Save receipts. Keep the preview-only `CoreEdit` and the old disk reader. | Reject old Edit messages, exercise Save over a real socket, check explicit Import and Repair recovery. |
| Editor conflicts | Removed the journal's field revision map and conflict floor, receipt pruning as an editor boundary, startup reconstruction of the field map and the unused operation map adapter. Keep a single bounded guard for the current epoch. | Merge disjoint edits, reject stale overlap, compact the index, read an old journal with outstanding work. |
| Ports at boot | Removed the two boot operation IDs, receipt queries, journaled Ports repair plans and the no-writer placeholder operation. Save, boot and specialized commands share one Ports delivery function. | Both passes, forced reapply after netd resets, changed UID, unavailable inventory, partial failure, restart and retained holds. |
| Managed target at boot | Removed ordinary boot allocation, candidate persistence and receipt lookup for fresh installs and configured users. Reuse direct commit, with delivery deferred to startup. | Fresh boot, unchanged restart, overlapping reset, malformed input, real legacy import, managed hold. |
| Independent Ports state | Removed `NativeBootStatus.ports`, the shared Native handle from firewall delivery and the duplicate Kotlin family verdicts. The app reads attempt context and results from PortsRuntime. | Preserve a newer Native observation across a Ports pass. Check source, per-family outcome, diagnostic freshness and exported fields. |
| Native delivery and statistics | Removed the duplicate phase outcome and optional operation as the sole delivery identifier. Use typed direct sequence or retained command identity. Setup health, filesystem status and source reach Kotlin as enums. | Two Repairs with identical bytes and revision, counter invalidation, typed reasons, restart scope and schema 19 export. |
| Startup versus policy | Removed `NativeBootOutcome::DeliveryFailed` and `CapacityExceeded`, the publication of policy outcomes through boot reports, and reconstruction of Native successes from a command phase. The live attempt carries typed context through UniFFI, Kotlin and export schema 20. | Preserve selection on refusal, clear stale detail on success, reject a receipt without live delivery, check UID reports on Repair and a specialized grant failure. |
| Backend preference | Removed Builtin from manual requests, the settings picker and the set of writable options. Retain exact recovery pins. Derive options, capacity families and stage at the read boundary. | Reject Builtin as manual input, keep the old disk reader, preserve the preference through an override, require a confirmed apply. |
| Kernel load plan | Removed the catch-all loader and runtime rejection of impossible plans. Plan, prepared action, budget and quarantine only admit kmod or KPM loads. | Read original load records and reject malformed ones. Adopt a compatible Builtin with a manual preference. Hold an unverified resident without loading a second module. |
| Recovered recipient | Track the recipient of a known kernel refusal and use active load parameters for restart advice. Remove the startup report lookup for current filesystem state. | Replace a control node, observe a conflicting owner and return, keep the same refusal and lose a reply. Avoid repeated writes, activation or new receipts. |
| Native observation | Replaced the independent active flag, optional telemetry, conflict flag and freshness with `ObservedOwner`. Keep secondary KPM inventory detail separate. | Recognized KPM without status, unknown kernel, competing owners, conflict clearing, UID recovery and a secondary KPM error alongside Builtin. |
| Native lifecycle and execution | Removed the shared mutable `NativeBootHandle`. Only the verified binding owns its policy. Runtime derives lifecycle and current delivery. A local executor cannot survive the request. | Conflict, loss, rebind, pending or failed startup, stale observer read during KPM delivery, interrupted Save, grants and authorization recovery. |
| One Native publication | Removed `StateSnapshot.backend`, stored `native_view`, mutable applied/selected fields, the runner’s selection cache, UniFFI `CoreNativeBackendStatus` and Kotlin `CoreBackendView`. Startup cannot write over live observation. | Restart, no owner, delivery failure, blocked observation during a UID change, independent Ports, currentness in Dashboard and diagnostics. |
| Native at boot | Removed automatic operation allocation, phase execution and terminal lookup for an already selected kernel backend. Startup still records ownership and load attempts. Only grant publication and pending authentication request a dedicated Native operation. | Check two worker epochs, identical delivery, changed control owner, retained and expired holds, no updates to startup evidence during policy delivery. |
| Direct write feedback | Removed synthetic Persist phases, UI inference from revision changes and phase checks in the ordinary editor, bridge and auto-hide paths. The writer returns whether it changed settings. | Unchanged intent and Repair, changed settings with partial delivery, lost response, overlapping drafts and command receipts. |
| APK reconciliation | Removed ordinary `Repair` and `PrepareSelfTargets` operation allocation, receipt queries, and the unused Kotlin operation observer. Use the same writer for direct replies. Explicit recovery and legacy import retain operation IDs. | Direct repair twice, over-capacity policy, unchanged journal, startup, lost reply, stale epoch, actual legacy input and held activation. |
| Specialized command inputs | Removed `DurableAction::take_edit`, synthetic repair markers, credential toggles and self-target batches. New receipts use typed commands. Keep the [legacy reader](docs/core-architecture.md#durability-and-recovery) for existing journals. | Recover interrupted writes and grants, reject mixed records, preserve old import identity, verify logging overrides, conflicts and secret redaction. |
| Specialized execution | Removed `CommandSpec`, `SubmitOptions`, `PlanKind`, caller-supplied phase lists, the effect vector and `execute_edit_opts`. Only [durable actions](crates/core-daemon/src/server/durable.rs) select phases. Removed the duplicate startup result and standalone Ports phase wrappers. | Assert exact phase order for capture, cleanup, reset, credentials, explicit recovery and Native authorization. |
| Unfinished operation inputs | Share immutable requests and candidate settings between journal copies. The allocator no longer clones settings to reserve an ID. The recovery hook checks the action directly. | Compare persisted bytes, independent phase changes and compaction of one copy while another still holds the exact inputs. See [measurements](docs/core-architecture.md#durability-and-recovery). |
| Compact specialized receipts | Schema 22 removes retained copies of completed batch and replacement inputs and their candidate settings outside grant recovery. Phase updates no longer reconstruct the request. | Read prior schemas, reject compacted unfinished work, deduplicate after restart, preserve a lost Persist, retain Zygisk handoff evidence. See [measurements](docs/core-architecture.md#durability-and-recovery). |

## Diagnostic self-test simplification

Follow [0008](docs/rfcs/0008-self-test-and-dashboard.md) and the [current collector map](docs/diagnostics.md).

- [x] [GKI 5.10 and 5.15 KPM regression coverage](kmod/kpm/README.md#validation-and-support-boundary) for IPv6 addresses, ordinary interface names and socket options on first access. Use the existing paired TUN run on every GKI branch.
- [x] [Vendor KPM regressions](kmod/test/README.md#vendor-kernel-regressions) on ARM64 Linux QEMU. Full and paired TUN tests cover Xiaomi 4.14, LineageOS 4.19 and OnePlus 5.4 alongside the existing AOSP checks. Run locally when the relevant layouts change.
- [x] Coverage matrix and per-check outcomes for 22 groups. [Android KVM](docs/archive/2026-11-26-diagnostic-coverage-matrix.md) verified the framework-only scenario and missing expected hooks.
- [x] Kernel reads owned by Core. Root plus TUN twin in normal kmod/Builtin code. [Linux comparison](docs/archive/2026-11-29-native-twin-qualification.md), [Android kmod comparison](docs/archive/2026-11-29-kmod-vfs-qualification.md) and [non-target regression](docs/archive/2026-11-28-qemu-non-target-and-route-twin.md) cover specific images.
- [x] [Integrated Android ARM64 kmod](docs/archive/2026-11-29-core-tun-twin.md) confirmed 13 native groups with optional paths. Java and Ports timed out in those TCG sessions.
- [x] KPM twin on Linux 6.1 and 6.6 with enabled and disabled filters. The control exposed an IPv6 RTM_GETADDR leak. Corrected the GKI layout and verified 22/22 across five Pixel runs on KPatch-Next.
- [x] Fixed both [KPM interface path failures](docs/archive/2026-12-28-zygisk-runtime.md#optional-interface-paths-on-kpm) in Linux QEMU on the Cuttlefish 6.12.74 kernel. Verified the [twin and 40 vectors](kmod/kpm/README.md#diagnostic-coverage) on 6.12.74, 6.12.89, 6.1 and 6.6. [Android ARM64 QEMU](docs/archive/2026-12-29-android-qualification.md#android-arm64-qemu) also passed four consecutive 22/22 runs with KPatch-Next.
- [x] Removed Native RAW from the three kernel backends, Core, the worker protocol and debug exports. Java stimulus phases remain. On Pixel 7 Pro with KPatch-Next, RPC51 pair `0a6c5e46` passed the automatic run and ten consecutive 22/22 runs with filesystem paths enabled. Builtin passed compilation and integration-script tests only.
- [x] Fixed Zygisk's IPv4 size query and short-buffer handling. The [Pixel 7 Pro comparison](docs/archive/2026-12-28-zygisk-layout-comparison.md#ipv4-address-count) with NeoZygisk 2.4 and Vector 2.2 went from 21/22 to ten consecutive 22/22 runs across two boots of the B prototype.
- [x] Pixel 8 Pro on Android 17 with Builtin 6.1.172, NeoZygisk 2.4 and Vector 2.2. Four boots through `1957a9aa` yielded fourteen 22/22 runs with paths enabled. Verified two live worker replacements and a worker restart. The Builtin path bit appears after policy delivery.
- [x] Fixed [transient TUN cleanup observations](docs/archive/2026-12-29-zygisk-direct-policy.md#concurrent-fixture-cleanup) during concurrent Core child launches. Both the instrumented and ordinary builds passed 50/50 self-tests under counter read load on Pixel 7 Pro.
- [x] Fixed [false KPM invalidation under concurrent reads](docs/archive/2026-12-29-zygisk-direct-policy.md#kpm-freshness-under-counter-load). On Pixel 7 Pro all 36 runs stayed current, and reading counters alone no longer triggered another run.
- [x] Compared [Zygisk Next and ReZygisk](docs/archive/2026-12-29-android-qualification.md#provider-differences) in the combined Core on Pixel 7 Pro. ReZygisk 515 failed on this Android 17 build. Upstream build 562 passed.
- [x] Compared the 1.3.1 Java hook groups and autonomous self-test. The eight hook groups remain. The [network checks](docs/diagnostics.md#android-network-observations) now isolate three synchronous outcomes and cover NOT_VPN, LinkProperties routes and matching callbacks within the existing rows.
- [x] Include the by-type handle ([144](https://github.com/okhsunrog/vpnhide/pull/144)) and `VpnTransportInfo` in the existing network list and capability checks. A missing control from the app is distinct from registration in system_server.
- [x] [Pixel RPC53 comparison](docs/archive/2026-12-28-android-network-self-test.md) with and without routed VPN, and offline. The separate legacy active-network probe saw 31 matches and 27 missing pairs. The host model catches the contradiction in [368](https://github.com/okhsunrog/vpnhide/issues/368).
- [x] Compare `getActiveNetworkInfo()` and the modern active network in [DefaultNetwork](docs/diagnostics.md#android-network-observations). Reproduced the contradiction in [368](https://github.com/okhsunrog/vpnhide/issues/368) with a controlled VPN response on Pixel 7 Pro. The reporting device's original response remains unknown.
- [x] [Self-test settings](docs/diagnostics.md#read-models-and-captures) now track VPN Hide's own role and the optional interface path checks. Ordinary edits to other apps and logging preserve measurements when delivery succeeds.
- [ ] Retain last complete results, expose specific admission failures and check fixture address conflicts. Test Android restriction, controls missing, real leaks, late timeout and ordinary user edits on every consumer.

## Backend policy implementation boundary

[0007](docs/rfcs/0007-native-lifecycle.md) governs new changes. Existing journal
and manager safeguards remain necessary until their replacements are verified.
Reproduced `ManagerOutcomeUnknown` followed by `Busy` on the test Pixel.
Verified recovery after a reboot with both runtime destinations absent.
KernelSU Next 3.4.2 rejected an anonymous ZIP during path resolution. The
[private ZIP handoff](docs/core-maintenance.md#manager-readable-zygisk-zip)
passed managed installation, paired updates including a lost client reply,
and withdrawal on Android ARM64 QEMU. [Manual Core upgrades after
withdrawal](docs/archive/2026-12-28-zygisk-runtime.md#returning-to-auto)
remain blocked by the inert manager entry in that design. Verify recovery
separately from loader readiness on each manager. On [Magisk 31.1 ARM64](docs/archive/2026-12-28-zygisk-runtime.md#magisk-311-on-arm64)
the initial staged files matched but the metadata directory permissions
caused a readback failure.

## Open experiments

- [APatch 11307](docs/archive/2026-12-29-android-qualification.md#android-arm64-qemu) ran Zygisk Next, switched directly to KPM and retained it in Auto after an update. Verify APatch on hardware and test other manager/provider pairings separately.
- **TODO · deferred ARM32 device experiment.** On the test Pixel 7 Pro, later check whether root can enable a 32-bit Zygote and, if feasible, verify Zygisk in a genuine 32-bit process. Android slot only. Leave the NixOS slot untouched. Record this separately from QEMU TCG. The phone experiment and the [secondary launcher proposal](https://github.com/okhsunrog/vpnhide/tree/research/secondary32-abi) do not block 2.0.
- Magisk 31.1 in Android ARM64 QEMU activated kmod in both install orders before one reboot. A later APK installation also worked after a ZIP-only boot in the original Core process. Cold Android worker timeouts under TCG remain a separate self-test issue.
- The publication trial reused signed APK or Core files unchanged in local workflow replay with test keys. Hosted release jobs, public downloads and notifications from a published pair remain unverified.
- Automatic matching of new apps is designed in [0006](docs/rfcs/0006-core-state.md#package-changes-and-drafts). Delivery of the UI depends on schedule.

## Final build and acceptance gates

1. Run the existing host, Android, FFI, lint, protocol differential and kernel suites for affected components. Include the supported KMI/KPM matrix and real manager/provider checks. Keep ABI-specific results separate.
2. Check Save, disconnect, reboot, interrupted maintenance, cold startup, competing root snapshots and explicit Retry. Test offline, Wi-Fi, VPN on/off, APK excluded, profiles and target changes. Check for false success and false alarms. Verify the app, agent and export agree.
3. Exercise released legacy upgrades and incompatible APK/Core recovery, including subsequent 2.x releases. Verify each supported manual update path can recover without a working privileged APK client.
4. Rebuild and validate final artifacts, signatures, manifests, ELF/16 KiB alignment and public allowlist. Historical [bundle](docs/archive/2026-11-03-clean-bundle-21cd31ee.md) and [KPM](docs/archive/2026-11-03-kpm-ifconf-qualification.md) results apply only to their pinned inputs. A debug build cannot certify release signing.
5. Collect RC feedback before the stable release. Do not publish, bump versions, change providers or flash devices based on historical approval notes.

## Retained backlog — no automatic implementation approval

Keep [16 KiB kmod variants](docs/archive/2026-12-28-gki-ddk.md#final-package-and-separate-16-kib-experiment)
outside 2.0. Revisit demand using voluntarily shared reports. Keep existing
16 KiB ELF alignment for the APK, Core and Zygisk.

After 2.0 or separate decision: per-app troubleshooting (possible 2.1),
whitelist mode, consent-based analytics, online support, embedded ZIP bootstrap,
automated Core installation, cross-RPC live updates, operational notifications,
external KernelPatch provisioning and Zygisk statistics. Earlier research on
routing, ABI gaps, prefixes, capture and other limitations remains in the
[November backlog](docs/archive/2026-11-02-ROADMAP.md) and the
[pre-review status and evidence](docs/archive/2026-12-15-ROADMAP.md).
