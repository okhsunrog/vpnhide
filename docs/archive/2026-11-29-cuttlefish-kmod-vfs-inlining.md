# Cuttlefish kmod VFS coverage and compiler inlining

This explains the Android filesystem exposures in the
[twin qualification](2026-11-29-native-twin-qualification.md) at `79391cb0`.
See the subsequent [kmod fix qualification](2026-11-29-kmod-vfs-qualification.md).
Implementation progress belongs in
[ROADMAP](../../ROADMAP.md#diagnostic-self-test-simplification).

The running ARM64 Cuttlefish kernel was
`6.12.74-android16-6-g3ec022196c4e-ab15076761-4k` with
`CONFIG_LTO_NONE=y`. The GNU Build ID
`9daa217612ad41f0e21ecfa2f13d847d596f7865` from the guest's kernel notes
matched the note in the kernel extracted from its boot image. The extracted
kernel SHA256 was
`b4f3f27c64f7b986220f80131f3043660fea06274232f1dd971ad65c5ddfdb38`.
The inspected function ranges also matched the stock Cuttlefish image byte
for byte.

Two paths bypass the separately emitted function entries that kmod redirects:

- `faccessat` and `faccessat2` call `do_faccessat`, which calls
  `user_path_at`. The compiled `user_path_at` contains the body of
  `filename_lookup` and calls `path_lookupat` itself. The original
  `filename_lookup` symbol remains present for other callers.
- `getdents64` contains the body of `iterate_dir`. It goes through permission
  and inode locking code and calls the filesystem's `iterate_shared`
  callback directly. The separately emitted `iterate_dir` still exists.

Temporary, PID-scoped kprobe events on the same Android guest corroborated
the disassembly. The control program used ordinary loopback objects in the
same three filesystem directories as the diagnostic. Its nine access calls
reached `do_faccessat`, `user_path_at` and `path_lookupat` nine times each
and `filename_lookup` zero times. Its nine `getdents64` calls reached
`kernfs_fop_readdir` three times and `proc_sys_readdir` six times, with
zero `iterate_dir` calls. The stat/open positive control reached
`filename_lookup` and `do_filp_open`. Test events were removed afterward.

In the passing Linux 6.1.166 reference kernel, the corresponding access
lookup goes through `user_path_at_empty` and out-of-line `filename_lookup`,
and `getdents64` calls out-of-line `iterate_dir`. Thus the registered
redirects cover those paths on the reference build. Registration on a
different build confirms the symbol exists, so the real probe remains
necessary to establish whether a particular syscall reaches it.

The required repair is in kmod's VFS interception points, for the affected
paths on the compiled Android kernel. The qualification still requires
the same protected reads to hide the VPN fixture and preserve the ordinary
twin. Native RAW retirement remains pending. This investigation did not
qualify Builtin or KPM on this Cuttlefish image.

Unpacked image provenance, disassembly, trace input and output are retained
locally under
`/home/okhsunrog/tmp_zfs/codex_tmp/vpnhide-vfs-cuttlefish/`.
