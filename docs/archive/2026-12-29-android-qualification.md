# Android upgrades and backend checks · 28–29 December 2026

Historical test record for the RPC53 development series following `24ec8984`
and the [RPC55 removal trials](#reset-and-removal).
Use the [roadmap](../../ROADMAP.md) for current work. Results apply to the
specific builds and devices below. Some tests used intermediate local builds
of the changes pinned here. They do not qualify a later release artifact.

## Upgrades from released versions

Pixel 7 Pro, Android 17, 6.1.172 and KernelSU Next 3.4.2. Each starting APK
was installed from the corresponding GitHub release with its original ID and
signing identity. Ports and the standalone Native module ran before migration.
The original combined Core could preserve policy bytes yet refuse activation
with an unresolved standalone owner. See the [migration change](https://github.com/okhsunrog/vpnhide/commit/6c893798).

| Starting point | Transition | Observed after restart |
|---|---|---|
| 1.3.1 kmod | ZIP first, automatic replacement. Interrupted the Core worker while retirement was pending. | Only Core remained. Same package settings and both firewall families. Three 22/22 runs. |
| 1.3.1 Zygisk | APK first. Chose kmod in the upgrade prompt. | No retirement before consent. Only Core remained. Same settings and firewall, two 22/22 runs. |
| 1.3.1 Zygisk | Kept Zygisk, interrupted the worker before the requested restart. | No competing activation in the old boot. Zygisk confirmed on restart, 20 applicable checks passed. |
| 1.0.0 Zygisk | ZIP and reboot before installing the new APK. Kept Zygisk. | Both firewall families and package settings matched. Two 20/20 runs. |
| 0.7.1 Zygisk | Imported separate role files and kept Zygisk. Repeated from a clean starting point. | All five roles retained. The offer appeared after startup dialogs. Two 20/20 runs. |

Twenty means the two optional interface-path checks were disabled. An unfinished
transition could still show a measured leak before the requested restart.
In a separate 0.7.1 trial, removing the last user target and restarting the
worker twice no longer re-imported the old files. Startup could still accept a
first late legacy source while only the bootstrap target existed.

## Provider differences

Pixel 7 Pro, Android 17, KernelSU Next 3.4.2 and Vector 2.2. With Zygisk Next
1.5.3 (880), reverting the [library identity fix](https://github.com/okhsunrog/vpnhide/commit/8f08c9e6)
reproduced 9/22. Reapplying it restored 22/22 twice with the same settings.
NeoZygisk 2.4 also passed.

ReZygisk 1.0.0 (515) still produced 9/22. A separate control did not receive
app callbacks on this phone. Its Android 17 method signatures differed from
the released provider's table. The [upstream change](https://github.com/PerformanC/ReZygisk/commit/946708e0337166fb80b7a9523c6b8392e1fd78c5)
and [build 562](https://github.com/PerformanC/ReZygisk/actions/runs/48936198513)
provided a useful comparison. The newer build passed twice after removing the
control. With the [setup messages](https://github.com/okhsunrog/vpnhide/commit/2b26f65e)
the 515 trial showed both the leak and unconfirmed Zygisk startup on the
dashboard, bridge and exported report. Switching back to NeoZygisk restored
two 22/22 runs and cleared the issue. A missing startup confirmation by
itself does not identify a faulty provider.

## Android ARM64 QEMU

Cuttlefish, QEMU TCG, Android 17, 6.12.74-android16-6, SELinux enforcing.

- KernelSU Next with KPatch-Next and the [KPM path fixes](https://github.com/okhsunrog/vpnhide/commit/090e7c95)
  achieved 22/22 in four consecutive completed runs with both optional checks.
- On APatch 11307 a ZIP-first boot without the APK subsequently bound the
  socket to the installed app. Before the [policy syntax fix](https://github.com/okhsunrog/vpnhide/commit/81eb6f7c)
  the app lacked permission to connect. The manager rejected semicolons on
  the existing rules. Removing them restored communication without adding
  privileges. The trusted credential passed a greeting but failed to list
  KPMs. The test guest's own SuperKey allowed enumeration and Auto activated
  kmod in the same boot.
- On APatch with NeoZygisk 2.4, SELinux denied Zygote access to the provider's
  module files in memory. Both Vector and VPN Hide lacked working callbacks.
  With Zygisk Next 880, Vector initially tried a superseded APK path at
  system-server startup. After refreshing the module and scope and rebooting,
  Zygisk passed 22/22 three times. Direct exit to KPM passed 22/22 three times.
  Returning to Auto and updating the full Core ZIP retained KPM across reboot
  and produced another three consecutive 22/22 results.

Several early runs under TCG failed to start the worker in time or lacked
Java control observations. One warmup after the update yielded 21/22. The
counts above describe successful series once the guests settled. Android's
automatic bug-report collection was stopped during guest trials to reduce
contention. No check was changed to accept missing observations.

## Builtin takeover

Pixel 8 Pro, Android 17, KernelSU Next, 6.1.172. Built a second image from the
same source tree in isolation with VPN Hide disabled. Kernel configs differed
only in VPN Hide options. Module.symvers was identical. Used temporary boot
for this image. The persistent boot partition retained its original digest.
Verified the running images independently by GNU build ID.

Auto adopted Builtin, loaded kmod on the temporary kernel, and adopted Builtin
again after ordinary reboot. Two 22/22 runs passed at each stage. In a second
cycle an explicit kmod choice on the temporary kernel survived as the saved
preference under BuiltinOverride. The normal kernel reported backend 0x4,
with no vpnhide_kmod in the module list. Two more runs passed. Restored Auto.
The canonical configuration digest was unchanged.

## Reports and app profiles

On Pixel 7 Pro, opening a verbose report used to invalidate the current
self-test twice, once per logging change. With [the correction](https://github.com/okhsunrog/vpnhide/commit/9241ed0b),
three exports kept the same current 22/22 run. All contained the Java manifest.
Only the explicitly opted-in report included the full installed package and
profile sections. Reopening the sheet cleared consent.

With a disposable managed profile, the same package installed for both users
appeared once with both profile IDs. Ports had rules for both UIDs in IPv4
and IPv6. Removing one copy and waiting for the normal observer removed only
that UID. After uninstalling the last copy, a reinstall assigned a different
UID and restored the rules without a Save. Stopping the work profile still
allowed enumeration on this phone. Host tests separately exercise partial and
failed profile reads. This does not establish behavior on Samsung Secure Folder.

## Reset and removal

The [1.3.1 dialog](https://github.com/okhsunrog/vpnhide/blob/v1.3.1/lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/FullResetDialog.kt)
waited for standalone modules and kernel hooks to disappear. The 2.0 app
now keeps Core available through the [last write](../core-module-lifecycle.md#disable-and-removal).
These were local debug APKs and complete manager ZIPs. No `uninstall.sh`
or automatic reboot was used.

### Pixel 7 Pro

Android 17, KernelSU Next 3.4.2, KPatch-Next, NeoZygisk 2.4 and Vector 2.2.
The settings dialogs performed the actions. The bridge, Core client, manager
list, package inventory and both firewall tables provided separate observations.

- With `e31dbc56`, cancelling either destructive dialog left the configuration
  unchanged. Resetting appearance cleared a theme override and the animation
  setting, preserving the active bridge and the same 22/22 result.
- Resetting rules cleared the test app, its two IPv4 and two IPv6 rules, the
  name matcher and the optional path setting. KPM stayed selected. Both before
  and after reboot all 20 applicable checks passed. With `1c63d8bd` the
  confirmation explained the pending reboot when path hiding was still live.
- Removing only Core in KernelSU preserved the configuration and journal
  byte-for-byte across reboot. Reinstalling the ZIP restored all four rules
  and the original test roles without a Save.
- That reinstall also reproduced a failed final cleanup. A historical Zygisk
  grant referred to the old installation. No activation file existed in the
  replacement. `1c63d8bd` stopped trying to revoke that missing grant.
  A host test separately rejects an unknown file before erasing settings.
- A late read recreated an empty KPM lock four milliseconds after the module
  was marked. `226f55b5` excludes concurrent reads during final cleanup.
  On `3f676406` a running self-test disabled confirmation and finishing it
  re-enabled the button without performing any removal.
- With `3f676406`, both active KPM and active Zygisk passed 22/22 before
  explicit removal. The Zygisk grant disappeared before reboot. Cancelling
  Android's APK prompt on KPM did not recover the erased rules. Confirming
  the prompt and rebooting removed the app, Core, private data, KPM lock
  and Ports chains in each case. Other modules and the test app remained.
- With kmod, cancelling the already requested removal in KernelSU kept
  the module. On the next boot the managed target returned with no old
  user roles or Ports rules. This differs from cancelling the initial
  confirmation in VPN Hide before erasure.
- On one early kmod read after a clean install, the live owner was known
  but delivery was unavailable despite 20 passing rows. A subsequent edit
  re-established delivery. On a follow-up clean install, after cancelling
  removal in the manager and on one subsequent reboot, all three 101-second
  subscriptions reported `SetupReady` throughout. The original transition
  was not captured.

### Root managers in Android QEMU

Two isolated Android 17 ARM64 Cuttlefish guests used QEMU TCG and enforcing
SELinux. Each had a separate control module and a test app. The RPC55 client
used the regular local socket. The final requests ran under the APK UID
using `run-as`. These runs tested the manager's module handling. The system
uninstall dialog was tested on the physical Pixel.

| Scenario | Observed result |
| --- | --- |
| Unpromoted Core update on KernelSU Next, Magisk and APatch | `PendingUpdate`, unchanged configuration and no removal marker |
| Magisk 31.1 after upgrade | Old boots had created the intermediate data directory with mode 0777 under root-only 0700. `1c63d8bd` accepted this layout. The executable and its directory still had to match. |
| APatch 11307 with KPM | A request during a running test returned Busy and preserved the settings and temporary guest key. A subsequent idle request erased both. Only Core had the removal flag. |
| Fresh installation of `3f676406` on both managers | Both data directories used 0700. Removal completed with kmod on Magisk and unavailable Native on APatch without a saved key. After reboot the APK, module, rules, credentials and private state were absent. The neighboring module and test app survived. |

The guests had no Java hook provider in these trials. Some initial self-tests
timed out starting their Android worker under TCG. No diagnostic pass is
inferred from the removal results. The earlier Pixel 8 Pro test covered
manager removal with Builtin, separate from the RPC55 UI tests.
