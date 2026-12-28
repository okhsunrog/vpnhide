# A module is installed but not active

## Java still asks for a reboot after restarting

Core and KPM can work even if the Java layer did not start.

1. In your root manager, check that LSPosed or Vector is enabled. If your
   version requires Zygisk, also check that built-in Zygisk or an external
   provider is enabled. This applies even when VPN Hide uses a kernel backend.
2. In LSPosed or Vector, enable VPN Hide and add **System Framework** to its scope.
3. If you changed anything, reboot and unlock the device. If everything is
   already enabled and Java is still inactive, [collect a report](collect-report.md).

## Common causes

- **Core missing or incompatible:** install the full Core ZIP and matching APK.
- After installing or updating a module, reboot if prompted.
- **KernelPatch unavailable/authentication failed:** check [KPM requirements](kpm-install.md).
- **Old separate modules or independently loaded backends:** follow migration
  guidance; retain configuration and verify the replacement before retirement.
- **Missing/corrupt payload:** use the complete paired Core installer.
- **Unsupported kernel or incomplete checks:** this is not resolved by guessing a
  GKI variant, reinstalling a separate backend ZIP or enabling an external VPN.

All alternatives bundled in Core are expected and do not conflict merely by
being present. If the issue persists, [collect a report](collect-report.md).
