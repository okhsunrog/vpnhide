# QEMU non-target UID and route twin qualification

Historical test record for the QEMU harness changes after `694f90cd`.
[ROADMAP](../../ROADMAP.md#diagnostic-self-test-simplification) tracks the
remaining production replacement.

The Linux guest runs the 17 count-based concealment observations under the
target UID (10000) with and without a matching policy. While the policy still
targets 10000, it repeats them under UID 10002 with the same group and
`no_new_privs`. The target must see none of the test object, and the non-target
observations must match the positive baseline counts. KPM still uses separate
boots for its baseline and protected policies. Both UID observations in its
protected phase come from the same boot. The host rejects missing, duplicate
or failed non-target observations.

This passed for kmod on Linux 6.1.166 (43 planned rows) and KPM on Linux
4.14.307, 6.1.166 and 6.12.89 (40 planned rows each). Seventeen rows per run
include the new UID observation. The remaining rows retain their own controls.
All 32 host tooling tests and Clippy for tooling and the fixture oracle passed.

The Core fixture oracle also compared the root/twin route evaluator with the
current RAW evaluator using the same protected observation. On Linux 6.1.166
with kmod, both confirmed all eight IPv4/IPv6 netlink and proc route reads
through libc and direct syscalls. With the module still loaded and its test
target list cleared, the root/twin evaluator reported exposures for all eight
reads. A separate boot without the module reproduced the exposures. The
fixture teardown checks passed.

This qualifies the route experiment for one Linux kmod kernel. Policy rules,
the other native fixture groups, the Builtin comparison and real Android
qualification remain separate. Production Core still uses native RAW.
Test evidence, including guest serial logs and input digests, is retained
locally under `/home/okhsunrog/tmp_zfs/codex_tmp/vpnhide-twin-control/`.
