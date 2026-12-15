> **Historical snapshot · 15 December 2026.** [Original at aafda94c](https://github.com/okhsunrog/vpnhide/blob/aafda94c55e1b0498bf3bf8908c6ed72c8aab518/docs/diagnostics.md).
> Superseded as a current reference. Preserves prior wording, tests and limitations.
> See [current decisions](../rfcs/README.md) and [work index](../../ROADMAP.md).

# Autonomous diagnostics

Core owns diagnostic admission, required plans, fingerprint/cache, attribution,
assessment and cleanup. The current RPC contract publishes the retained run and assessment atomically.
Dashboard, Diagnostics, agent state and exports consume that same publication.
Opening the app, changing tabs, reading state or capturing logs does not run a
suite. Explicit Retry requests a run; repeated pending taps coalesce in the app
process, and RPC replies never become a competing result source.

## Approved simplification

On 26 November 2026 the maintainer approved a bounded device self-test.
A successful row means the fixture exists and is visible to a control
observer, the protected reader hides it through an entry point covered by
its backend, and a comparable ordinary object remains visible.
The expected coverage comes from the backend, platform and enabled
features. An expected hook that failed installation remains a failure.

The kmod and Builtin self-test uses root control reads and an ordinary TUN
twin. One protected process uses the VPN Hide UID without capabilities.
QEMU backend tests separately check that a non-target app UID can still see
the test VPN. KPM continues to use native RAW v3 where its runtime supports
it. Zygisk's libc/direct-syscall controls are pending.
Framework RAW/Protected stimulus phases remain. Further native RAW work
for Zygisk and production KPM runtimes is outside the 2.0 scope.
The isolated qualification mode uses the same twin collector and compares it
with RAW. Linux kmod and Builtin and Android kmod matched on all 64 native
readings with filesystem hiding enabled. Deliberate filter removal exposed
the fixture. [Linux evidence](2026-11-29-native-twin-qualification.md),
[Android evidence](2026-11-29-kmod-vfs-qualification.md).
The [current work index](../../ROADMAP.md#diagnostic-self-test-simplification)
tracks the cutover and outstanding decisions.

A foreign VPN and the APK's membership in its split-tunnel list are irrelevant to
admission and Dashboard state. The former app-VPN root probe, periodic framework
classification, route/rule listener, Kotlin gate and main-process JNI suite are
removed. Real Connectivity APIs inside the diagnostic worker, system-server
fixtures, production hooks and explicitly requested manual forensics remain.

The former uncontrolled Rust `run_all_json`/`CheckStatus` suite, observation-v1
JSON wrapper and manual `probe checks` entry are also removed. No APK, export or
current RPC consumer required that root-only fallback. Collectors now return
bounded typed observations; only the shared diagnostic model evaluates evidence.
The generated interface vocabulary and independent malformed-netlink/readback
controls remain. An obsolete CLI request is refused before daemon/socket setup.

## Evidence and ownership

RPC47 publishes one `CheckAssessment` for every known check, with per-reader
coverage. Rows carry `Proven`, `Leaked`, `Unverified { reason }`,
`OutsideScope { reason }` or `NotApplicable { reason }`. Contract13 derives
expected readers from one portable Rust matrix in `diagnostic-model::coverage`.
Inputs are the selected native family, framework provider expectation, Android
SDK and the optional filesystem feature. Installed hook masks never shrink the
plan. Unknown inputs retain expected checks. A confirmed Android access denial
remains an observation on the row and can coexist with separate kernel evidence.
Core derives the verdict from expected rows; exclusions do not count as successes
or failures. A qualified covered leak takes precedence. No expected checks, or
any expected unverified check, cannot produce `Proven`.
The execution phase is separate. A finished run can leave checks unverified,
and an interrupted run can retain accepted results. An interruption carries
the stage and typed failure kind alongside its human-readable detail.

Framework causes identify their scope and, when known, their phase. Shared
fixture failures and failed controls for one check retain their respective
scope. Native route and address control failures name the affected subcheck
when available. Where only absence of sufficient evidence is known, the row
reports evidence unavailable. The APK reads the typed publication for status
and reasons, and export schema15 includes these rows, reader applicability and the derived verdict.

Ports remains expected even with empty user target lists. Package Visibility
and the other Java rows are expected when an enabled LSPosed/Vector provider is
present or its presence is uncertain. Discovery uses live manager module markers
and current-boot hook telemetry; missing hook telemetry cannot remove checks for
a detected provider. A disabled or undetected framework provider yields an
explicit exclusion. PendingIntent below API31 is not applicable. A completed Auto selection with no eligible candidate and clear ownership records
`NoBackend`; it excludes native rows and admits Java/Ports without native fixtures.
Unverifiable ownership, failed activation and a rejected fixed choice remain
unverified. An x86 test process is not an ARM32 compat KPM caller; ARM32 still
cannot infer absence of an ARM64 runtime.
SysInterfaces and Filesystem are expected only with `filesystem_iface_paths`.
Zygisk direct syscalls are outside its coverage and remain visible as limitations,
including when a covered libc result succeeds. Flags, MTU and GETLINK currently
have only their existing libc collector; a second read is not advertised.

The matrix currently covers the existing 22 groups. Restoring the five additional
1.x Java vectors and qualifying Zygisk without native RAW remain separate work.
Missing installed hooks leave their expected checks unverified.
Previous or truncated plans cannot be reused as current proof. Every required
vector must have positive RAW stimulus, a protected observation, attribution and
ordinary-object preservation controls. Empty enumerations and clean Java replies
alone cannot prove hiding.
A leak remains evidence under incomplete controls, worker death or cleanup failure.
After a vector's negative/start controls qualify the worker's observed leak,
an unavailable or malformed end/cleanup read, or a missing later component,
cannot erase it.
Those failures are recorded independently and withhold successful proof. Initial
RAW/worker data must still be available and valid; missing stimulus is not a leak.

The real `:diagnostics` Android worker is a Zygote-created app process. Core
orchestrates its bounded execution; Kotlin reports bounded observations rather
than declaring PASS. Native fixtures are owned TUN resources with session/boot/
identity and deadline cleanup. Core run admission, worker phases, reports and
completion use CLOCK_BOOTTIME, including time spent suspended. Active Condvar
waits recheck this clock at most every 250 ms of awake time so resuming does not
restart a full monotonic timeout. An expired run cleans its owned fixtures and
retains accepted observations; no timer claims cleanup can execute while the CPU
is asleep. Clock failures deny further worker authority. The run allows up to
30 seconds to prepare and authenticate a fresh worker. The first accepted
worker claim starts a 10-second native measurement budget. Acceptance of that
report starts a 25-second framework budget. Each stage remains within 65
seconds of admission. Replayed requests cannot renew a deadline. The framework
envelope inherits the fixed framework deadline, and the native RAW grant keeps
its independent five-second limit. Framework fixtures exercise actual public APIs,
Binder, source transformations and production normalization. Framework RAW grants
are scoped to the exact test process and never turn off protection for the whole UID.
With Debug logging enabled, Core logs boot-clock timestamps for preparation,
launch, framework RPCs and cleanup. Debug APKs also time the worker's connection,
native measurement and each Java probe group.
Native collection with Zygisk uses one dedicated Android collector thread. Core authenticates
its genuine Zygote process and revalidates thread membership, both birth identities
and the shared network namespace at each phase. PID and user namespaces are also
checked when the kernel exposes them. On kernels that omit these namespaces, the
corresponding procfs entries must be absent for Core, the worker and its collector.
Process birth may precede run admission when Android specializes a pooled USAP.
Core removes the preceding dedicated worker before publishing a task and pins
the specialized process identity at its first accepted claim. Subsequent
claims and reports must retain that identity.
The native evaluator combines root controls with the protected reader's own
positive control. With RAW that positive control is the same reader's
unfiltered observation. An absent or unsupported grant withholds native proof
while retaining qualified protected leaks. Unknown activation or revocation
never authorizes a protected RAW-path sample.

Kmod and Builtin carry diagnostic RAW v3 on their existing root-only control
node. Root arms an expected UID/TID and nonce. The collector self-registers its
retained kernel thread identity through loopback `SIOCGIFNAME`. Core validates
that same thread and activates RAW. Other threads of the same UID remain
protected. Core can renew a live measurement window, with an absolute
30-second provider cap. Revoke, or expiry when Core stops renewing, restores
filtering. Old providers without RAW v3 remain usable for filtering. A qualified
resident KPM runtime exposes the same exchange through `ctl0`. See
[the wire](../protocol.md#diagnostic-raw-control-v3).

With a kernel backend (Builtin, Kmod or KPM), Core starts a short-lived process
on the existing TUN fixtures before launching the Android worker. This process
owns the entire native suite. It keeps Core's SELinux context,
uses the APK's UID and GID, clears effective, permitted, inheritable and ambient
capabilities, and runs with `no_new_privs`. Core checks the process birth,
network namespace, credentials and SELinux context through procfs at each
handoff. On kmod and Builtin the child reads the VPN TUN and a comparable,
DOWN TUN named `vht…` with filtering active throughout. Root reads both fixtures
before and after the child. Each proven interface reading requires the ordinary
twin to remain visible to the child. Routes and rules use their existing
ordinary route TUN and rule controls. Core tracks cleanup of both DOWN interfaces
and the route fixtures before releasing the run. Publication uses the
evaluated twin evidence and the verified child identity for these backends.
KPM's RAW path collects a RAW sample and then a protected sample after
verified revocation. The result records the child identity and its kernel
evidence alongside the full native result and any RAW receipt. The Android
worker skips native reads and proceeds to Java/LSPosed and Ports after
acknowledging its typed assignment. Failed Core collection leaves native rows
unverified; it cannot be replaced by an app-supplied measurement. A KPM runtime
without qualified RAW remains unverified until the new controls are connected.
Older retained runs can include Android access-denial observations; the current
kernel run no longer collects these duplicate readings.
The Linux adapters compile shared atomics inline, without compiler-rt helpers.
The `.ko` calls its dynamically resolved PID/clock helpers through narrow,
non-inlined `__nocfi` boundaries: kallsyms addresses are not canonical jump-table
entries on older CFI kernels. Other module callsites keep their CFI checks.

The Root lease/controller and unprivileged collector adapter have Linux fixture
oracle coverage for real same-thread RAW/protected results, same-UID thread
isolation, ordinary loopback preservation, renewal and TTL expiry.
The Android worker handshake and assessment consumers are implemented and have
host/JVM/cross-build coverage; genuine Android bionic/SELinux/background execution
still needs broader device acceptance. KPM RAW requires a runtime that meets its
residency contract. No Zygisk RAW is planned; replacement controls precede native
RAW retirement. A secondary-ABI worker is deferred beyond the current scope:
an ordinary Service uses the package's selected ABI. AOSP's `instrument --abi` force-stops the
target package before creating its requested process; `--no-restart` only attaches
to an existing main process. Neither is a safe background launcher for this APK.
See the [source review](2026-11-03-diagnostic-worker-abi-launch.md). Builtin source export/compilation is separate from a builtin boot; Linux
`.ko` evidence cannot be borrowed as builtin or Android acceptance.

Native observations are delivered to Core **before** framework collection, with a
separate worker-completion ACK. Java failure, worker death or a later deadline
cannot erase an already accepted native observation. Core retains scope receipts
and failed RAW samples separately, and emits the same assessment to every read
consumer. The old root-only native finish entry point exists only in the explicit
fixture-oracle build, not as a production fallback. Opening the app still never
admits a suite.

After reporting the native samples, the Android worker measures Ports and the
framework fixtures concurrently. Each keeps its own phase order and Core-owned
cleanup. The worker waits for both collectors before acknowledging completion,
including when either collector fails.

Required/proven/leaked/unverified, infrastructure failures and cleanup are separate.
A worker's fresh result does not prove that already-running games consumed a new
Zygisk generation. Cache identity includes policy, runtime/platform evidence and
loaded-generation coverage. The live observer must report a current backend
before its active identity contributes to the fingerprint. Boot selection,
delivery, observation freshness and backend conflicts still contribute. Missing
required evidence remains unverified. The per-check assessment derives a
successful verdict when every required row is proven.

The fingerprint tracks the full required plan. Choosing or removing the
Package Visibility fixture in user app settings does not by itself invalidate
the worker's evidence. Equivalent successful reapplications preserve the
fingerprint across new receipt IDs, timestamps and Ports target counts.
Delivery failures, uncertain effects and changed IPv4/IPv6 apply outcomes
still invalidate it.

A KPM observation failure does not invalidate evidence for a still-current
kernel backend. A confirmed competing backend invalidates the retained context
and holds new diagnostic admission until the conflict is resolved.

Core schedules up to two fresh runs for a timed-out or temporarily busy
Android worker, an unstable address sample after local resampling, or an
unavailable framework probe. The retry becomes eligible after five seconds
for the first retry and ten for the second. Admission requires confirmed
cleanup, a current fingerprint and absence of qualified leaks. The same
admission lock checks the deadline and takes the retry. An explicit new run
or a changed diagnostic fingerprint starts a new attempt budget.
On Pixel 8 Pro, pausing the dedicated Android worker in two consecutive
framework phases reproduced two timeouts with confirmed cleanup. The monitor
started each retry, and the third diagnostic run confirmed all 20 groups.

With Debug logging enabled, Core logs the first failed step of each admitted
framework run. The line includes the run ID, requested phase, active phase,
number of accepted samples, and failing operation. The assessment and IPC
contracts stay the same.
The agent bridge exposes the same explicit diagnostic request through
`retryDiagnostics`. Read `getState` for the resulting Core publication.

Canonical config, package visibility, logging and framework-fixture consumers
share one `/data/system` FileObserver with per-consumer event masks. A
one-second metadata poll of the config and fixture authority provides a fallback
when inotify misses an update. Subscriber failures do not discard later
notifications.

`system_server` publishes each phase acknowledgement by atomic rename. The
acknowledgement is only valid for the live run, so publication needs no disk
flush. If the file is replaced while Core reads it, Core reopens the name
under the existing phase and run deadlines. It also discards a read that
overlapped a rename's ctime update. Only the exact current session and phase
can advance. Changes to the file's content identity and malformed data fail
the read.

The framework channel closes every descriptor it opens with `Os.open`.
Android streams constructed from a supplied descriptor borrow it, so the
channel closes the authority input and acknowledgement output explicitly on
success and failure. During Pixel stress testing of the previous build,
four runs left 2,112 authority descriptors and 136 acknowledgement
descriptors open in `system_server`. A longer series exhausted the
system service's file descriptor limit. Core timed out waiting for the
Protected acknowledgement shortly before Android logged `EMFILE` and
restarted `system_server`.
The fixed APK passed 64 consecutive runs on the unlocked Pixel with the same
`system_server` process. Each run confirmed 13 groups with no observed leaks
or framework errors. Neither channel file had a remaining descriptor after
any run.

On the Pixel 8 Pro, the previous Core lost a `Revoked` acknowledgement in
one of ten runs. With the fix, all ten runs retained all five scoped framework
results and Core removed the fixture authority. The overall diagnostic plan
remained at twelve confirmed groups out of twenty.

Core prepares its managed diagnostic target during production boot, after PM
readiness and before backend policy is frozen, without waiting for the APK to
open. Preparation uses the durable writer and source-checked legacy bootstrap;
it does not delete old sources. An incomplete/malformed source cannot be silently
replaced by empty config. The APK startup adapter may request the same fixed
`PrepareSelfTargets` command for recovery; it supplies no replacement config and
queries the same operation after an uncertain reply. Diagnostic admission remains
blocked until managed target intent is present. This does not prove the LSPosed
generation or previously running app processes have consumed it.

## Implemented scope and remaining implementation

The base required plan has twenty groups. Native interface-only TUN stimuli
and attributed framework capability/link plus two legacy NetworkInfo scenarios
have executable cloud coverage. Legacy TYPE_VPN and enumeration require separate
controls and per-invocation CLOCK_BOOTTIME windows; ordinary duplicates and each
real invocation's baseline must be preserved. Prepared and revoked controls check
fixture absence rather than absence of the user's actual networks.

Independent libc and direct-syscall socket binding have root differential, exact
readback and ordinary loopback controls. Permission errors and missing readback
remain unverified; a setter error cannot erase an observed binding leak. The
worker must share the fixture network namespace.

Address observations distinguish libc from direct syscall ioctl/netlink actors.
The owned DOWN TUN receives exclusive benchmark IPv4 /32 and private IPv6 /128
addresses with NOPREFIXROUTE (and IPv6 NODAD); setup never raises the link or
changes ordinary interfaces. Address availability is verified independently for
each family. Unsupported/failed setup leaves the corresponding checks unverified.
SIOCGIFCONF NULL-buffer size and data are separate checks, qualified by complete
RAW lists and the worker's actual ifreq size. Each NULL-size/data/NULL-size
sequence uses its own address population. The fixture address and ordinary
loopback are checked across phases, so Wi-Fi address removal between phases
does not invalidate a stable sample. If the two NULL-size reads disagree,
the collector repeats that sequence up to twice. A stable size excess still
counts as leak evidence. Interface-only getifaddrs
proof cannot establish IPv4/IPv6 coverage. Core requires all eighteen address
subchecks before reporting complete scoped address coverage; this is not a full
suite PASS. Cleanup and ordinary loopback controls remain mandatory.

On Pixel 8 Pro with Builtin, six runs admitted 76–162 ms after enabling
airplane mode and disabling Wi-Fi each measured all 20 required groups with
no leaks. Two runs still observed `wlan0` in their RAW `SIOCGIFCONF` samples.
In one run the live backend observer cleared the active identity carried
forward from boot while its KPM inventory observation was already unknown.
The earlier fingerprint included that unconfirmed identity and marked the
result stale. With the corrected fingerprint, six runs started 66–103 ms
after switching to airplane mode with Wi-Fi off. All 20 groups retained
current evidence in each run, including a run where the observer cleared the
same unconfirmed identity during measurement.

The `ProcInterfaces` group has four required subchecks. It reads `/proc/net/dev`
and `/proc/net/if_inet6` through libc and direct openat/read syscalls. Before
reporting a paired access denial, Core checks whether the same app worker
was denied in both RAW and protected phases and verifies the root
before/start/end/cleanup controls for each vector. The Dashboard shows the
platform restriction when all four are denied. A complete positive read is
required to prove hiding. Traffic counters can change while the interface
identity stays fixed. The [earlier Kmod QEMU oracle](2026-11-03-proc-interface-fixture-qualification.md)
recorded all four leaks. With the new seq-file probes, the same oracle on
`android14-6.1` confirmed all four vectors and cleanup. The unfiltered control
still saw the fixture in all four vectors. The KPM harness uses separate RAW
and protected boots. It checks both proc files for the fixture, verifies that
`lo` is still present and checks the `/proc/net/dev` header in both boots.

On the Pixel kernel tested before the Builtin fix, a process with the
target app UID and zero effective capabilities could read both files from
the KernelSU SELinux domain.
All four vectors exposed the owned TUN in five consecutive controlled runs.
The ordinary `lo` entries stayed visible and root confirmed fixture cleanup.
In an additional run the same process received ENODEV from SIOCGIFFLAGS for
the active TUN and still saw the TUN in both proc interface files.

On the ordinary Pixel worker, RPC44 reported EACCES at open for both files,
both actors and both phases in all 24 runs. The final 20 consecutive current
runs confirmed the same 17 protection groups. The Dashboard showed the
Android restriction for Interfaces in procfs. The new Builtin integration
adds filtering at both proc show callbacks and reuses the native link and
IPv6 enumeration mask bits. On the rebuilt Pixel kernel `6.1.172`, all five
controlled same-UID runs filtered the TUN in both files through libc and direct
syscalls while keeping `lo`. Twenty consecutive ordinary app runs on that
kernel still received EACCES in both phases.

The optional `SysInterfaces` group independently enumerates `/sys/class/net`,
`/proc/sys/net/ipv4/conf` and `/proc/sys/net/ipv6/conf` through libc
`opendir/readdir` and direct `openat/getdents64`. The existing owned DOWN TUN
supplies the positive names; ordinary `lo` must remain visible. Core requires
all six negative/RAW/protected/end/cleanup controls, including same-worker RAW,
before reporting scoped directory coverage. Missing IPv6, denied sysfs/proc-sys,
empty lists and lost cleanup remain unverified; qualified leaks survive late
failures. This evidence is ignored when the optional feature is not requested.
The separate optional `Filesystem` group now observes eighteen path-lookup
checks: libc and direct syscalls × these three parent directories × stat,
access and open-directory. Each exact owned fixture path needs negative, positive
RAW, protected, end and cleanup controls; ordinary `lo` paths stay visible.
A successful lookup reveals the path. Only `ENOENT` means absence; denial,
unsupported syscall or missing positive stimulus cannot prove hiding. Qualified
worker leaks survive failed ordinary/end/cleanup controls, which independently
withhold successful proof. Root and same-worker RAW proof intersect as for the
other native groups. These lookups cannot substitute for directory enumeration.

Direct stat uses Linux statx's fixed 256-byte UAPI output buffer, without guessed
ARM32 stat/stat64 layouts or private offsets. Older kernels that return `ENOSYS`
remain unverified. Actual bionic, SELinux and secondary32-bit Android worker
execution remain separate gates; both compiled ABIs alone establish neither.
See [the scoped Linux qualification](2026-11-03-native-filesystem-fixture-qualification.md).

Core admits an independent pair of UP interfaces for the eight libc/direct
netlink and proc IPv4/IPv6 route vectors. The [Linux prototype and qualification
history](2026-11-03-native-route-prototype.md) documents the fixtures.
The primary interface fixture stays DOWN. The route pair uses exclusive host
routes and closes both nonpersistent TUN descriptors before independent route
and interface cleanup readback. Unconfirmed cleanup blocks subsequent run
admission until verified. A failed setup with confirmed cleanup leaves its
route groups unverified and permits the other vectors to run.

Core creates the route pair before measuring the primary fixture's baseline
and keeps it through the primary cleanup sample. This keeps the two route
interfaces from changing the population measured by `SIOCGIFCONF`.
Worker-side link enumeration, flags, MTU and socket binding qualify their
RAW and protected controls independently. Core records a distinct Android
access restriction when the admitted worker receives a permission error at
the `RTM_GETLINK` send in both phases and root sees the expected link and
loopback controls before, during and after the fixture. The Dashboard
shows the restriction and leaves the hiding check unverified. A socket-open
error, a receive error or a missing RAW sample cannot establish the restriction.
On a device that allows the request, the existing hiding and leak
checks still use the returned links. APK/Core RPC42 carries the typed denial.

The worker measures routes on the existing RAW/protected collector thread
under one second of read budget per route observation. Its report contains
original rows attributable to the issued fixture, with at most sixteen rows
per vector. Core rejects route rows outside the issued fixture and evaluates
netlink and proc groups separately, each requiring both actors and both
families for proof. Errors and late cleanup failures retain qualified route
leaks. An oversized combined worker report retains the scoped route sample
with unavailable results for the other vectors.

NetlinkRules adds IPv4 and IPv6 `RTM_GETRULE` dumps via libc and direct syscalls
on the same RAW/protected worker thread. Each dump checks a rule naming the VPN
fixture, a separate rule selecting the worker UID and an ordinary interface
control. The rules use `FR_ACT_NOP`, so matching them continues the kernel
lookup without selecting a routing table. The non-default table tag on the UID
rule exercises the filter without redirecting traffic. Core reserves unused
preferences and refuses existing GOTO references to them.
[Linux rule lookup](https://github.com/torvalds/linux/blob/v6.6/net/core/fib_rules.c#L275-L319)

Core syncs the rule intent before creation. Closing the TUN descriptors removes
the interfaces and their routes. Core deletes the exact rules separately and
confirms their absence in fresh dumps. On a same-boot restart the intent binds
cleanup to the recorded network namespace and selectors. A conflicting row
holds cleanup and subsequent runs. Route and rule verdicts are separate.
APK/Core RPC36 carries the paired task and observations. Export schema13
retains the rule subchecks alongside the route subchecks. Actual
Android coverage depends on the app domain's read permissions.

The Pixel 8 Pro with Android 17, Builtin and kernel 6.1.157 confirmed all
eight netlink route and rule vectors on the authentic worker. Explicit
`bind` on route netlink had produced `EACCES`; the unicast collector now
lets the kernel assign the local port at send time. Request authorization
and sender validation still apply. The same Android app domain was denied
reading `/proc/net/route` and `/proc/net/ipv6_route`. The collector now
records whether each permission error came from open or read. Core keeps the
denial for each actor and family only when the same worker is denied in both
RAW and protected phases and the root route controls qualify. The Dashboard
shows the Android restriction when all four vectors qualify as denied. The
assessment still records a leak if a failed read returned a fixture route before
the error. Kernel proof uses the capability-free process described above.
[Android SELinux proc labels](https://android.googlesource.com/platform/system/sepolicy/+/android16-qpr2-release/private/genfs_contexts)

On Pixel 8 Pro, the RPC43 pair reported EACCES at open for both proc route
files, both read actors and both worker phases in 20 consecutive Direct Boot
runs. The same 17 groups remained confirmed, including the netlink route
group. In five independent Builtin measurements, a process with the app UID,
zero effective capabilities and the KernelSU SELinux domain could read both
files. It saw the ordinary fixture routes with the VPN routes filtered out.
Root saw both fixtures and verified their cleanup.

With the independent controls and reordered fixtures, the same Pixel also
confirmed interface flags, MTU, `getifaddrs`, the IPv4 address ioctl group
(including both `SIOCGIFCONF` size checks), and socket binding via libc and
direct syscalls. `RTM_GETLINK` and the proc groups remained unverified. A
separate access test on that Pixel used ordinary app processes targeting SDK
24, 27, 28, 29, 30 and 36. All six received `EACCES` from an unbound
`RTM_GETLINK` dump and from `/proc/net/{dev,if_inet6,route,ipv6_route}`.
Changing the diagnostic APK's target SDK would not recover those controls on
this ROM. For kernel-only evidence, Core uses the separate collector described
above. The earlier [KMOD proc-interface run](2026-11-03-proc-interface-fixture-qualification.md)
observed all four proc-interface leaks when the guest permitted those reads.
[Android route netlink policy](https://android.googlesource.com/platform/system/sepolicy/+/android16-release/private/net.te)

An independent Pixel probe retained the KernelSU SELinux domain, switched to
the diagnostic app's UID and verified an empty effective capability set. In
five runs the root dump saw the active TUN, and the targeted UID's allowed
dump saw loopback with the test TUN filtered out. After cleanup both dumps
saw loopback and fixture absence. This exercises the Builtin filter with a
caller that can send GETLINK. The regular app's result records Android's
access restriction.

With RPC42, the same Pixel reported EACCES at the GETLINK send in both worker
phases in all 22 runs. The final 20 consecutive current runs confirmed the
same 17 protection groups. The Dashboard displayed the Android restriction
for the link enumeration row. Both the saved config and the production Ports
rules retained their pre-series checksums.

On Linux with user/network namespaces and `/dev/net/tun`, run the fixture test
from the repository root. It checks coexistence with the DOWN fixture, the
combined worker report, eight visible route vectors on an unfiltered kernel
and return to the original route table.

```sh
export VPNHIDE_HOST_NETNS="$(readlink /proc/self/ns/net)"
subuid_start="$(awk -F: -v user="$(id -un)" '$1 == user { print $2; exit }' /etc/subuid)"
unshare -Urn --map-users="10000:${subuid_start}:1" sh -ec 'ip link set lo up; cargo test --offline -p vpnhide_core_daemon --test route_fixture -- --ignored --test-threads=1'
```

The rule fixture test uses the mapped UID 10000 and checks ordinary teardown,
recovery after abrupt process exit and refusal to remove a conflicting rule.

The default-network check uses the real `ConnectivityManager.getActiveNetwork()`
Binder call. The source supplies a test VPN in RAW and Protected and a test
ordinary network in Prepared and Revoked. Only the authenticated worker receives
these inputs. For the protected call, the resolver receives the ordinary network
as the VPN's underlying candidate and runs its usual suitability checks. The
fixture supplies the access decision for that candidate's capabilities inside
the authorized invocation. ConnectivityService's live VPN and per-UID network
policy still apply to real networks. The same source feeds the callback and
PendingIntent replacements. Core requires the test VPN in RAW, evidence of
the production replacement, and the same test ordinary handle in the protected
reply and both quiet phases.
An observed fixture VPN handle in both active phases remains a leak after cleanup failure.
The earlier live-network version used APK/Core RPC37 and framework channel
version3. On a Pixel 8 Pro with Android 17 and Builtin, that version confirmed
the default-network check in two successive runs after reboot, using separate Android worker processes during
Direct Boot. Both runs reported 13 confirmed groups, seven unverified groups
and zero observed leaks. The framework authority and acknowledgement were
removed after the runs.
After unlocking the same boot, three of four runs reproduced that assessment.
One run reached the Android worker deadline during framework collection and
retained the eight confirmed native groups. The two immediate retries passed;
the cause of the intermittent timeout was not established.

The callback scenario opens independent Android LISTEN, default and REQUEST
registrations in each phase. Once ConnectivityService has registered an
authenticated worker request, the fixture supplies VPN AVAILABLE and LOST
followed by ordinary AVAILABLE. The quiet phases supply ordinary AVAILABLE
alone. The fixture uses detached network agents and the platform dispatchers
and keeps live network events out of these worker registrations. Both test
agents exist only in the dispatch scope. RAW must receive the VPN handle,
transport and interface marker and the test ordinary event. Protected LISTEN
must suppress both VPN events. Protected default and REQUEST must rebuild
AVAILABLE from the ordinary cover and keep it available when only the VPN is
lost. The following ordinary AVAILABLE must be deduplicated.
Core requires all three registrations to qualify the group. The worker overlaps
their independent observation windows within one phase and unregisters before
the next phase. The callback handler timestamps the fixture ordinary network's
properties at delivery, including while the collector runs the synchronous
connectivity queries. After those queries finish, an independent coroutine waits
up to 900 ms for any registration still missing its ordinary control. The
100 ms late-event window starts at delivery. A registration that receives
no evidence in Prepared or Revoked is reopened once before leaving that
phase. Other callback observations and partial deliveries are retained.
If the control still has no delivery, Core reports an unavailable probe
and can schedule its bounded retry after cleanup. A delivered event that
contradicts the control is still a failed control.

On Pixel 8 Pro with Android 17 and Builtin, the median full-run time in
settled airplane mode fell from 8.73 s to 5.53 s across the callback, query and
Ports scheduling changes. Each variant confirmed all 20 groups in nine runs.
Medians use eight measured runs after one warm-up with the same Core and boot.
In a later settled Wi-Fi comparison, removing the synchronous ACK flushes
took the ConnectivityService handler from 36 filesystem syncs per run to zero.
The full-run median moved from 6.60 s to 5.87 s across five runs per variant.

The earlier live-network version
introduced these observations and acknowledgements in RPC38 and framework
channel version4.

Pixel 8 Pro with Android 17 and Builtin confirmed the callback group in 29 of
32 repeated runs. The 16 runs following the two post-unlock worker deadlines
all confirmed 14 groups. A later run lost the framework acknowledgement in
RAW and retained eight native groups. No run reported a qualified leak. The
tested Core hot-switched after the hook reload and retained the same boot and
`system_server` generation. Both framework files and the temporary device
helper were removed.

The PendingIntent scenario opens independent LISTEN and REQUEST registrations
using package-scoped broadcasts. The same registration hook enters the real
PendingIntent dispatcher with the detached VPN fixture in RAW and Protected and
supplies the ordinary event if the one-shot registration remains available.
RAW must deliver the fixture VPN. Protected LISTEN must suppress it and deliver
the ordinary event. Protected REQUEST must deliver the ordinary cover in
`EXTRA_NETWORK`. The worker collects the two broadcasts during the PackageManager
probes. After those probes, it waits up to 800 ms for any missing broadcast.
Android delivers the diagnostic broadcasts on the worker's callback handler at
foreground priority. The worker verifies that the broadcast includes a request with
the expected INTERNET capability and unregisters both registrations and receivers.
Debug logging timestamps fixture dispatch in ConnectivityService and the debug
APK timestamps registration and first delivery for each callback and broadcast.
Core requires one delivery per registration, ordinary controls before and after
the protected phase, and fixture cleanup. If RAW and Protected qualify but a
quiet phase received no broadcast, Core can retry after cleanup. Both dispatch
paths must qualify the group. The earlier live-network version introduced this evidence in RPC39 and
framework channel version5.

On Pixel 8 Pro with Android 17 and Builtin, PendingIntent and callbacks
qualified in 18 consecutive runs, each confirming 15 of 20 groups. The other
two runs in the 20-run series were a stale result and an Android worker
deadline. An earlier post-unlock run reached both protected dispatch branches
but did not receive the RAW broadcasts within the worker's observation window.
No run reported a qualified leak. The framework files and registrations were
gone after the series, and system_server's open descriptor count was unchanged.

On Pixel 8 Pro with Android 17 and Builtin, the detached inputs confirmed the
default-network, callback and PendingIntent groups in four of four airplane-mode
runs with Wi-Fi off and no Android default network. The same checks produced
current results in three of four connected runs without a VPN and four of seven
with a VPN. Each current result confirmed 17 of 20 groups. Across the online
series, two workers missed the start deadline, one missed the framework deadline,
and one report was stale. No run recorded a qualified leak.

The later fixture and observation changes confirmed all 20 groups in 22
successive Pixel runs. This covered settled Wi-Fi and LTE with Floppa VPN on or
off, airplane mode with and without Wi-Fi, and connecting or disconnecting the
VPN during a run.

Core gives the worker a short-lived authority
for the installed Android Settings package in its own profile. The worker calls
`getPackageInfo`, `getApplicationInfo`, `getInstalledPackages` and
`getInstalledApplications` through Android PackageManager. The package must be
visible in the prepared, RAW and revoked phases. For these authenticated
PackageManager calls the fixture defines the worker's hidden-package list.
The list contains only the fixture in the protected phase. The same production
filters apply it. Core requires evidence that each filter saw the
real package and removed it, the worker still sees its own package, and both
lists preserve the same remaining package names. Each direct probe uses a
distinct phase-specific cache key and requires a system_server receipt to exclude
cache-only results. For its authenticated diagnostic worker, the hook filters
real PackageManager entries and sends the complete resulting name list in the
platform's original parcel wrapper. It omits metadata that the enumeration
probe does not measure. Direct lookups and other callers use the full platform
objects. The test leaves the installed packages and saved policy
unchanged. Paired RPC40 uses framework channel version6. Intent resolution, UID
mapping and other profiles are outside these four probes.

On Pixel 8 Pro with Android 17 and Builtin, all four package queries qualified
in 18 of 20 repeated runs. Those 18 runs confirmed 16 of 20 required groups.
One worker launch command timed out, and one run failed to read the revoked
framework acknowledgement. Three earlier post-unlock attempts expired on the
overall worker deadline. No run reported a qualified leak. After the series
both framework files were absent, with no descriptors open on either file.

In a later cold-boot Perfetto comparison on the same Pixel, a 2.43-second
installed-package query spent 2.02 seconds runnable and waiting for CPU.
With the name projection, the median of 24 calls per enumeration API fell
from 288 to 90 ms for packages and from 229 to 107 ms for applications.
Binder transactions fell from 10 to 2–3 and from 15 to 4, respectively. The
first automatic run after unlocking confirmed 16 groups in 13 seconds.
All 20 subsequent steady-state runs confirmed the same groups with no leaks
or infrastructure failures.

Android bionic, SELinux, Java callback isolation and old game-process coverage need
real device acceptance. QEMU/static libc evidence does not replace those gates.
The [roadmap](../../ROADMAP.md) separates these
open code tasks from device/signing/publication requirements. See
[RFC2](../rfcs/0002-autonomous-diagnostics.md) for the full contract.

### Scoped Ports evidence

Core opens ephemeral IPv4 and IPv6 loopback sockets for TCP and UDP. The
admitted Android worker must echo a run-local challenge on all four endpoints
before Core installs the fixture.
The normal Ports rule renderer generates worker-UID and destination-port
matches under the existing Ports OUTPUT chains. Core verifies reachability
from root while the rule is live and checks that the fixture is still attached
before accepting the worker's protected sample. Core reads the packet counters
for the exact rules before and after the worker uses them. The worker repeats
the echo after Core removes the rules.

Each transport and family requires the live root and pre/post worker echoes
and an increase in the matching REJECT rule's packet counter. TCP also
requires a connection refusal. A UDP rejection can surface as `EPERM` on
send, so the matched rule and absent echo establish protection together. An
absent echo without a rule hit is unverified. Core retains a qualified echo
under protection as a leak even if a subsequent control fails. Core publishes
the per-vector verdict with the run. The fixture uses a fixed, authenticated
RPC41 sequence. The saved app policy is not edited.

Core syncs a private boot/network-namespace receipt before changing either
table. It removes the dedicated chain in each family and verifies absence on
normal completion, worker failure and cleanup after restart. A reboot retires
the old receipt after verifying the boot ID changed. The fixture exercises
the production loopback filtering path under a controlled rule. It leaves
the selection and port policy of real target apps outside the proof.

On Pixel 8 Pro with Android 17 and Builtin, a same-boot KernelSU update
activated the Core with the completed Ports fixture. All four vectors
qualified in 25 repeated measurements with no leaks. Two early results
became stale as runtime evidence changed after the update. The final 20
consecutive results stayed current and confirmed 17 of 20 required groups.
Both fixture chains and the cleanup receipt were absent after the series.
The saved configuration and the production IPv4 and IPv6 rules matched
their pre-series checksums.

## Worker ABI coverage

The genuine `:diagnostics` Service currently starts with the APK's selected ABI.
On a mixed-ABI device, it does **not** independently request a Zygote32 worker.
A safe secondary32-bit launcher is still unimplemented code, in addition to the
later device acceptance. ARMv7 compilation, ELF qualification, a static Linux
compat process or a successful ARM64 worker does not fill that gap. ABI-specific
loader image proof remains required; the implementation does not borrow one
ABI's evidence for the other or turn an unavailable worker into PASS.

The reviewed `am instrument --abi` candidate was rejected because its target
package restart would interrupt the running APK and unsaved drafts. Root
`app_process` with setuid is not a genuine worker substitute. No helper-APK install
flow is assumed or added. See the [launcher source review](2026-11-03-diagnostic-worker-abi-launch.md).

## Read models and captures

`AutonomousDiagnosticSnapshotOwner` combines accepted Core/config/root identities
without RPC admission. Canonical equality, config revision and Core epoch qualify
diagnostic config acceptance; unrelated publication sequence changes do not
withdraw an unchanged configuration. Heavy root metadata has its own source join.
Retained evidence is visible with its currentness, connection and source identity.

Core's native read model separately reports selected implementation/provenance,
attempts, delivery, observed runtime, required/installed/missing hooks, setup and
filesystem state. Setup readiness is not a diagnostic result. A receipt whose
preparation failed cannot reuse an older delivery at the same revision. Observed
runtime alone cannot borrow an old bundled payload hash or global Zygisk coverage.

Schema8 exports both read models, per-actor address/proc evidence, the full retained RAW receipt and source identities. Historical gate/report/
verdict fields are null; their old Kotlin domain owners are removed. Capture time
is not measurement time. Manual `NetworkViewCapture`, hook counter baselines,
unsigned delta/reset handling and root forensic sections remain available for
investigation. See [debug bundles](../debug-bundle.md).
Numeric counter differences have one owner in `protocol::telemetry::counter_change`.
The UI/agent capture uses a bounded local FFI batch per backend document; forensic text renders the
same typed Unavailable/Reset/Count result. A captured empty baseline admits new
rows, while an absent baseline remains unavailable. Counts retain all unsigned
64 bits: crossing the signed `Long` boundary is not a reset, and a decrease is
never guessed to be wraparound traffic. A discontinuity requests re-baselining;
it does not prove a particular process/backend restart or authorize fallback.
Snapshot generation/source attribution and remaining capture/export orchestration
are separate work; this numeric comparison does not certify either.
