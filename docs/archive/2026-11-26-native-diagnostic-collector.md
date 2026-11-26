# Kernel native collector acceptance, 26 November 2026

Historical acceptance record for the RPC46 collector-ownership change, based on
`0ed4a9aedf25bd8be83f944c61739454477d2b87` plus the changes committed with this
record. Current work remains in [ROADMAP](../../ROADMAP.md#diagnostic-self-test-simplification).

Core now measures the full native suite in its private child for kernel
backends. The child uses the APK UID, zero capabilities and Core's SELinux
context. Android acknowledges the Core-owned assignment and runs Java/LSPosed
and Ports; its native collector is reserved for Zygisk. Native RAW remains in
use pending qualification of its replacement controls.

The test stand was ARM64 AOSP API37 in Cuttlefish/QEMU TCG, KernelSU Next,
kernel `6.12.74-android16-6-g3ec022196c4e-ab15076761-4k`. The kmod was built
against that kernel's cached build and symbol CRCs, using basic modversion
records. The filesystem feature was disabled: the base plan contained 20 rows,
including 11 native groups, eight framework groups and Ports.

Five consecutive warm kmod runs (sessions 4–8) finished with all 11 native rows
and Ports `Proven`. Android timing logs contained the assignment acknowledgement
and completion, with no `stage=native-<session>` measurement. An earlier worker
startup failure retained all 11 already measured native results. Final link
inventory contained no diagnostic TUN or route-fixture interfaces.

On the stand's KPM runtime, completed runs retained unverified native rows
because qualified RAW was unavailable, while Ports passed. Both kernel modes
retained `MissingNegativeControl` for the eight framework groups. These are
**not** full 20/20 acceptance or qualification of Zygisk, Builtin, optional
filesystem checks, replacement controls or the supported kernel-family matrix.

Host acceptance passed 1,070 Rust workspace tests, all-target Clippy for the
changed Rust components, APK/JVM tests, detekt, lint and duplicate-code checks.
Core ARM64 and both APK JNI ABI images had congruent 16 KiB ELF LOAD segments.

Tested image SHA256 values:

- Core ARM64: `a60ad392b3310f85714accabd0e87f708a94fe5f5713193b55b6c693922b30cd`.
- APK: `6421989e8b9e1d95b8c9a8f87b969eb0f570a826679a7256fd7f0824bdedf91a`.
- Cuttlefish kmod: `f339cb1c49872a2c3decb8aed9f5d05d4292c9339d484909e6f09c81c1f60875`.

Raw records are under
`/home/okhsunrog/tmp_zfs/codex_tmp/vpnhide-selftest/`, notably
`kmod-series.txt`, `kmod-running-logcat.txt`, `kmod-final-state.txt`,
`routing-kpm-result-2.txt` and `routing-workspace-complete.log`.
