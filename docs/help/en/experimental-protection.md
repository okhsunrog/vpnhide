# Experimental protection (filesystem paths)

VPN path hiding is **off by default**. The two folder checks appear
only when you enable it. You can leave it off unless you need this protection.

Android stores information about network interfaces in folders. An app may
find the name of a VPN interface there even without a list of active networks.

- **Listing interface folders** checks whether the name appears when listing
  folders under `/sys/class/net` and `/proc/sys/net`.
- **Opening interface folders** checks whether an app that knows the name
  can find or open the folder directly.

With this feature off, the test skips these two methods. This does not
invalidate the other results.

## You almost certainly don't need it

If an app looks for the VPN in these folders, go to
**Settings → Experimental protection → Hide VPN filesystem paths**.
Kernel-level path checks may slow down file operations across the device,
which is why they are off by default.

## What it requires and how it behaves

- **kmod and KPM** require a phone reboot. If the folders are the only
  signal detected while activation is pending, diagnostics prompts you
  to restart the phone. Core repeats the test automatically. Other detected
  signals still appear in red.
- **Builtin** applies the setting to selected apps when the kernel supports
  path hiding. An APK update cannot add that capability to the kernel.
- **Zygisk** applies the setting when an app starts. Stop and reopen any app
  that was already running.

## Detection surfaces it doesn't cover

This setting only covers filesystem information about interfaces. Zygisk
covers calls through the library. Direct system calls and other paths to the
same files can give different results. See [Detection vectors and coverage](detection-vectors.md).

## Global hooks, selected targets

The kernel handles file requests across the device. VPN Hide hides paths
only from apps selected for protection.
