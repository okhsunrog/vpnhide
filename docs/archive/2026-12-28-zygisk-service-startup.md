# Zygisk directory and Core service startup on Android 17

Historical experiment, 28 December 2026. This tests one risk in
[the packaging comparison](../rfcs/0007-native-lifecycle.md#zygisk-packaging-experiment).
It does not select a release layout or qualify any Zygisk hooks.

## Method

Two harmless modules wrote the current boot ID from `service.sh` to a
module-local file. One had a top-level `zygisk/` directory containing a text
file. Neither contained an injectable library. Count only the entries for
the current boot, since the files survive restarts.

In a separate pass on Cuttlefish x86-64 under KVM, a test build of Core and
the APK at `6a0a24f4` exercised the same directory change. The APK UID opened
a real RPC 53 session after boot. The x86-64 build was for service testing
only. No x86-64 Native backend was expected. Compare the settings digest
across boots. Install only one external provider at a time, with an
intermediate boot after removing the previous one.

## Magisk 31.1, Cuttlefish x86-64

| Built-in provider | External provider | Control starts without directory | Control starts with directory | RPC with directory in Core |
| --- | --- | ---: | ---: | --- |
| Off | None | 1 | 0 | Unavailable on two boots |
| On | None | 1 | 1 | Ready |
| Off | NeoZygisk 2.4 | 1 | 1 | Ready |
| Off | Zygisk Next 1.5.3 | 1 | 1 | Ready |
| Off | ReZygisk 1.0.0 | 1 | 1 | Ready |

With no provider and no top-level directory in Core, RPC was ready. The
settings digest stayed the same. In the external-provider trials Magisk
logged that it ignored the module, yet the service ran. Checking only the
manager's own module list would have given the wrong answer.

## KernelSU Next 3.4.2, Cuttlefish ARM64

On the ReZygisk 1.0.0 guest under TCG, each control started once. Disabling
one control at a time through KernelSU stopped only the disabled service.
With the existing separate managed runtime, Core at `d984b991` staged both
ARM libraries. The hashes before reboot matched the payloads in the full
ZIP. On the next boot Core answered RPC, but the loader probe did not
confirm specialization. Withdrawing the runtime left the current files
until reboot. The next boot retained the withdrawal metadata and no active
libraries. A subsequent manual switch to KPM succeeded.

## KernelSU Next 3.4.2, Pixel 7 Pro

The Android 17 device ran Core `d984b991`, APK `6a0a24f4`, Vector 2.2 and
KPatch-Next. Native remained on KPM in Auto throughout. The two service probes
were the same as on Cuttlefish. The main module kept its normal layout.
Each change of provider family included an intermediate boot without one.

| Provider or control | Plain starts | Starts with directory | Automatic check result |
| --- | ---: | ---: | --- |
| NeoZygisk 2.3 debug | 1 | 1 | 22/22 |
| NeoZygisk 2.4 release | 1 | 1 | 22/22 |
| NeoZygisk disabled, Vector enabled | 1 | 1 | 14/22, Java unverified |
| NeoZygisk restored, plain probe disabled | 0 | 1 | 22/22 |
| Zygisk Next 1.5.3 | 1 | 1 | 22/22 |
| Zygisk Next enabled, Vector disabled | 1 | 1 | 14/14, Java outside scope |
| Vector restored | 1 | 1 | 22/22 |
| ReZygisk 1.0.0 | 1 | 1 | 22/22 |
| No provider, Vector enabled, three boots | 1 each | 1 each | 14/22 each |

Both Zygisk Next boots with Vector enabled and the ReZygisk boot each
passed ten additional full runs. The settings digest stayed constant.
After removal of the probes the original provider and 22/22 result returned.

The bridge reported an inactive Java layer when Vector itself was disabled.
With Vector configured but its provider disabled, it reported a reboot
request. Rebooting with the same missing prerequisite cannot resolve that
case. See [module troubleshooting](../help/en/module-not-active.md).

## What remains open

These observations distinguish service startup, publication of the files
and proof of a working loader. A layout which adds the top-level directory
to Core still needs a way to restore service after loss of the global
provider on Magisk. The other open cases include APatch, actual libraries
in a combined module, updates, interrupted installs and mixed-ABI devices.
