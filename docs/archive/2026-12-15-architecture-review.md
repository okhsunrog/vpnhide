# VPN Hide · architecture review, 15 December 2026

> Historical observations at [aafda94c](https://github.com/okhsunrog/vpnhide/tree/aafda94c55e1b0498bf3bf8908c6ed72c8aab518)
> compared with [v1.3.1](https://github.com/okhsunrog/vpnhide/tree/v1.3.1).
> Consult the [decision index](../rfcs/README.md) and [work index](../../ROADMAP.md)
> for current policy. Reproduce before claiming a device fix.

## Why ordinary Save and recovery were reconsidered

The released [helper](https://github.com/okhsunrog/vpnhide/blob/v1.3.1/crates/app-helper/src/root_transport/state.rs#L10-L36)
bounded the last command's lifetime record to 4096 bytes. Kotlin coordinated
the rest. In the 2.0 baseline the private journal contains whole candidates.
Allocation, intent, persistence confirmation, settlement and metadata pruning
can each serialize and sync the document during a single Persist-only edit.

An isolated host experiment used the real Core writer, synthetic Java-only
packages, disabled Native and Ports, and toggled `AutoHideName` repeatedly.
With 64 settled receipts, the following process write counts were observed
for the median-duration edit in a five-edit run.

| Packages | Canonical file, bytes | Journal after 69 edits, bytes | Bytes submitted to writes per edit |
|---:|---:|---:|---:|
| 10 | 1,544 | 298,342 | 1,502,578 |
| 100 | 12,884 | 2,343,142 | 11,801,858 |
| 500 | 63,284 | 11,431,142 | 57,576,203 |

These are `/proc/self/io` `wchar` deltas, not storage wear or Android timings.
Run the same workload on the replacement with small and long-lived settings.
Preserve tests for lost responses and failures around rename even if the
receipt API disappears.

## Failure paths to reproduce

- **Interrupted Zygisk setup.** A Pixel 7 Pro kmod setup passed the normal
  combined 22 checks with optional paths. On the same test installation a
  manager directory mode check refused staging. After a temporary lab change
  a later manager invocation produced `ManagerOutcomeUnknown`. The original
  mode was restored. On the next boot `PrepareSelfTargets` returned `Busy` and
  normal Native startup did not complete. This is a prior device observation,
  without a retained manager error proving the underlying cause. Do not prescribe
  changes to manager directory permissions.
- **Recovery mismatch.** An isolated host fixture using the repository's manager
  double reported no refusal for Repair and FullReset with retained
  `ManagerOutcomeUnknown` or `ReadbackUnknown`. Both commands actually returned
  `Busy`. Compare [refusal](../../crates/core-rpc/src/recovery.rs),
  [writer](../../crates/core-daemon/src/server.rs) and [boot](../../crates/core-daemon/src/boot.rs).
  A separate synthetic previous Ports receipt appeared as confirmed on a new
  worker before any new apply. Do not infer this boot's state from that history.
- **Unrelated Save.** The [released impact model](https://github.com/okhsunrog/vpnhide/blob/v1.3.1/lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/diagnostics/DiagnosticImpactData.kt#L8-L31)
  excluded unrelated edits. The [current digest](../../crates/core-daemon/src/autonomous/coordinator.rs)
  still includes most settings. Tests explicitly expect it to change when
  adding an unrelated observer. Revisit that expectation along with the owner.
- **Missing manual package.** In [HiddenAppsData](../../lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/settings/HiddenAppsData.kt)
  a missing draft row falls back to the saved row. Check unchecking an
  unavailable manual package, counts, Save, Cancel and reopening. The source
  explains a possible stale checkbox. It does not establish a failed disk write.

## Zygisk review · source findings, not new phone tests

| Scenario | Relevant baseline behavior |
|---|---|
| Leave an active Zygisk installation | [Native view](../../crates/core-daemon/src/native_status.rs) clears options while Zygisk is selected. [Settings](../../lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/settings/BackendChoiceSettings.kt) disables an empty list. A special upgrade offer does not cover ordinary withdrawal. [Choice admission](../../crates/core-daemon/src/server/backend_choice.rs) also requires an eligible next candidate. |
| Update after APK/Core RPC skew | [Installer](../../crates/core-daemon/src/maintenance/zygisk_projection/install.rs) can refuse a manual replacement when managed runtime state exists. [APK update UI](../../lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/maintenance/CoreMaintenanceCard.kt) requires a current connection. Exercise the combination. |
| Migrate Zygisk plus Ports from 1.3.1 | [Inventory](../../crates/core-daemon/src/maintenance/legacy_modules.rs) includes both. [Adoption](../../crates/core-daemon/src/maintenance/zygisk_projection/legacy.rs) accepts only old Zygisk paths. The ordinary replacement also guards legacy retirement. An isolated Zygisk fixture is insufficient. |
| Switch repeatedly | [Reentry history](../../crates/core-daemon/src/maintenance/zygisk_projection/history.rs) rejects another cycle with 16 prior entries. [Update history](../../crates/core-daemon/src/maintenance/zygisk_projection/update.rs) is limited to 32. Check repeated successful transitions and storage bounds. |
| Boot a mixed-ABI phone | [Availability](../../crates/core-daemon/src/zygisk_loader.rs) may require both ABI observations. The normal worker runs only one ABI. Test eligibility independently from reported coverage. |
| Report readiness | [Setup](../../crates/core-daemon/src/native_status.rs) returns `AwaitingProcessEvidence` for delivered Zygisk. Check whether ordinary success is reachable in the UI. A process observation cannot certify all running targets. |
| Validate a real self-test | [Assessment](../../crates/diagnostic-model/src/assessment.rs) still requires a positive native control. A synthetic RAW receipt tests classification only. Verify a real normal run and deliberate negative cases. |
| A kernel with Builtin replaces a previous setup | Check [bootstrap](../../crates/core-daemon/src/server/projection_boot/bootstrap.rs) and boot ordering. Preserve explicit preference without allowing concurrent conflicting components. |

No private correspondence, device serials, APK secrets or raw device captures
belong in this record.
