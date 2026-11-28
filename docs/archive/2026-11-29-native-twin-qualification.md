# Native TUN twin qualification

Historical record for the qualification mode added after `9277c956`.
[ROADMAP](../../ROADMAP.md#diagnostic-self-test-simplification) tracks the
production cutover.

The oracle creates a DOWN VPN TUN and a DOWN TUN of the same shape with a
neutral name, a separate address pair and its own descriptor. It keeps both
owned route TUNs and their rules in place while a Core child with the VPN Hide
UID and zero capabilities reads the fixtures. The twin child performs the
reads with filtering enabled throughout. A separate Core child collects the
current RAW and protected reference. The host verdict requires the same
per-vector results and confirmed teardown.

Linux ARM64 QEMU on kernel 6.1.166 passed on both kmod and freshly built
Builtin with filesystem hiding enabled. For each backend, all 64 reads
matched RAW. The 52 interface reads cover flags, MTU, listings, addresses,
socket binding, proc rows, directory lists and path lookups. The remaining
12 cover IPv4 and IPv6 routes and policy rules. Clearing the test policy
with the same backend resident exposed the fixture through all 64 reads.

Android 17 Cuttlefish ARM64 with TCG ran the same candidate and reference
under the installed VPN Hide UID 10122, zero capabilities and the KernelSU
SELinux context. Three consecutive kmod runs on kernel 6.12.74 matched
RAW for all 40 base reads, also exposing all 40 after clearing the filter.
The optional filesystem hooks were disabled during those runs.

After enabling filesystem hiding through Core and rebooting Cuttlefish,
kmod reported hook mask `0x0a0003ff` and successful registration of all
four VFS redirects. In three runs the candidate and RAW returned exactly
the same results. They confirmed 52 of the 64 reads and reported the
remaining 12 as exposures. The protected process could still see the VPN
fixture through libc and direct-syscall access checks and through all six
directory enumerations under sysfs and proc-sys. Stat and open checks hid
it, and the ordinary twin remained visible. This reproduces the coverage
gap with the existing RAW reference. The all-expected-reads gate therefore
failed before the optional scope's disabled-filter trial. The setting was
restored to its original disabled value before stopping the VM.

The qualification binary is separate from the regular Core run. The tested
scope does not include the KPM candidate or the Zygisk libc/syscall control.
The two Linux reference jobs run the new mode with
`VPNHIDE_QEMU_NATIVE_FIXTURE_MODE=twin`. Host-side unit coverage checks that
a missing twin read withholds its proof and preserves a VPN exposure.
The Rust workspace passed 1078 tests with two ignored. Clippy for the
affected crates and actionlint for the workflow passed.

Raw serial logs, source integration review, the Android runner and the
per-vector reference results are retained under
`/home/okhsunrog/tmp_zfs/codex_tmp/vpnhide-native-twin/`.
