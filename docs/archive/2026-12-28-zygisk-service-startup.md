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

## What remains open

These observations distinguish service startup, publication of the files
and proof of a working loader. A layout which adds the top-level directory
to Core still needs a way to restore service after loss of the global
provider on Magisk. The other open cases include APatch, actual libraries
in a combined module, updates, interrupted installs and mixed-ABI devices.
