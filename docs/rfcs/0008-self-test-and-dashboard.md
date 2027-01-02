# 0008 · What the device self-test means

**Decision · 15 December 2026.** This governs the user-facing result and its
lifetime. It carries forward the November 26 and 28 controls in
[0002](0002-autonomous-diagnostics.md#уточнение-от-26-ноября-2026).
See [current evaluation](../diagnostics.md) for what the code can do today.

**16 December 2026.** The maintainer approved retiring Native RAW after
qualifying KPM against both visible and filtered fixtures. Kernel backends
now use the TUN twin. The framework Raw phase remains independent.

## Scope

The self-test asks whether supported observations hide a controlled local VPN
signal on this device while a comparable ordinary object remains visible.
“VPN скрыт” describes that observation. No attribution to a specific component
is required for the user result. Do not promise invisibility to every app,
preservation of the traffic path, a clean exit IP or acceptance by a server.

Core owns the run independently of the UI. No external VPN, VPN routing of
the APK, network access to a service, or real user target is a prerequisite.
This includes [game accelerators with fixed app lists](https://github.com/okhsunrog/vpnhide/blob/v1.3.1/docs/help/zh/game-accelerators.md#L18-L23).
No extra check of every user's UID/mask after each Save. Use ordinary delivery
results. Per-application setup/routing analysis is deferred beyond 2.0.

## Per-check decisions

- Derive applicability from the supported family, platform and effective
  features before measuring. A missing expected hook cannot shrink the plan.
  Keep Ports and package visibility eligible even with empty target lists.
  The two optional filesystem groups follow the feature. Omit whole checks
  excluded as `FeatureDisabled` from the UI. Other outside-scope readers
  and inapplicable platform cases stay visible and do not inflate successes.
- An observed leak on a covered path survives later timeouts, teardown problems
  and missing unrelated samples. Preserve the affected check and its reason.
- A qualified observation that the OS restricts an ordinary app's access to a
  relevant surface can count as hidden there. Retain the reason in details.
  A generic error, a missing app permission, no stimulus, or an unexpected
  denial in the Core collector does not establish that fact. Do not call every
  access error SELinux. No duplicate Android native pass solely for attribution.
- Keep missing evidence distinct from a leak. An absent callback alone cannot
  prove success. Do not turn timeouts or failed setup into green rows.
- Compute the summary from typed row outcomes. Use the same publication for
  Dashboard, details, bridge and export. The source and scope of an older
  measurement cannot be reassigned to the latest selected backend.

## Dashboard

Layer readiness, policy delivery and the test verdict are separate. A
Java-only run can finish successfully. **Both Java and Native are required
for the full green Dashboard.** An unavailable requested feature or failed
delivery must be visible even when the self-test itself passed.

| Situation | What the user should learn |
|---|---|
| Mandatory layers ready and current applicable self-test passes | VPN hidden within measured scope. Show configured apps separately. |
| No user-selected apps | Explain that setup is ready for selection. Never count VPN Hide itself as user coverage. |
| OS prevents the relevant observation | Keep the technical cause in details without an unnecessary fix prompt. |
| Partial hook mask | Keep useful coverage. Show structural information in details. Escalate a measured impact or an explicitly requested feature Core knows it cannot provide. |
| Required result unavailable | Explain what is being checked or could not be established. Do not claim a leak or complete success. |
| Missing prerequisite or restart | Identify the affected component and one useful action. Distinguish restarting an app from rebooting the phone. |
| Known leak or unavailable mandatory layer | No overall success. Explain the scope and preserve other functioning components. |

Exact colors, copy, treatment of an empty target list and grace periods remain
UI decisions. [1.3.1 layer ranking](https://github.com/okhsunrog/vpnhide/blob/v1.3.1/lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/HeroVisual.kt#L235-L264),
[missing-hook impact](https://github.com/okhsunrog/vpnhide/blob/v1.3.1/lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/DashboardIssues.kt#L592-L617)
and [measurement summary](https://github.com/okhsunrog/vpnhide/blob/v1.3.1/lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/diagnostics/MeasurementData.kt#L107-L140)
are the reference.

**Interim Dashboard, 28 December 2026.** Keep the 1.3.1 shield and summary
vocabulary. Present Checks, Java and Core together. Keep the active Native
implementation inside Core and app selection in Hiding. A passing test with
no user targets shows readiness for setup. Keep the UI provisional until the
maintainer reviews the release design.

**2 January 2027 · Versions on the Dashboard.** Keep component versions
visible in screenshots, as on the [1.3.1 component cards](https://github.com/okhsunrog/vpnhide/blob/v1.3.1/lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/DashboardScreen.kt#L976-L1024).
Show the installed APK version and the running Core version under the layer
tiles. Omit the Core label until the connected process reports its build.
The installed ZIP may be a different version and stays in Core details.

**2 January 2027 · Check explanations.** Restore the distinction between
counted and excluded rows and the [tap for details](https://github.com/okhsunrog/vpnhide/blob/v1.3.1/lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/diagnostics/DiagnosticsScreen.kt#L986-L1044)
behavior of 1.3.1. The maintainer chose to omit checks for optional features
that are off, including both filesystem rows in a standard 20-check plan.
Keep missing components, platform limits, partial reader coverage and any
pending reboot visible. An enabled feature that failed must still be shown.
Distinguish confirmed protection by Android from an inconclusive denial.
Explain what was tested, whether action is needed and link to the relevant
offline article. Preserve the verdict and the original evidence in exports.

**2 January 2027 · KPM binding warning.** The 1.3.1
[warning](https://github.com/okhsunrog/vpnhide/blob/v1.3.1/lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/DashboardIssues.kt#L592-L605)
distinguished missing hooks from observed leaks. Omit the partial-hook
warning in the Core and self-test cards when KPM lacks only the interface
binding hook and the current, finished test confirms Android denied binding.
Keep the hook mask, setup status and check outcome available for support.
Kernel version alone cannot resolve this warning.

**31 December 2026 · Pending path hooks.** Use the existing reboot warning
on the Dashboard while kmod or KPM waits to enable path hiding, including
when the only measured leaks are the optional sysfs and filesystem checks.
Use the same reboot guidance in diagnostic details and keep the original
outcomes and counts. A different leak, an installation
failure or a leak after activation cannot be explained by that pending change.

**Direct policy, 29 December 2026.** The maintainer approved merging
the [1.3.1 layer verdicts](https://github.com/okhsunrog/vpnhide/blob/v1.3.1/lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/diagnostics/LayerStatus.kt)
with current Core measurements and a process-specific Zygisk heartbeat.
Compute each layer's result with the existing check reducer. Keep Ports
independent. An optional worker report helps explain a Native leak. It must
never gate normal app startup or substitute for a measured result. See the
[read model](../diagnostics.md#dashboard). When the worker lacks a report, the Native layer
leaks and Java passes, distinguish app loading from system hooks. Name
Android 17 with ReZygisk 515 only on the verified combination. No denylist,
inferred version range or automatic backend change.

**Restoring 1.3.1 coverage, 28 December 2026.** Keep the first three
synchronous network results independent. Restore NOT_VPN, LinkProperties
routes and per-network callback consistency within the existing rows.
Compare the [1.3.1 checks](https://github.com/okhsunrog/vpnhide/blob/v1.3.1/lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/diagnostics/JavaChecks.kt#L280-L306)
and [callback comparison](https://github.com/okhsunrog/vpnhide/blob/v1.3.1/lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/diagnostics/JavaChecks.kt#L518-L542).
Use Core's controlled pair. Avoid a scan of real network IDs. An inconsistent
callback without a direct test VPN signal is unverified with a specific reason.
The by-type network handle and the class of transport information are also
observable independently of transport flags. Include them in the existing
network list and capabilities checks. Compare the [1.3.1 handle check](https://github.com/okhsunrog/vpnhide/pull/144)
and the [earliest transport check](https://github.com/okhsunrog/vpnhide/commit/7658092c).
Missing test data cannot count as hidden.

**Active network consistency, 31 December 2026.** Include
`getActiveNetworkInfo()` in the existing default-network check using the same
controlled pair. Preserve the inactive VPN type entry for
[type queries and enumeration](https://github.com/okhsunrog/vpnhide/pull/337).
An active reply identifying a VPN contradicts the visible Wi-Fi even when
that VPN entry is disconnected. Keep other mismatches distinct from exposure.

## Triggers and controls

Run after relevant startup readiness, effective component/feature changes,
changes to the self-target or explicit Retry. No daily full run, 24-hour
expiry, automatic run on screen open, or dependency on Wi-Fi, airplane mode,
user VPN or split routing. Ordinary changes to other apps and logging do not
invalidate the suite. A real failure to apply remains visible independently.
Show the time and context of the last result. Never present stale evidence as
current. Keep the last complete report separate from a running or failed attempt.
Retry only transient faults with bounds and confirmed cleanup. Investigate
repeated timeouts before increasing limits, including on slow devices.

Retain the root control and comparable TUN twin for kernel self-tests, with
one dedicated Core child under the diagnostic app UID and no capabilities.
Check non-target visibility in QEMU. Android workers cover framework, Ports
and Zygisk's in-process checks. Keep synthetic framework phases. Retire
native RAW callers and wire together only after the replacement is qualified,
including deliberate failure cases. No new native RAW requirement for Zygisk
or stock KPM. Keep selective per-row retries and universal process tracking
outside this scope.

Use the [coverage work list](../../ROADMAP.md#diagnostic-self-test-simplification)
to compare released behavior with 2.0. Test actual failure reporting as well
as all-green runs.
