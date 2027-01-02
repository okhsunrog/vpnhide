# Autonomous diagnostics

**Implementation reference** for [diagnostic contract 17](../crates/diagnostic-model/src/run.rs).
The [Core publication](core-architecture.md#current-delivery-and-remaining-dependencies)
supplies current Native and Ports states independently of retained commands.
The [product decision](rfcs/0008-self-test-and-dashboard.md) also describes changes
still to make. See [remaining work](../ROADMAP.md#diagnostic-self-test-simplification).
The [December engineering snapshot](archive/2026-12-15-diagnostics.md) retains
earlier fixture details, measurements, limitations and section anchors.

## Evidence and ownership

[Core](../crates/core-daemon/src/autonomous/coordinator.rs) owns admission,
fixtures, worker identity, deadlines, evaluation, cleanup, retries and publication.
When Core boots before the APK, Android can create its data directory
before the diagnostic service is registered. The monitor waits for the
directory. When Native resolves packages, the UID for VPN Hide in Android
user 0 must match the directory owner before the test can start. The
coordinator reuses the inventory from the normal policy pass. Waiting
consumes no attempt. A changed worker UID invalidates the previous
measurement, while an unrelated package change does not. Delivery and
worker failures remain visible.

The app renders a retained assessment and can explicitly request Retry. Opening
a screen, a state read, Agent Bridge inspection or an export does not start a
suite. A real VPN, external connectivity and the APK's split-tunnel membership
are not prerequisites. Network facts in a debug capture have a different purpose.

The existing monitor defers the first automatic measurement until Android
reports `sys.boot_completed=1`. Manual requests during startup return Busy.
[Android publishes DeviceIdleController](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android16-release/apex/jobscheduler/service/java/com/android/server/DeviceIdleController.java#2695)
before connecting it to ActivityManager and BatteryStats. Waiting only for the
Binder service can therefore leave an incomplete temporary exemption when
[the first battery event fails](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android16-release/apex/jobscheduler/service/java/com/android/server/DeviceIdleController.java#3293).
The [launcher](../crates/core-daemon/src/autonomous/android_worker.rs)
checks readiness before issuing any command. Only the self-test starts
the Android worker. The temporary exemption request, service
dispatch and worker readiness share the remaining 30-second startup budget.
The temporary exemption itself stays at five seconds. Kernel backend startup
and Zygisk policy delivery need no Android worker. Opening the APK and changing its split-tunnel
membership do not trigger the run.

[Coverage](../crates/diagnostic-model/src/coverage.rs) derives expected readers
from the selected family, framework expectation, SDK and optional filesystem
setting. A typical combined plan has 11 native groups, eight framework groups
and Ports. The optional filesystem setting adds two native groups. Platform
and backend exclusions change the denominator. Unknown evidence cannot shrink
it. Expected evidence, actual hook masks and reported observations are distinct.

[Assessment](../crates/diagnostic-model/src/assessment.rs) produces a typed
outcome per row. `Leaked` takes precedence for covered readers. Missing evidence
is `Unverified` with a reason. `OutsideScope` and `NotApplicable` remain in
the report and are excluded from the verdict. All expected rows must be `Proven` with at least
one expected row. Run phase, freshness and cleanup remain separate. A completed
framework-only subset does not establish full product readiness.

The APK omits only whole checks excluded as `FeatureDisabled` from the
visible list. It groups other exclusions by reason. When all counted checks
pass but Java or Native is missing, the summary retains the count and names
the missing component in a warning. A partly
excluded reader stays on its scored check. Only a
`Proven` row with `android_access_denied` says “Protected by Android”.
An unverified denial still says “Could not verify”. Tap a row for the
observation, result, relevant action and an offline guide link. Both
Dashboard and Settings use the same screen. Opening a row or help does
not request another measurement. The diagnostic export retains the original
typed outcomes, reasons and coverage.

While path hiding awaits activation, a run whose only leaks are the two
folder checks keeps those results and points to the required reboot.
The same condition as on the Dashboard controls the guidance. A different
missing hook or unrelated leak remains visible.

The ioctl address check compares the announced size with the returned
list. When a covered reader exposes a larger size while its list passes,
the APK explains the discrepancy on that row. The report already retains
the separate `ifconf_size` and `ifconf_data` outcomes by reader. The message
does not imply that a VPN address appeared in the list.

## Dashboard

The summary uses the current assessment and matching component information.
While a connected Core has yet to publish its first run (`NoRun`), a ready
setup shows a neutral waiting message. The progress indicator starts when a
run is active. Setup errors and required restarts take priority. Interrupted
checks and stale results still carry no confirmation.
Its Checks row counts verified results out of applicable checks. Open it for
the existing details and explicit Retry. For ready components the Java and Core
tiles show the framework and Native verdicts respectively. Both use the same
row reduction as the overall verdict, restricted to their own checks. Ports
contributes to the overall result only. Component setup, pending restart and
delivery problems remain visible. A complete self-test on a subset does
not override a missing layer, failed delivery or pending setup.
When the kernel reports that path hiding is waiting for a reboot, the heading,
Core tile and tally use warning colors. During activation this can explain
leaks only in `SysInterfaces` and `Filesystem`. Any additional leak retains
its normal priority. Details, reports and the actual counts stay unchanged.
When no user target is selected, successful setup prompts the user to choose
apps in Hiding. VPN Hide's diagnostic target is excluded.

The Android worker includes an optional Zygisk
heartbeat in the existing Native report. The [private cache entry](state.md#filesdir)
belongs to one process. Core retains the observation with the run even if a
later collector fails. It never uses this report for activation, authorization,
coverage or row verdicts. No app waits for Core to accept a heartbeat.

| `run.zygisk` | Interpretation |
|---|---|
| Absent or null | No observation, e.g. kernel backend, old RPC54 worker or worker startup failed. |
| `missing` | Worker submitted measurements without a matching heartbeat. Suggest checking provider compatibility only with a current Native leak. |
| `failed` | Hook installation reported failure. Show the setup error separately from the measurements. |
| `partial` / `installed` | Requested vs installed group masks and the policy generation read at process startup. Technical details alone do not change a passing test. A leak still needs investigation. |

The masks describe hook groups. An absent report alone cannot identify a
broken provider. Neither report describes other running apps.

A current Native leak with a missing worker report and a passing, active
Java layer points to the app process. System hooks can work independently.
The optional root snapshot flag `rezygisk_515_android17` narrows the advice
to the [observed combination](archive/2026-12-29-android-qualification.md#provider-differences)
of SDK 37 and installed ReZygisk versionCode 515. Disabled, removed or
staged modules are ineligible for that hint. Module metadata does not
establish which library ran. No version changes activation or the verdict.

## Implemented scope and remaining implementation

| Path | Current observations and limitations |
|---|---|
| kmod and Builtin | Root establishes the owned fixtures. A [Core child](../crates/core-daemon/src/autonomous/kernel_worker.rs) uses the VPN Hide UID with no Linux capabilities and checks both the VPN fixture and the ordinary twin. It can run in a different SELinux domain from an ordinary app. No duplicate Android native collection. |
| KPM | Core uses the same TUN twin and kernel collector as kmod and Builtin. |
| Zygisk | The Android worker reads the VPN fixture and its ordinary twin on the same admitted collector thread. Direct syscalls stay outside Zygisk's libc coverage. An older worker can still report an exposure without the second reading. |
| Java / Apps | A dedicated Android process observes bounded framework stimuli including network queries, callbacks, PendingIntent and package visibility. Keep Prepared, Raw, Protected and Revoked phases independent of the kernel collector. |
| Ports | Core and the Android worker use controlled local endpoints and temporary rules even without user-selected Ports targets. See [scoped Ports evidence](#scoped-ports-evidence). |

The socket binding check can confirm an Android restriction under
[0008](rfcs/0008-self-test-and-dashboard.md#per-check-decisions). Some versions
of Android's networking module reject the socket option for application UIDs.
Both libc and direct calls in the assigned collector must return `EPERM` from
`setsockopt` for the VPN TUN, its ordinary twin and loopback. Each socket must
read back unbound before and after. Root must still bind to the fixtures and
pass the normal controls, including teardown. The result is `Proven` with
`android_access_denied`. It establishes that the app cannot use this signal.
It does not establish that a backend intercepted the request. An observed
binding leak wins, and a missing readback or a partial denial remains unverified.

If this is the only hook missing from KPM, the Core card omits its warning
while the current, finished test confirms this restriction. Statistics and
exports still report the partial installation. A stale or missing result
cannot dismiss the warning.

In the Zygisk app worker, GETLINK requires two permission denials at send
time. For `/proc/net/dev` and `/proc/net/if_inet6`, both reads must be denied
on both interfaces' samples. For `/proc/net/route` and `/proc/net/ipv6_route`,
the two independent opens through libc and the direct reader form the control.
Only an access denial at open or before reading any bytes qualifies. Core
checks the positive and negative fixture observations, both IP families
where applicable and teardown. The worker pair must match the measured
backend. A successful row explains the Android restriction. It cannot
attribute that restriction to a kernel filter or to SELinux specifically.
Denied reads in a Core child, generic errors and timeouts cannot satisfy this
rule. The older RPC field name `raw` identifies the comparison sample on
the wire. Neither app sample disables filtering.

With path checks enabled, the worker can read some paths while Android
restricts others. Core evaluates each stat, access, directory open and
listing separately. For a restricted lookup both readers must be denied on
the ordinary twin and loopback. The direct lookup of the VPN path must also
be denied. Its libc lookup may already report absence. A listing needs a
permission denial at open in both readers on both samples. Each operation
also needs live root controls and cleanup. A row can combine observed absence
with these restrictions and reports the Android limitation. One positive
exposure through an expected reader still makes that row a leak.

Core never disables native filtering for the diagnostic thread. The
[same evaluator](../crates/diagnostic-model/src/native_twin.rs) checks each
surface against a VPN TUN and a neutral TUN. Routes and rules have their
own ordinary controls. The Android worker reports the interface pair before
framework work. Core retains the report on a later worker failure. The
optional RPC 53 fields default to a single read, which cannot certify
Zygisk coverage. If the pair exceeds the frame budget, keep the primary
observation first. A missing twin cannot erase a leak.

On older kernels both IPv4 and IPv6 rule dumps can omit `FRA_PROTOCOL`.
When all four complete, nonempty views omit the attribute, Core tags its
no-op rules with a session and role in `FRA_TABLE`. The no-op action makes
no routing lookup. Creation and cleanup check the exact marker, priority,
action, interface or UID, and both readers. A missing protocol alone cannot
identify a rule for deletion.

The two TUNs used for the routing checks carry explicit host routes only.
Assigning the destinations as local addresses would also create IPv6
loopback routes on Linux 4.4 and 4.9. The address and interface probes
have their own TUNs. Where `statx` returns `ENOSYS`, the direct path probe
uses the ABI's older stat-at syscall. Access denials remain denials.
With debug logging enabled before a run, an incomplete address measurement
logs the size queries and filled byte count or the probe error for each
`SIOCGIFCONF` sample. These entries omit interface names and addresses.

The two KPM QEMU boots use
different policies to test exposure and concealment independently.
Non-target UID checks belong in QEMU only.
See [kernel comparison](archive/2026-11-29-native-twin-qualification.md),
[kmod follow-up](archive/2026-11-29-kmod-vfs-qualification.md) and
[Android integration](archive/2026-11-29-core-tun-twin.md).

### Android network observations

RPC56 adds the legacy active-network reply to the existing worker observations.
Install the corresponding APK and Core together. Reboot to load the Java
module with framework fixture version 8.

[The worker](../lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/diagnostics/FrameworkFixtureWorker.kt)
queries Android directly. In Raw it must see a test VPN network
without NOT_VPN and a separate ordinary network with NOT_VPN. Each detached
LinkProperties object contains its own test route. Neither adds a system route.
The ordinary interface has an ipsec prefix on purpose. Match exact fixture
interfaces rather than guessing from prefixes. In Protected the ordinary route
must survive and the test VPN marker must not be visible. Missing observations,
missing test routes and contradictory callbacks cannot establish success.

The default-network, callback and PendingIntent controls use the installed
Connectivity module's `NetworkAgentInfo` constructor. The adapter matches
the full parameter order, including the optional local network configuration
and app-specific flag, using binary class names without package prefixes.
An unknown signature leaves these controls unconfirmed.

Creating the test networks can take longer than checking an existing phase.
When the Java module has reported in this boot, Core allows the initial
Prepared reply up to one quarter of the existing 25-second framework
lease. The ordinary 800 ms wait applies to later acknowledgements,
lost-reply replays and a missing or stale module report. Neither limit
overrides the absolute expiry. Only an authenticated reply can start
measurements. Repeated reads of identical fixture text reuse the decoded
values in system_server. The file, caller and time checks still run.

[Core](../crates/diagnostic-model/src/framework.rs) evaluates the network
list, capabilities and link properties independently, including their positive,
negative and ordinary controls. A missing link reply cannot invalidate the
list or the capabilities. Session identity, source changes and unconfirmed
teardown still affect the run. Earlier qualified leaks survive late failures.

The network list result includes `getNetworkForType(TYPE_VPN)`. The worker
must actually get the issued handle in Raw. Once the test source is present
in Protected, even a different non-null handle is observable. Android refusing
the call is different from replying with null. Duplicate handles in
`getAllNetworks()` prevent confirmation of the list alone. Core preserves
visible VPN handles, the by-type observation and all independent checks.
`getNetworkInfo(TYPE_VPN)` reports the legacy connection state and remains
a separate check. An inactive VPN entry is normal for that query.

[DefaultNetwork](../crates/diagnostic-model/src/framework_default.rs) compares
`getActiveNetworkInfo()` with the modern handle and its capabilities. Both APIs
see the same controlled VPN in Raw and should describe the ordinary test Wi-Fi
in Protected. A VPN type in the protected active reply exposes the test VPN,
even if marked disconnected. Other disagreements or missing evidence cannot
confirm this row. The test needs no real Wi-Fi, VPN or extra callback window.

On Android 12 and later the capabilities control also requires a real
[VpnTransportInfo](https://android.googlesource.com/platform/packages/modules/Connectivity/+/android-12.0.0_r1/framework/src/android/net/VpnTransportInfo.java)
in the Raw reply. The fixture uses synthetic data. The worker sends only
the presence of the VPN class, never the session identifier or contents.
Older releases still check the transports, flags and any observable VPN object.

[Callbacks](../crates/diagnostic-model/src/framework_callbacks.rs) use the
same Raw and Protected replies as the reference for each test handle and
phase. Compare VPN and Wi-Fi transports, NOT_VPN, interface name and route
markers across listener, default and request registrations. A direct test
VPN exposure takes precedence over an unrelated mismatch. Prepared and
Revoked retain the existing quiet controls. There is no additional capture
window, scan of network IDs or user VPN requirement.

### Scoped Ports evidence

The [Ports fixture](../crates/core-daemon/src/autonomous/ports_fixture.rs)
covers TCP and UDP over IPv4 and IPv6. Reachability before the test, rule
identity, worker observations, counters and restored reachability after removal
qualify the result. A connection error alone is insufficient. Verify cleanup
before retrying. This proves an isolated test under the worker's UID, not
every rule for every installed app.

## Worker ABI coverage

The ordinary `:diagnostics` service uses the package ABI. A 64-bit run cannot
confirm a 32-bit process. The [launcher study](archive/2026-11-03-diagnostic-worker-abi-launch.md)
is historical. On mixed devices Core checks both installed libraries. The
ordinary run only measures its own ABI. See
[0007](rfcs/0007-native-lifecycle.md#direct-zygisk-policy-experiment).

## Releasing test interfaces

The last open descriptor owns a temporary TUN. A child created by another
Core thread can inherit that descriptor between fork and exec even with
`FD_CLOEXEC`. Reading paths or routes during that window can catch the
interface partway through removal.

Worker commands use [the shared spawn function](../crates/bounded-process/src/lib.rs).
Concurrent starts can overlap. [TUN owners](../crates/core-daemon/src/autonomous/native_fixture.rs)
close exclusively with respect to those starts, including setup rollback
and the pair used for route checks. The guard ends before waiting for a
child's output or exit. Keep the independent interface, path, route and rule
checks after close. A real remaining reference still prevents confirmation.

## Read models and captures

Core publishes the source run and assessment atomically. Use current evidence
for claims about the present. Preserve the affected row and its reason on
late failure. [Publisher](../crates/core-daemon/src/publisher.rs) invalidates
evidence on epoch or context changes. The settings that affect the self-test
are VPN Hide's own target and the optional interface path checks. Changing
other apps, automatic package lists or logging alone retains the result.
Delivery errors, backend changes and changes to the test plan still matter.
The coordinator retains the verified parent of the last Android worker.
A different Zygote process invalidates that sample even in the same boot.
Starting unrelated apps does not change the result.
When Auto or KPM finds no eligible backend, an empty native KPM inventory
without a management channel explains why Core cannot load KPM. Dashboard
and Settings point to the missing prerequisite. An unreadable inventory has
its own warning. Neither warning replaces the status of a working kernel backend.

For KPM the [runtime observer waits for a local counter read](core-maintenance.md)
before reporting ownership. A genuine loss, conflict or failed runtime read
still invalidates the measurement. Reading counters does not change the
diagnostic fingerprint.
The monitor rechecks eligibility
about every five seconds, **not** a full suite every five seconds. There are up
to two delayed retries for eligible transient failures. A late cleanup
observation for a known interface or route can keep the retry pending.
Core must verify cleanup before starting or counting the next attempt.
Unknown resources block admission, including explicit Retry.

Previous 1.x routing gates, the foreground VPN poller and the standalone
uncontrolled suite are retired. For report provenance see [debug bundles](debug-bundle.md)
and [observation ownership](observation-coordinator.md).
