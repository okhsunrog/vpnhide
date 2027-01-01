# Install the KPM backend

KPM is a kernel backend bundled inside the full Core ZIP. It requires a separate
KernelPatch runtime. Install [the paired APK and Core](first-install.md).

## It needs a KernelPatch runtime

Core must confirm an applicable runtime and authenticate it. A root-manager name
or a directory alone does not establish readiness. Core does not include or flash
a KernelPatch engine. Runtime provisioning is a separate installation operation.

## Steps

1. Confirm that your kernel and runtime are supported and ready.
2. Install the full Core ZIP and matching APK.
3. Supply a SuperKey only if Core requests it and trusted-token access is unavailable.
4. Reboot when required, unlock and review Core's result.

Core owns KPM loading and configuration. Do not extract/load an inner payload or
install a separate VPN Hide KPM ZIP alongside Core.

## SuperKey storage

Core checks which KPMs are already running before starting another backend.
APatch can answer a status request while refusing access to that list.
This can delay even kmod in Auto mode. If the app reports that the list is
unavailable, check **Settings → Security → APatch/FolkPatch SuperKey**.
If access still fails, collect a report without including the key.

If authentication needs your APatch/FolkPatch SuperKey, use **Settings → Security**.
The saved copy is root-only; clearing it removes that copy. Never include the key
in a report. See [Security and privacy](security-and-privacy.md#saved-credentials).

## Supported kernels

Support depends on validated kernel layouts and the actual runtime, not only a
version label. Unknown compatibility remains unverified. Core reports applicability
for your device and does not assume that all non-GKI kernels work.

## Why it shows 10 hooks on some kernels

An installed-hook count describes setup, not complete diagnostic coverage.
Different kernels expose different paths. Missing or unverified required checks
remain visible even when some hooks are installed.

## If it's installed but inactive

If Core detects KPM support but cannot find `kpatch`, check whether the
KPatch-Next module is installed and enabled in your root manager. Keep it
when removing the old VPN Hide modules. Core already includes VPN Hide KPM.
This message alone does not mean you need to patch the kernel again.

Check runtime authentication, kernel applicability and Core's pending/error state.
Repeated installation of the same payload does not fix unsupported offsets.
See [Installed but not active](module-not-active.md) or
[collect a report](collect-report.md).

## Where to download and how to install KPatch-Next-Module

KPM is included in Core. The KernelPatch environment is separate. Check the
[external project](https://github.com/KernelSU-Next/KPatch-Next-Module) for
supported configurations. Reinstalling Core cannot add missing kernel support.
If compatibility is unclear, [collect a report](collect-report.md) before
changing your system. Never include a SuperKey in a report.
