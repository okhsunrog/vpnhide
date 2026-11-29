# Core TUN twin publication on Android QEMU

Core uses the qualified TUN twin collector during ordinary kmod and Builtin
diagnostic runs. The process identity and per-vector results travel through
the existing RPC47 publication. Its positive control accepts the verified
child and evaluated twin results for these two backends. The RAW path still
requires a qualified receipt when it is used.

KernelSU Next installed the test bundle in the Android 17 ARM64 Cuttlefish
QEMU TCG guest. After reboot, Core selected and loaded kmod on
`6.12.74-android16-6-g3ec022196c4e-ab15076761-4k` with
`filesystem_hiding=1`. It registered six VFS redirects and reported hook
mask `0x0a0003ff`. The test kmod was built from `bdc10f83` for this
kernel with basic modversion records. The first bundle's extended records
failed normal Core validation. The two kmod builds had identical imports
and all 46 basic CRCs. The final Core test build used the production feature
set and a faster release profile without LTO.

The automatic run observed after boot and three explicit Core RPC retries
(sessions 2–5) published **13/13 native groups**, with 18 path lookups and
six directory listings confirmed each time. An additional retry after
stopping the prior dedicated worker (session 7) published the same results.
Core confirmed fixture cleanup and published the witness identity under
the installed VPN Hide UID 10122 in the KernelSU SELinux domain. The five
results retained positive native evidence when Android worker startup or
shutdown timed out later in the run. The verified scope is native
publication and cleanup. Java and Ports did not complete in these sessions.

The host workspace passed 1079 tests with two ignored, including the
publication regression for missing or unsupported positive controls.
Clippy passed for the changed Rust crates. The Android evidence, artifact
checksums and test client are under
`/home/okhsunrog/tmp_zfs/codex_tmp/vpnhide-core-twin/`.
