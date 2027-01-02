# First install

Install the VPN Hide APK and **one full Core ZIP from the same release/build**.
Core contains the native alternatives and Ports. Java/Apps coverage also needs
LSPosed or a compatible implementation. Check
[Requirements and compatibility](requirements.md).

**Prefer a compatible kernel backend.** Zygisk hooks run inside app processes;
banking, anti-fraud and other protected apps may detect the provider or injected
code and refuse to work. Zygisk is a fallback with reduced coverage, not the
recommended starting point. A kernel backend does not guarantee invisibility or
hide an installed Zygisk provider or root. Direct syscalls can bypass libc hooks.

## Steps

1. **Install the app** from the paired distribution.
2. Tap **Install Core**. If asked, choose your active root manager.
   Confirm there and leave Core enabled. This default method needs no root
   grant for VPN Hide. To install directly, tap the method above the button,
   choose **Directly with root**, grant VPN Hide root access in your manager
   and tap **Install Core with root**. If necessary, install the full
   `vpnhide-core.zip` from the release in the manager's Modules screen.
3. **Let Core select Native.** The universal ZIP includes the payloads; see
   [backend selection](choosing-native.md) and [KPM requirements](kpm-install.md).
4. **Enable the Java layer** in LSPosed / Vector and add **System Framework** to
   VPN Hide's scope.
5. **Ports is optional:** assign its role to apps later; it is included in Core.
6. **Reboot and unlock** to complete installation.

VPN Hide can send Core to KernelSU, KernelSU Next, KowSU, SukiSU-Nova, BakaSU,
Magisk (31.1 or later), APatch and FolkPatch. If the manager opens without
asking you to confirm, check that it manages root on this device. You can
also open the ZIP from its **Modules** screen. Wait for a successful
installation before rebooting.

For an upgrade, retain configuration and the working installation until the
replacement is prepared and verified. Follow Core's migration guidance for old
separate modules.

## Check it worked

Open the Dashboard and review Core readiness and retained diagnostics. These do
not depend on an external VPN being enabled or this APK being routed through it.
Pending, failed or incomplete evidence is not a successful protection result.
Then follow [Your first app](first-setup.md), choose roles and tap **Save**.

## Official downloads

Use the paired APK and full `vpnhide-core.zip` from
[project releases](https://github.com/okhsunrog/vpnhide/releases) or the supplied
matching build. The daemon-only base archive is an internal build input, not the
complete installer.
