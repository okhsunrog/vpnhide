# Pause, reset and uninstall

## Pause hiding for an app

Clear its roles in **Hiding**, Save successfully, then force-stop and reopen it.
This also clears in-process Zygisk hooks on the next launch. Merely disabling a
module in the root manager does not remove already loaded hooks; reboot when
changing the installation/enabled state. Save a [backup](config-backup.md) first
if you want to restore your selection later.

## Reset settings without uninstalling

Choose an action under **Settings → Reset**.

- **Reset interface** restores the system language, default appearance, animations,
  vibration and role labels. It preserves hiding rules,
  update consent and developer settings.
- **Reset hiding settings** clears app selections, hidden apps, exceptions,
  per-app overrides and Ports rules, including settings for uninstalled apps.
  Optional protection and auto-hide return to their defaults.
  VPN Hide keeps its self-test roles. Auto-hide may find VPN
  clients again. Your backend choice, KPM key and logging settings stay in place.
  Restart the affected apps. If Core reports that path hiding is pending
  deactivation, reboot the device when convenient.

## Remove the installation and leftover files

1. To keep a copy, [export your settings](config-backup.md) before erasing them.
2. Leave Core installed and running. Open **Settings → Reset → Remove VPN Hide**.
   If the self-test is running, wait for it to finish or cancel.
3. Confirm **Erase data and remove Core**. This permanently clears rules, saved
   credentials and Core data. Cancelling the next step cannot restore them.
4. Once Core confirms the removal request, choose **Uninstall app** and
   confirm in Android. Android removes the local app data with the app.
5. Reboot. The root manager finishes removing Core. Previously loaded hooks
   can remain active until the restart.

If the result is uncertain, check **VPN Hide Core** in the root manager before
taking further action. If an update is pending, finish it first. If Core is
missing, reinstall the compatible full ZIP and reboot to perform the cleanup.

**Reinstalling for repair**. Removing only Core through the root manager
preserves your rules and saved key. Removing just the APK also leaves Core data.
Your exported files, other modules and kernel stay in place.

## Self-built Built-in kernels

The driver remains part of the kernel. After a reboot without Core, it has no
VPN Hide rules. You can keep the installed kernel.
