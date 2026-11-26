# Diagnostic coverage matrix qualification, 26 November 2026

Historical record for RPC47, diagnostic contract13 and export schema15, based
on `d7916bf8` plus the changes committed with this record. Current scope and
remaining work belong in [ROADMAP](../../ROADMAP.md#diagnostic-self-test-simplification).

The portable matrix describes the existing 22 groups. A kernel backend with
framework hooks and filesystem paths disabled expects 20 groups. An LSPosed-only
installation expects eight framework groups and Ports; the other 13 groups are
explicitly outside scope. Missing expected hooks do not reduce that plan.
PendingIntent below API31 is not applicable. The five additional 1.x Java
vectors and native control replacement are not implemented by this slice.

## Android without a native backend

The stand was x86_64 AOSP API37 in Cuttlefish/QEMU KVM, kernel 6.12.74,
KernelSU Next, NeoZygisk 2.3 and Vector 2.2 (3080). It booted with `ibt=off`.
The Core package and APK used experimental x86_64 builds; the package retained
the normal ARM native payload catalog and supplied no x86 native backend.
This test does not qualify production native x86 support.

Final Core ELF SHA256:
`f8ce81a9e85f29ea988b58ad6bfe849803fb67ad5356ca9cff7b768a9e512594`.
APK SHA256:
`8ec20cdd0d7ded01d9f31f5a99c9e8b6a7268adb6c0a41f70e40cbbc615961bb`.

Two status bugs initially prevented this configuration: x86 was mistaken for an
uncertain ARM compat KPM caller, and a completed Auto scan with no eligible
candidate was published as unknown. The fixes preserve ARM compat uncertainty,
fixed-choice failures and ownership refusals. Auto now records `NoBackend` only
with valid no-candidate evidence and clear ownership.

After a full boot, Core autonomously completed all nine expected checks without
opening the APK. Native observations and the native fixture were absent.
Five consecutive positive runs (sessions 2–6) also completed successfully.
Elapsed admission-to-observation times were 1507, 1505, 1506, 2019 and 4046 ms,
measured by a typed Core client polling every 500 ms. These are nine-check KVM
measurements, not a comparison with the 20-check ARM64 plan.

For the adversarial test, the VPN Hide module alone was disabled in Vector,
while Vector remained enabled. After a full reboot, all eight framework rows
remained expected and became `Unverified`; Ports remained `Proven`, and the
derived verdict was `Unverified`. This validates missing-hook plan retention.
It is not the separate filter-disabled test with intact positive stimuli.

The module was re-enabled and the VM rebooted again. Sessions1–5 all produced
a derived `Proven` verdict with all nine expected checks proven. Measured times
were 1509, 1506, 1507, 1506 and 1507 ms. The VM and container were then stopped;
logcat recording ended with the device disconnect.

## ARM64 boundary

The ARM64 API37 TCG stand retained all 11 proven native kmod groups when Android
worker startup failed. The framework provider had initially been scoped to
`android/0`; Vector's system-server scope is `system/0`. Correcting that scope
attached the hooks, but cold process startup remained dominated by emulation
and scheduling load. One captured worker spent about 5 seconds on CPU and
91 seconds runnable in the scheduler queue. Some Vector loading stages lasted
about 80 seconds. These interruptions are not evidence of filter leaks.

The smaller Xposed entry point defers system-server collaborators until the
process gate passes. No controlled before/after timing trial establishes a
performance gain from that refactor. This record claims neither a full current
20/20 ARM run nor all-four-backend acceptance. Earlier collector-only evidence
is preserved in the [RPC46 record](2026-11-26-native-diagnostic-collector.md).

## Host verification and retained evidence

The workspace suite passed 1077 tests with two ignored namespace-dependent tests.
All-target Clippy passed. The APK build, 593 JVM tests, detekt, Android lint and
duplicate-code check passed. Actual inspected ARM64 Core and ARM APK JNI ELF
LOADs retained 16 KiB alignment and congruent offsets/addresses.

Local raw artifacts are under
`/home/okhsunrog/tmp_zfs/codex_tmp/vpnhide-coverage/`: the typed client source
`native_client.rs`, `x86-current-final.txt`, `x86-series-positive.txt`,
`x86-missing-hook-result.txt`, `x86-restored-series.txt`,
`x86-restored-state.txt`, bounded logcat captures, `entry-worker-trace.txt`,
`workspace-qualified.log`, `clippy-qualified.log`, `apk-x86.log` and
`elf-loads.txt`. The test client consumes shared RPC/model types and asserts
the production derived verdict; it does not replace the production classifier.
