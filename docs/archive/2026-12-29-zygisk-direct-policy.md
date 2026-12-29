# Zygisk direct policy on Android 17

**Experiment, 29 December 2026.** Historical observations for
[the direct policy proposal](../rfcs/0007-native-lifecycle.md#direct-zygisk-policy-experiment).
The release decision is open. The package still uses layout B, with a
conditional `zygisk/` directory in Core. No companion reply is required.

The control was `4cc52541` (same product code as `cc923da5`, RPC 53).
`d57c4de7` fixes reinstall independently. `c7c10db6` removes the handshake,
`303791ec` updates the policy readback at Save, `b5266ff2` adds restoration
coverage and `95e0048c` refreshes UIDs. The four direct builds share RPC 54
and journal 23. On both phones the old and new clients reported version
skew in both directions. Comparisons used ARM64 app processes, Vector
2.2 and enforcing SELinux.

## Pixel 7 Pro

Paths were enabled. Repeats used distinct diagnostic sessions. The provider
comparisons used airplane mode with Wi-Fi off. On NeoZygisk the last build
also passed twice with Wi-Fi connected and twice upon returning to airplane
mode. These tests did not require an external VPN.

| Root and provider | Trial | Outcome |
|---|---|---|
| KernelSU Next 3.4.2, NeoZygisk 2.4 | Update while using Zygisk, then remove Core, reboot and install again | The manager removed Core. Settings and journal stayed byte-identical. Reinstall kept the explicit choice and issued a fresh grant. Three runs passed 22/22. |
| Magisk 31.1, internal Zygisk, NeoZygisk disabled | Switch KPM to Zygisk | Five runs passed 22/22, then two more after a worker crash. The previous handshake gave 9/22 on this phone. |
| Same Magisk setup | Update both libraries and the APK, then test separate removal and reinstall | The old worker and policy remained in use during staging. Three 22/22 runs after update and three more after reinstall. |
| KernelSU Next, Zygisk Next 1.5.3 (880) | Keep Zygisk, then switch to Auto and back | Five runs passed 22/22, Auto selected kmod, then three more passed 22/22 after reentry. |
| KernelSU Next, ReZygisk 1.0.0 (515) | Keep Zygisk | Five runs reported 14/22 with the same eight Native leaks. |
| KernelSU Next, [ReZygisk build 562](https://github.com/PerformanC/ReZygisk/actions/runs/48936198513) | Keep Zygisk on the same system | Five runs passed 22/22, then three more after switching to kmod and back. |

For the two ReZygisk tests the APK, Core executable, both library hashes
and canonical settings matched. See the earlier [provider investigation](2026-12-29-android-qualification.md#provider-differences).
The self-test caught the leaks in 515. The dashboard still called Zygisk
active and omitted the previous provider hint. A matching installation and
policy do not establish that the provider runs app callbacks. A leak alone
cannot identify the faulty component.

With global Zygisk off, Magisk skipped both Core and Vector when Zygisk
was selected. The APK reported offline and no current result. Re-enabling
the provider and rebooting recovered 22/22. On KPM, Core ran without a
provider and the eight framework checks remained unverified. On KernelSU
Next without a provider, the Zygisk policy was published but the test
reported eight leaks and eight unverified framework checks.

## Worker heartbeat and layer results

Follow-up on the same Pixel 7 Pro, Android 17, KernelSU Next 3.4.2 and
Vector 2.2, with interface paths enabled. Each series includes the automatic
run after boot before opening the APK and four retries through Agent Bridge.
The APK, running Core, two Zygisk libraries and saved configuration had
matching hashes across the two provider trials within each series.
See [the interpretation of the report](../diagnostics.md#dashboard).

| Pair and network | ReZygisk 515 | ReZygisk 562 |
|---|---|---|
| `caaafd31`, Wi-Fi connected | Five 14/22 runs, missing worker report | Five 22/22 runs, installed groups matched requested groups |
| `82284a3f`, airplane mode with Wi-Fi off | Five 14/22 runs, same eight Native leaks and one provider hint | Five 22/22 runs, matching hook masks and no provider hint |

On 515 the same eight Native rows leaked in each run. Java and Ports
passed. Dashboard marked the Zygisk tile and linked to the provider help
article. Seeding an apparently successful heartbeat from the previous PID
did not clear the issue. On 562 no provider issue was shown. The worker
reported matching masks of `0x0dfc0000`. Blocking just the cache write on
562 preserved 22/22 with a missing report. Both providers' exported
`state.json` matched the bridge's rows, layer verdicts and hook report.

Additional trials found two incomplete results. One run on 562 after
restoring cache access had 20/22 with `ProbeUnavailable` on directory
enumeration and path lookups despite a successful heartbeat. The exact
failed control was not retained. Fifteen subsequent runs passed, as did
three more pairs of blocked and restored writes, twenty consecutive
repeats and the same seven-run sequence after reboot. Once, while switching
to airplane mode, Core could not confirm route cleanup and left three
route checks unverified. The next request rechecked cleanup and passed
without a restart. Ten offline repeats and three further network cycles
passed. Neither incident established a leak or triggered a provider warning.

The RPC54 worker report and run have optional additions. A host check
round-tripped both shapes through `95e0048c` and the experiment. On the
phone the new APK worked with the older RPC54 Core on KPM and NeoZygisk.
The older RPC54 APK also read a new result and submitted a fresh run on
562. Absent telemetry stayed absent. RPC53 and RPC54 rejected each other
as expected. The debug JSON schema advanced to 24.
The export sheet previously called checks incomplete whenever the basic
report required no extra files. The second build corrects that wording
and preserves attachment selection.

## Concurrent fixture cleanup

Follow-up on Pixel 7 Pro, Android 17 with KernelSU Next, Vector and
ReZygisk 562. We reproduced both earlier scores with the same affected
checks. The original two runs lack per-read traces. The sequence below
was observed in fresh runs.

Core can start another process to read hook counters while the self-test
owns several nonpersistent TUNs. The forked child temporarily holds those
descriptors until exec. Closing the parent's descriptor can then return
while the interface still exists. Two examples from a temporary trace
of Core's existing observations illustrate the timing.

- **20/22.** In session 115 the twin was visible in all 18 path lookups
  and six directory listings at cleanup. A later read found it in none
  of them. The worker's Android access restrictions could not be confirmed
  against inconsistent root controls. Both affected rows reported
  `ProbeUnavailable`.
- **19/22.** In session 94 the first route dump still contained the owned
  test routes. The next dump was clean. Policy rule removal had succeeded,
  but the shared interface cleanup condition left both route checks and
  the rule check unverified.

For the before/after comparison we ran 50 fresh tests per build while a
second RPC client read hook counters, waiting 28 ms after each reply.
This is accelerated contention. These proportions do not estimate how
often an ordinary user would encounter the race.

| Local test build | 22/22 | 20/22 | 19/22 | Other incomplete |
|---|---:|---:|---:|---:|
| Before synchronization | 30 | 5 | 10 | 5 |
| With synchronization | 50 | 0 | 0 | 0 |

An earlier 72-run series without the counter load passed even with eight
network cycles. After the change 24 more runs passed with concurrent root
snapshots and five Wi-Fi and airplane-mode cycles. In a separate fixture
test on the phone, 125 iterations overlapped 1,360 child launches without
a late path or route. Linux ARM64 QEMU on 6.1 passed raw, protected and
twin modes. A deliberately duplicated descriptor still prevented cleanup
confirmation. No sleep, extra attempt or weakened check was added.

The comparison used temporary diagnostic builds of the parent and
the fix, with the same read tracing. A separate 50-run series on
`da9fca68` without instrumentation also returned 22/22 each time. It
included at least 1,200 counter reads. For reproduction, issue one
explicit self-test at a time and collect `HookCounters` over a second
connection without clearing logs. Count new sessions only. On a failed
cleanup, inspect the individual row reasons and confirm that any subsequent
request rechecks the held resources before admission.

After switching to KPM and restoring Auto on NeoZygisk, all twelve
counter-load runs returned 22/22. Core marked the last result stale and
automatically replaced it with a current 22/22. The reason for that
invalidation was not isolated in that run. No incomplete cleanup was reported.
The [follow-up](#kpm-freshness-under-counter-load) reproduced the stale result.

## KPM freshness under counter load

Pixel 7 Pro with the same KPM selected in Auto, NeoZygisk 2.4, Vector 2.2
and KernelSU Next 3.4.2. We traced the existing state subscription while
a second client read counters. The original observation had no transition
trace. With the same code from `da9fca68` we saw both directions of the race.

At 101.29 seconds after boot a local counter reader held the KPM gate.
The runtime observer received `WouldBlock` before reaching the module.
It published `KpmUnavailable`, which invalidated run 14 while the checks
were still running. All 22 passed. At 161.43 seconds the same live KPM
status replaced the unavailable observation, invalidating run 34. After
the load stopped, run 49 changed from current to stale with 22/22 already
published. The policy, plan, platform and Core epoch did not change.

[`observe_managed`](../../crates/activator/src/kpm.rs) in `926c5810` now
uses the same bounded wait for local work as activation. It then checks
the real owner and status. Fingerprint comparison and the external lock
remain unchanged.

| Pixel 7 Pro workload | Before | After |
| --- | --- | --- |
| 36 explicit runs under counter load | All 22/22, four marked stale during or after the run | All 22/22, none stale |
| Only counters, 95 seconds then 43 seconds idle | 601 reads, two automatic reruns | 610 reads, no rerun |
| Root snapshots without packages, 96 seconds then 37 seconds idle | 355 reads, two automatic reruns | 357 reads, no rerun |

With Wi-Fi connected and no user VPN, the APK also refreshed Statistics
and the Dashboard 61 times each using the agent bridge. All 61 pairs
reported the same session 37, all 22 checks passed and both backend cards
reported available data. The subscription confirmed that no other session
ran between refreshes.

As a negative control, a separate process held the external file lock
for 33 seconds. Both builds reported `KpmUnavailable` with OS error 11
and marked the earlier result stale. The checks could still pass while
control was unavailable. Once the lock was released, Core observed the
live owner again and automatically published a fresh 22/22 with
`SetupReady`. No settings were changed.

## Provider advice after the cleanup fix

On `da9fca68` we changed only the ReZygisk build between two series.
The APK, Core binary, installed libraries and canonical settings had the
same hashes. Each series used the first run before opening the APK and
four more sessions requested via Agent Bridge.

- Build 515 on Android 17 returned 14/22 five times. All Java checks
  passed, eight Native checks leaked and the app-process heartbeat was
  missing. Dashboard and the exported state identified
  `rezygisk_515_android17`. Selection and startup remained available.
- Build 562 returned 22/22 five times and reported installed hooks.
  No version warning was issued. Both installations identify themselves as
  v1.0.0. The root manager exposes their distinct `versionCode` values.
- After staging 562 over 515, a fresh root snapshot stopped identifying
  the pending installation as an actionable 515 issue. The retained leak
  still appeared with generic app-process guidance until reboot. The first
  run after reboot returned 22/22 and the hint cleared.

## Observation and timing

A temporary development module matched the loaded ELF program headers in
two test applications before and after specialization. Each sample had to
match the new PID recorded by that app. Vector was an independent positive
control. With Zygisk selected on NeoZygisk, VPN Hide was present early in
both apps and remained only in the targeted app. Swapping their rules
reversed the result on the next starts. A pending exit retained the old
behavior through a Core worker restart. After reboot the observer saw Vector
and no VPN Hide library in 18 starts on kmod and 18 on KPM. On Pixel 8 Pro
with Builtin, it saw the same in 30 starts across a worker restart. Builtin
also passed 22/22 with a new worker running from the staged KernelSU update.

Timing runs used the Pixel 7 Pro with NeoZygisk and no observer module.
Two minimal apps with identical code apart from their package names ran
in balanced order. Each series below had four warm-up pairs followed by
84 measured pairs with distinct PIDs and Android reporting cold starts.
The interval starts at Android's process request and ends at first
execution of the Activity class. Times are milliseconds. The last column
is the median of pairwise differences.

| Build and backend | Median battery °C | Selected | Other | Difference |
|---|---:|---:|---:|---:|
| 1.3.1 Zygisk | 34.4 | 126.2 | 122.2 | +4.8 |
| Earlier 2.0 Zygisk | 34.7 | 144.1 | 119.7 | +18.5 |
| Direct Zygisk | 34.3 | 124.1 | 117.6 | +7.8 |
| Direct Core using KPM | 34.3 | 117.7 | 118.6 | +0.5 |

The measurements describe these apps and boots. They do not isolate
every provider cost or predict a device's time to first frame. The
earlier implementation also skipped its companion call for ordinary
non-target apps. Both versions read the local policy during specialization.

A second comparison switched the same app's Native role between on and
off. The other app remained unselected. Each build ran eight blocks of
16 measured pairs, four with the role enabled and four without, with
balanced order. Subtracting the median app-to-control gap with the role
off from the gap with it on gave 23.4 ms on `4cc52541` and 7.3 ms on
`b5266ff2`. In all four comparisons of adjacent on/off blocks, the
increment was smaller on the direct build. The APK builds differed,
but the two timed apps were the same throughout.

With the first direct build two Saves left setup pending for another
29 seconds after the write. Six consecutive Saves on `303791ec` returned
a matching readback with the result, without a new diagnostic session.

## Reinstalling a selected app

In `b5266ff2` the self-test still passed 22/22 after the test app was
reinstalled with a new UID. The published policy retained the old UID
for over 70 seconds. Three new processes lost the module after specialization.
Manual Repair updated the policy and the next three retained the module.

On `95e0048c` the same package kept its saved role. The existing observer
removed the old UID and published the new UID in the same Core epoch and
configuration revision. Two observations of the replacement took 8.5 and
21.3 seconds from installation, including the sampling interval. Each time
the next three processes retained the module, while the control app did
not. An update keeping the UID preserved the generation. Enabling and
disabling the role left the running app's PID unchanged. The next cold
start picked up the new setting. The [self-test](../diagnostics.md) and
delivery to a specific package answer different questions.

## Android ARM64 QEMU

Two disposable Cuttlefish guests ran Android 17 on 6.12.74 with TCG.
Each used an isolated userdebug image. The APatch guest used the manager's
[userspace layout](https://github.com/bmax121/APatch/blob/6ccd02f566602172f3debed21c971fecfda63b8c/app/src/main/java/me/bmax/apatch/APatchApp.kt#L125-L161).
These trials exercised the managers' module commands. They do not cover
the installation screens.

- Magisk 31.1 with its internal Zygisk passed four consecutive 22/22 runs
  on the first build, four after update and three after removal and reinstall.
- APatch 11307 with Zygisk Next 880 initially reported an unavailable KPM
  inventory. Configuring the test guest's SuperKey through Core allowed
  Auto to select kmod. Zygisk then passed four consecutive 22/22 runs
  and three more after removal and reinstall. Direct exit to KPM passed
  three times. Auto retained KPM across reboot. Returning to Zygisk
  required no ZIP. With the APK still on `b5266ff2`, updating only Core
  to `95e0048c` preserved the selection. Uninstalling and reinstalling the
  test app in this guest replaced its UID in the policy without another
  Save. Three more runs passed 22/22.
- In each guest the old selection and test rule survived removal. The
  installer staged both libraries without an activation file. Core issued
  a fresh grant on the new boot.

Those series describe settled systems. Immediately after boot, timeouts
starting the worker or waiting for framework results could exhaust all
three attempts. On APatch one early run lacked the framework control.
The reported results remained incomplete. No deadline changed for TCG.

On the Magisk guest the Android runtime also failed to verify two APKs,
including an unrelated tiny test app. The linker logged an SELinux denial
opening Vector's `liboat_hook_memfd`. Removing Core alone left both failures.
With Vector disabled, both verifications succeeded. The test app verified
on Pixel 7 Pro with Vector on both Magisk and KernelSU Next. This guest
observation does not establish the cause of every timeout.

## Linux QEMU

The full kernel suite passed 43 checks on 6.1.166, plus the two checks
in twin mode, with the matching test kernel and kmod pair. The KPMs from
the `b5266ff2` and `95e0048c` ZIPs each passed 40 vectors in twin mode on 6.1.176,
6.6.139, 6.12.74 and 6.12.89. The stand used the existing GKI guest
bootstrap for device nodes and a dummy link on images without devtmpfs
or a default network device. The ordinary Alpine bootstrap failed before
the first vector on 6.12.74. These checks exercise the kernel backends
and the Core fixture oracle. Zygisk requires Android.
