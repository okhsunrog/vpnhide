# vpnhide — KPM backend (KernelPatch Module)

A third native backend alongside the kretprobe `.ko`. Same job — hide VPN
interfaces from selected UIDs at the kernel level — for the kernels the
`.ko` **can't** serve.

> **Using VPN Hide?** Install the matching APK and unified Core ZIP from [the main guide](../../README.en.md#install). The KPM payload is already bundled; a compatible authenticated KernelPatch runtime is a separate prerequisite, not a second VPN Hide ZIP.

## Why a KPM at all

The `.ko` needs per-GKI kernel headers + `Module.symvers` (the DDK build
matrix) and a kernel that allows loading unsigned modules. That leaves a
real gap:

- **Non-GKI / old kernels** — e.g. **4.9 and 4.14** ([#33](https://github.com/okhsunrog/vpnhide/issues/33)): no GKI KMI, no DDK build.
- **Proprietary kernels with no source or headers** — e.g. **HyperOS 5.4**
  (the crash report on [#35](https://github.com/okhsunrog/vpnhide/issues/35)): can't build a `.ko`, can't patch the source.
- **Locked-down module signing** — `insmod` rejected; a KPM is loaded via
  the KernelPatch supercall, not the module loader.

A KPM is compiled against KernelPatch's *own* headers (`-nostdinc`), needs
**no kernel headers and no `Module.symvers`**, resolves its required hook targets
at load time via `kallsyms_lookup_name`, and installs **inline** hooks with
direct argument and return-value rewriting.

This is **additive, not a replacement.** Mainstream GKI users stay on the
QEMU-tested `.ko` (no extra dependency). The KPM extends reach to the
segment above, at the cost of a KernelPatch runtime dependency.

## Architecture

```
kmod/
  ../data/interfaces.toml        # single source of truth (4 languages)
  generated/iface_lists.h        # shared VPN-name matcher  (incl. if<N>, #86)
  shared/vpnhide_logic.h         # shared filtering algorithms (freestanding)
  vpnhide_kmod.c                 # backend A: kretprobes + bind entry redirect
  kpm/
    vpnhide_kpm.c                # backend C: KPM hooks, control, lifecycle
    kver_offsets.h               # runtime per-version struct-offset table
    README.md                    # this file
```

| Layer | Shared? | Notes |
|---|---|---|
| VPN-name matcher | ✅ as-is | `generated/iface_lists.h`, from `data/interfaces.toml` |
| Filtering algorithms | ✅ `shared/vpnhide_logic.h` | seq-buffer compaction, UID parse — freestanding, included by both backends |
| Hook glue / struct access / control | ❌ per-backend | incompatible include worlds (`<linux/*.h>` vs KernelPatch `-nostdinc`) |

`dev_seq_show` and `if6_seq_show` filter `/proc/net/dev` and
`/proc/net/if_inet6` with the interface and IPv6-address selection masks.
The QEMU comparisons verify both files and ordinary loopback rows across
separate RAW and protected boots.

Native ARM64 SIOCGIFCONF NULL queries use `ifconf_count.h`: a bounded RTNL walk
of the **socket's** namespace through no-fault reads. The walker checks linked-list
backlinks, address/device ownership, terminated labels and equality with the
original kernel count before changing the returned length. Two validated layouts
are still ambiguous and refuse a rewrite. This matters for Android 12/13 5.10,
whose `net_device.ip_ptr` differs within the same Linux minor family. Missing
helpers or an unrecognized vendor layout leave the original response intact;
they do not prove concealment. The existing filled-buffer compactor remains
required. Hooking a symbol named `inet_gifconf` was insufficient on the tested
5.10 Full LTO kernel and is not used by this implementation.

The [dated qualification record](../../docs/archive/2026-11-03-kpm-ifconf-qualification.md)
lists the independently derived offsets and RAW/protected evidence. Reproduce
modern layout facts with `test/abi/ifconf-offsets.c` against actual prepared
kernel headers/configuration. `test_ifconf_count.c` executes the production walker
over independent golden memory fixtures, including faults, cycles, mismatched
counts, a different socket namespace and ambiguous candidates. These checks do
not qualify Android process/SELinux behavior or 32-bit compat SIOCGIFCONF.

The implementation relies on four design rules:

1. **One source + a runtime `kver` offset table** (`kver_offsets.h`) produces
   one binary for the supported Android kernel families: 4.4, 4.9, 4.14,
   4.19, 5.4, 5.10, 5.15, 6.1, 6.6, and 6.12. Other minor families are rejected
   rather than guessed from a nearby layout.
2. **Per-call state via `fargs->local.dataN`** keeps before/after callback
   state attached to the invocation even if the task migrates between CPUs.
3. **Reuse the generated matcher** — gets the `if<N>` pattern (#86) the
   generated interface list defines; `rt_fill_info` remains unhooked because
   its argument/register mapping is not stable across tested kernels.
4. **Use kernel helpers that accept the requested length.** On GKI 5.10 and
   5.15, full LTO can leave local copies of the inline wrappers specialized
   for fixed lengths. Use the kernel's no-fault helpers for existing buffers.
   The socket option can require a page fault on first access, so use
   `memdup_user` and `kfree` when available to snapshot the bounded name or
   index in the calling task. Other families keep the generic wrappers.
   A missing helper can use the architecture routines only on 4.4/4.9/4.14/4.19
   (where they bracket user access themselves) or with hardware PAN support.

## KernelPatch API used

- Module ABI: `KPM_NAME/VERSION/LICENSE/AUTHOR/DESCRIPTION`, `KPM_INIT`,
  `KPM_CTL0`, `KPM_EXIT` (`<kpmodule.h>`).
- Hooking: `hook_wrap(func, argno, before, after, udata)` /
  `hook_unwrap(...)`; callbacks get `hook_fargsN_t *` with `arg0..argN`,
  writable `ret`, `skip_origin`, and `local.data0..7` (`<hook.h>`).
- Symbols: runtime `kallsyms_lookup_name`, with a bounded fallback for GCC
  `.isra.N` / `.constprop.N` clones (`<kallsyms.h>`).
- Control: userspace talks to the module via the supercall (`syscall 45`)
  → `sc_kpm_control` → the module's `KPM_CTL0` handler.

## Build

A KPM is a relocatable object built with clang against the KernelPatch
header tree — **no kernel source needed**. The default build uses the pinned
`kmod/third_party/KernelPatch` submodule:

```sh
git submodule update --init kmod/third_party/KernelPatch
make -C kmod kpm
```

To test against a different KernelPatch checkout, override `KP_DIR`:

```sh
make -C kmod kpm KP_DIR=/path/to/KernelPatch
```

The internal assembly input is built by:

```sh
python3 kmod/kpm/build.py
```

The resulting `vpnhide-kpm.zip` contains the producer payload/provenance and
manager metadata used by the assembly tool. It is not a public standalone
installation. CI assembles it into the complete Core ZIP.

## Runtime and ownership

KPM requires an actual compatible KernelPatch engine; an installed directory or
manager name is insufficient. Provisioning that engine is a separate component
and is not bundled into Core. Its offline tooling and remaining acceptance work
are described in [provisioning](../../provisioning/kpatch-next/README.md).

Core selects, authenticates and launches its bundled full-policy KPM when it is
applicable. It delivers control-v2 over the authenticated transport and checks
runtime evidence. Payload files for other backends are alternatives, not conflicts.
A preexisting or independently loaded KPM is recovery evidence: it does not stand
in for a Core launch receipt, and an unknown load never authorizes a second load.
Loaded kernel hooks can remain until reboot; removing files is not unloading them.

The runtime numeric kernel version and actual feature coverage remain safety
boundaries. Unsupported or unknown layouts stay rejected; installation of a
package alone does not establish runtime support.

### Optional filesystem hook loader contract

Optional boot features are outside control v2. When canonical
`settings.optionalFeatures` contains `filesystem_iface_paths`, the production
loader (core) passes the exact KPM load argument `filesystem_hiding=1`. When it is
disabled, core passes a null/absent argument; the explicit
`filesystem_hiding=0` spelling is also accepted as disabled but is not emitted by
the shipped loader.

If canonical JSON cannot be parsed when core loads the KPM, the optional
feature fails closed to disabled and the baseline KPM still loads.
Late-start config delivery reports the parse failure and refuses to apply a
partial target snapshot.

The argument requests `filename_lookup`, `do_filp_open` and `vfs_getattr`.
Through 6.6, directory filtering uses `iterate_dir`. On 6.12 the module
uses `kernfs_fop_readdir` and `proc_sys_readdir` for listings and also
checks `user_path_at` for access requests. The compiler can inline the
generic entry points on that kernel. They install as one optional group. Any failure
rolls the group back, clears hook bit 27 from the installed mask, and produces
`partial_hooks` telemetry while leaving the always-on KPM hooks available. The
control-v2 `filesystem_iface_paths` bit remains the independent per-UID gate.
Changing the boot feature therefore requires a reboot.

The KPM module ships no shell lifecycle files at all. Core owns conflict
checks, authentication, the typed load status and cleanup of a removed
module's state, so outcomes stay typed instead of becoming shell exit-code
branches.

The headless QEMU harness has no ctl0 userspace client during early bring-up, so
KPM init additionally accepts a control-v2 snapshot in the load-argument buffer
as a test transport. Production activation never uses that form: it loads with
the boot-only argument above, then sends targets over ctl0.

## Safety — read before testing on a device

Inline hooks have **no kprobe safety net**: a wrong field offset in
`kver_offsets.h` can cause invalid kernel-memory access or data corruption, and
a mismatched hook ABI can panic or bootloop the kernel. The `.ko` avoids the
offset table but can still fail to register a probe. Therefore:

- **Every offset and every hook must pass the QEMU KPM harness first**
  (`../test/run-kpm.sh` — patches a KernelPatch kernel, boots it, runs the
  A/B vector assertions: target UID sees nothing, non-target sees `vpn0`, no
  panic). This is a repeatable pre-merge regression gate, not a substitute for
  testing a particular vendor kernel and device configuration.
- Test with ephemeral **Load** (lost on reboot) before **Embed**.
- Patch the **inactive A/B slot** so a bad build falls back to the
  unpatched kernel.

## Validation and support boundary

KPM installs ten base hooks and the optional filesystem-path group. Starting
at Linux 5.3 it also tries to intercept interface binding before socket state
changes. This is a KPM policy threshold. Upstream Linux relaxed the permission
check for the first bind in [5.7](https://github.com/torvalds/linux/blob/v5.7/net/core/sock.c#L535-L550).
On kernels below 5.3 KPM relies on the kernel's own permission check. The bind
probe checks socket state from another UID. The 4.x TUN tests require the
same permission denial on both interfaces in both boots. On 5.4 the first
bind can succeed on some kernels. A permission denial only counts when the
paired controls confirm it and both boots leave the socket unbound.

CI builds one relocatable `.kpm`, embeds it with KernelPatch, and boots these
reference images:

| Reference image | Source/build path |
|---|---|
| android9-4.4 | pinned AOSP common `deprecated/android-4.4-p`, Cuttlefish config |
| android10-4.9 | pinned AOSP common `deprecated/android-4.9-q`, Cuttlefish config |
| android10-4.14 | pinned AOSP common `deprecated/android-4.14-q`, Cuttlefish config |
| android10-4.19 | pinned AOSP common `deprecated/android-4.19-q`, Cuttlefish config |
| android11-5.4 | pinned AOSP common source, GKI config |
| android12-5.10 | Android DDK GKI |
| android13-5.10 | Android DDK GKI |
| android13-5.15 | Android DDK GKI |
| android14-5.15 | Android DDK GKI |
| android14-6.1 | Android DDK GKI |
| android15-6.6 | Android DDK GKI |
| android16-6.12 | Android DDK GKI |

For each image, the harness runs target/non-target A/B checks for interface,
address, route, policy-rule, ioctl, socket-bind, and filesystem-path behavior
and checks for a kernel panic. The field offsets in `kver_offsets.h` and the
versioned `struct file::f_path` references come from the corresponding kernel
sources and are accepted only after this harness passes. The optional
[vendor kernel regressions](../test/README.md#vendor-kernel-regressions)
rebuild the three additional layouts below and run the full and paired TUN
checks on each.

On the four 5.10 and 5.15 GKI references, the [ABI probe](../test/abi/abi-probe.c)
places `inet6_ifaddr.idev` at 216. Android KABI reserves contribute to the
136-byte `dad_work` at offset 80. The paired TUN check reads IPv6 addresses
directly through netlink. A successful `getifaddrs` test alone missed the
wrong layout. The same run checks binding to a long ordinary interface name.
Short names alone missed the fixed-length copy on three of the four builds.

Linux 4.14.186 has a second tested layout for the
[camellian Android 13 sources](https://github.com/MiCode/Xiaomi_Kernel_OpenSource/tree/f4e416aea06c81f1e661d0524c0554f0538d11cb).
This build combines batch RX, bridge netfilter and Clang CFI. KPM requires
the matching kernel version and the batch RX, RTNL trace, CFI and conntrack
symbols before using its packet and IPv6 offsets. The IPv4 address count
requires a unique matching device layout. Both the AOSP reference and the
vendor network code were exercised in ARM64 QEMU.

Linux 4.19 has two tested network layouts. The AOSP reference uses the older
route arguments. The [LineageOS MT6785 tree](https://github.com/LineageOS/android_kernel_xiaomi_mt6785/tree/f97aad3ac38091d7e18adcdf822b0e5d3082a43a)
backports nexthops and `fib_rt_info`. Both report the same packed kernel
version. KPM checks the IPv4 and IPv6 nexthop helpers together with
`fib_dump_info_fnhe` and `copy_from_kernel_nofault` before selecting the
backport layout. A partial nexthop match stops activation before registration.
The host test covers both layouts and mixed markers. The backport was also
tested locally in ARM64 QEMU with its original network code and QEMU platform
drivers. Use `VPNHIDE_QEMU_NATIVE_FIXTURE_MODE=twin` to check IPv6 addresses
and ordinary routes alongside the full suite.

On Linux 5.4, the [OnePlus SM8350 sources](https://github.com/OnePlusOSS/android_kernel_oneplus_sm8350/tree/21e927b4f4c13414a8bfc8d9b8ed20a1cdc2efa0)
add a field to `work_struct` for Scheduler Assist. KPM selects the extended
layout only when both `system_ux_wq` and the [`is_uxwork` accessor](https://github.com/OnePlusOSS/android_kernel_modules_and_devicetree_oneplus_sm8350/blob/4272b551d556300601d90087be7577dab65d0351/vendor/oplus/kernel/oplus_performance/sched_assist/sched_assist_workqueue.c)
are present. The TUN pair checks direct IPv6 netlink enumeration, even when
`getifaddrs` alone reports no VPN interface.

On ARM64 Cuttlefish with `6.12.74-android16-6`, a separate `RTM_GETADDR` probe
compared the exact IPv6 bytes of a temporary TUN address. The corrected
`inet6_ifaddr.idev` offset hides the address from the configured UID for both
libc and direct syscall collection. The control UID still sees the TUN address,
and both UIDs see `::1`.

This matrix validates those reference kernel configurations under QEMU. Vendor
trees can change structure layouts, compiler-generated symbols, configs, or CFI
behavior without changing the reported kernel version. Therefore the version
selector is a compatibility policy, not certification of every device in that
range. Test a specific device with an ephemeral KPM load before embedding it.

The KernelPatch submodule makes `make -C kmod kpm` reproducible without an
external checkout. `kmod/kpm/build.py` packages the same artifact as
`vpnhide-kpm.zip`; CI uses those repository entry points.

## Credits

- [soranerai](https://github.com/soranerai/vpnhide) — earlier KPM prototype
  referenced during the initial backend design.
- [cyberc3dr](https://github.com/cyberc3dr/vpnhide-driver) — earlier in-tree
  kernel implementation referenced during the initial backend design.
- [bmax121/KernelPatch](https://github.com/bmax121/KernelPatch) and
  [KernelSU-Next/KPatch-Next](https://github.com/KernelSU-Next/KPatch-Next) —
  KernelPatch runtimes and module APIs used by this backend.

## Diagnostic coverage

Core uses the same [TUN twin](../../docs/diagnostics.md) as the other kernel
backends. The KPM harness also accepts `VPNHIDE_QEMU_NATIVE_FIXTURE_MODE=twin`
with `VPNHIDE_NATIVE_FIXTURE_BIN` set to the Core fixture oracle. The baseline
and protected boots verify leakage and concealment respectively, including
IPv6 RTM_GETADDR. Both boots still run the standard vector suite.
On the 6.12.74 Cuttlefish kernel, the earlier four hooks installed successfully
even when access and directory listing checks exposed the fixture. With the
6.12 entry points the two-boot test passed on that image and the 6.12.89
reference kernel under Linux ARM64 QEMU. The equivalent test on Android
also requires an active Core and an appropriate KPM runtime.
