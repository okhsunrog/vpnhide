# Updating the app and modules

VPN Hide uses the APK and one full **VPN Hide Core** ZIP. Core contains the
native payloads and selects the applicable backend. Use compatible artifacts from
the [same official release](https://github.com/okhsunrog/vpnhide/releases).

If you already use the Zygisk component managed by Core, check
[its update instructions](zygisk-install.md) first. This build can refuse
a manual Core-only replacement. Keep the existing installation if that happens.

## How to update

The Dashboard compares the APK and the running Core separately. A release
can include an unchanged file. Update the component shown in the notice.
When both are needed, open the release and install both files. Optional
background checks only send notifications. They never install an update.

- Install the newer APK over the old one.
- For a Core update, install the **full Core ZIP** through your root manager's
  Modules screen, then reboot to activate the staged replacement.
- Follow the Dashboard's compatibility and running-version information.

A compatible client/UI APK update does not itself require reinstalling Core.
Do not download a separate kmod, KPM or Zygisk ZIP or choose a GKI payload manually.

## Upgrading from 1.x

Install the new APK over the existing app. Install the full Core ZIP in
the root manager and reboot. Leave the old modules in place during installation.

- With a compatible kernel backend, Core prepares the replacement automatically
  after it starts. Ports is included in Core.
- If you used the standalone Zygisk module, open VPN Hide and choose whether
  to keep Zygisk or switch to an available kernel backend. If you closed the
  dialog, use **Settings → Native backend**.
- When the app asks for another restart, reboot once more. The root manager
  removes the old modules and Core applies the saved rules. Check the Dashboard
  after startup. The first boot can still have the old modules loaded.

Core also reads settings from releases before 1.0. If the old files contain
rules it could not import, review them in **Settings**. Do not discard them
until you have checked your saved apps.

## Version-mismatch warnings

The APK and Core can have different version numbers. If they connect, that
difference alone requires no action. Tap Core on the Dashboard to see the
running version. The installed version can differ while an update is pending.

If the app cannot connect because the protocols differ, open the latest
release and install the APK and full Core ZIP together. If you are testing a
development build, use the ZIP supplied with that APK. The public release
may use a different protocol.

A change to Core's RPC or journal version alone does not require rebuilding
a kernel with Built-in.

## It stopped working right after a system update

A kernel update can change module compatibility or LSPosed scope. Core derives
kernel candidates from its verified catalog. Keep the reported failure and see
[It stopped working after an update](broke-after-update.md); do not try arbitrary
backend archives.

## When to restart after updating the APK

Restart when the update changes the LSPosed hooks loaded in `system_server`.
If the last current self-test confirms that the hooks match the APK, VPN Hide
will not ask you to restart just because the app version changed. If the app
cannot confirm a match, it checks the full version numbers. Restarting alone
cannot update Core.

A self-built Built-in integration is kernel code: replacing the APK or Core ZIP
does not replace that integration.

## Updating through the app

With a current compatible Core connection and an authenticated target embedded
in the APK, the Dashboard offers **Choose Core update ZIP**. Select the matching
full Core ZIP. Core checks the signature, exact package and staged result before
reporting that a restart is needed. You decide when to reboot; the app never
reboots the phone automatically. A prepared update is not yet the running Core.
If confirmation is lost, check the same update's status instead of starting
another installation. Unconfigured developer builds do not offer this action.

Without Core or with incompatible APK/Core RPC versions, use the root manager's
Modules screen as described above; the app has no su installer. The unified
missing-Core bootstrap/handoff is still being implemented.
