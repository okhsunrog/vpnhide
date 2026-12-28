# Managed Zygisk runtime on Android 17

Device evidence from 28 December 2026. The [service experiment](2026-12-28-zygisk-service-startup.md)
checks whether the manager starts Core. This experiment checks whether a
managed runtime works as the selected Native backend. The packaging decision
in [0007](../rfcs/0007-native-lifecycle.md#zygisk-packaging-experiment) remains open.

## KernelSU Next 3.4.2

Cuttlefish ARM64 under TCG used Android 17, a 64-bit zygote, KPatch-Next,
Vector 2.2 and the full Core ZIP. The installed ZIPs carried both ARM libraries.
Only the 64-bit process ran. Each provider change used the manager and an
intermediate boot without a provider. The service remained available and the
saved settings digest was unchanged. The ARM64 Core at `ff4deff6` and APKs
at `ff4deff6` and `1118fc87` spoke RPC 53. Both optional path checks were on.

| Provider | Native status | Automatic self-test |
| --- | --- | --- |
| NeoZygisk 2.4, build 289 | Selected and published with matching readback | 21 of 22, one leak in the ioctl address row |
| None, Vector still enabled | No confirmed loader | Only Ports verified |
| Zygisk Next 1.5.3, build 880 | No confirmed loader on two boots | Eight Java groups and Ports verified |
| ReZygisk 1.0.0, build 515 | No confirmed loader | Eight Java groups and Ports verified |

Without a confirmed loader, the test recorded nine exposed rows. These are
results from an inactive Native layer. For Zygisk Next and ReZygisk a separate
trace of the Core worker's accepted connections saw the regular app RPC,
but no connection to its loader socket in that test window. That observation
does not determine which earlier step failed. The first Zygisk Next boot
under host load also produced one zygote crash. No equivalent new crash
report appeared on the second boot, and the loader was still unconfirmed.

Restoring NeoZygisk 2.4 in the same guest restored activation without
reinstalling either VPN Hide module or reselecting Zygisk. All three normal
runs returned 21/22. In the positive control the same trace saw both the
app connection and a separate connection to the loader listener. Instrumented
sessions changed some Ports results and are excluded from normal timings.
The APK at `1118fc87` reported `setup_ready` and the independent ioctl leak
together, with no requirement to survey all app processes.

On NeoZygisk the libc address list passed, but the size query reported more
records than appeared in the list. The [1.3.1 enumeration](https://github.com/okhsunrog/vpnhide/blob/v1.3.1/crates/checks/src/lib.rs#L253-L281)
checked the names in the returned entries. The newer size check is independent.
The direct system call remains outside Zygisk's expected coverage. Android
denied access on five other surfaces with matching controls. See the
[collector contract](../diagnostics.md#implemented-scope-and-remaining-implementation).

## Startup, recovery and update

The managed transition from KPM to Zygisk initially exposed an ownership
conflict with Core's own recipient. After the inventory fix, boot qualification
also exposed a service startup race. A controlled missing-service test used
the manager's selected runtime and the app's own diagnostic component.
Restoring that component and issuing one Repair confirmed both Native and
Ports in the same Core epoch without replacing the ZIP.

In the isolated guest, Core accepted signed replacements using a dedicated
test key. Updating from `8898553a` to `dd12dd9c` replaced both libraries and
preserved the saved policy. While updating from `9df3a4a8` to `ff4deff6`, the
client lost the reply after submission. Another client observed the same
operation in progress and then pending restart. After reboot Core confirmed
the new version. No installer request was repeated. The ordinary developer
build has no update key.

The first Java reply arrived 1345 ms after publication on a cold boot,
beyond the original 800 ms wait. With the fix, a 1588 ms first response was
accepted within the same 25-second lease and all eight Java rows passed.
One of the following four runs did not immediately establish route cleanup.
The next run was admitted after rechecking, with no manual deletion.

## Returning to Auto

The running Zygisk process kept its current policy until reboot. Core staged
an inert replacement through KernelSU Next. On the next boot the managed
directory contained only `module.prop` and `vpnhide-withdrawal.json`. The
staging directory was absent. Auto selected KPM and confirmed its policy,
with neither an active Zygisk library nor a current grant.

Installing the ordinary full ZIP at `1118fc87` manually through KernelSU Next
then failed at `install-handoff`. The old Core, saved settings and KPM were
intact, with no pending installation or held operation. The installer
[requires paired authorization](../../crates/core-daemon/src/maintenance/zygisk_projection/install.rs)
for a changed source while a managed runtime directory exists, including
this inert one. A past successful update cannot authorize another ZIP.
This is an open manual upgrade problem even for a user who left Zygisk.

## Optional interface paths on KPM

The first run after the switch recorded a worker start timeout and two
exposed rows. Two subsequent runs finished with 20 of 22 groups verified.
The test could enumerate the interface in three directories and check its
existence with `access` there, through both libc and direct system calls.
The corresponding stat and directory-open measurements passed.

On Linux ARM64 QEMU, the same 6.12.74 Android kernel image and the same KPM
payload reproduced the two failures with the twin enabled. The experiment
also reproduced them with the ordinary developer ZIP's KPM. An Alpine init
script supplied device nodes and a dummy Ethernet device on the stock GKI.
The independent standard suite rejected `sysfs_readdir` on this image.
Both payloads passed the twin and 40 standard vectors on the reference
6.12.89 build. The failure therefore reproduces without Android userspace,
Vector or a particular Java probe. These two builds alone cannot distinguish
kernel source, configuration and compiler effects. The Pixel 7 Pro
[results on 6.1](2026-12-28-android-network-self-test.md) are separate.

## Magisk 31.1 on ARM64

Installed the ordinary `1118fc87` ZIP on a fresh Cuttlefish guest with
Magisk's built-in Zygisk enabled, then rebooted before installing the APK.
No other provider, Vector or KPM runtime was installed. The supervisor and
worker were running before APK installation. After installation the worker
accepted RPC 53 from the app UID in the same boot and epoch. The stock
6.12.74 kernel rejected the bundled kmod with a `module_layout` mismatch.
Auto reported Native unavailable and offered Zygisk.

Selecting Zygisk staged two libraries matching the ZIP, but Core returned
`ReadbackUnknown` and retained a hold. Magisk had created two root-owned
directories with mode 0777 under `/data/adb` (0700). These were the
`modules_update` parent and the active placeholder containing only
`module.prop` and an empty `update` marker. The staged runtime directory and
library directory were 0755. Files were 0644. The manager inventory rejects
writable parents or entries, and the projection reader separately rejects
the writable placeholder.

Two independent modules containing only a manifest reproduced the same
directory modes with caller umasks 0000 and 0022. The manager daemon itself
reported umask 0000. Merely changing the launching process's umask does not
solve the problem. The guest was stopped with the original uncertain result
intact. No directory permissions were changed to unblock it.
