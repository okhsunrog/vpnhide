# kmod VFS fix qualification

The [Cuttlefish trace](2026-11-29-cuttlefish-kmod-vfs-inlining.md) at
`51a41ce0` identified 12 exposures through access checks and directory
enumeration. kmod now intercepts `user_path_at` on 6.12 in addition to
`filename_lookup`. It filters sysfs and procfs directory listings in their
file operations, `kernfs_fop_readdir` and `proc_sys_readdir`. The optional
setting still controls registration at load time, as in `v1.3.1`
(`kmod/vpnhide_kmod.c`).

| Environment | Result |
|---|---|
| Android 17 Cuttlefish ARM64, QEMU TCG, KernelSU Next, `6.12.74-android16-6-g3ec022196c4e-ab15076761-4k` | Three runs with `filesystem_hiding=1`. TUN twin and RAW agreed on all 64 native readings each time. Clearing the test policy exposed the fixture in all 64 readings on each run. |
| Linux ARM64 QEMU, `6.1.166` | All 43 harness regressions passed, including the non-target UID and ordinary directory-entry controls. The separate 64-reading twin/RAW comparison and the RAW scope, renewal, expiry and revoke tests also passed. |

On Android, the host and guest module SHA-256 matched
`335ca047afd58fac6dea6a359cd30269373f947982d48c55768b09808813903c`.
The guest registered six VFS redirects and reported hook mask `0x0a0003ff`.
The diagnostic child used the installed VPN Hide UID 10122 without Linux
capabilities in the KernelSU SELinux domain. The isolated test loaded the
module directly while Core was disabled through KernelSU Next. Core's
module was re-enabled and its configuration checksum matched the initial
value before the VM stopped. The 64 readings cover the native collector,
including 24 filesystem readings. The APK and Java checks were outside this
run.

The Linux test module SHA-256 was
`8e95576aa907a2873e094365e9ecb3e14b972d24d62ba57a36202174ce941679`.
The harness covered optional filesystem hiding in its `full`, `protected`
and `twin` modes. Neither target required a change to RAW.

The runner, per-reading evidence and serial logs for these sessions are in
`/home/okhsunrog/tmp_zfs/codex_tmp/vpnhide-kmod-vfs/`.
