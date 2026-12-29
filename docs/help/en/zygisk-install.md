# Switch to or from Zygisk

[Install the APK and the full Core ZIP](first-install.md) once. Both Zygisk
libraries are included. Switching the Native backend takes a device restart.
You can leave the ZIP and the other modules in your root manager alone.

## When to use Zygisk

Prefer a compatible kernel backend. The Zygisk backend runs libc hooks inside
selected apps. Games and banking apps can detect injected code, and direct
system calls can bypass these hooks. A compatible Zygisk provider must already
be running. Keep it enabled for the Java layer, including when using kmod,
KPM or Builtin.

## Switch backends

1. Open **Settings → Native backend (advanced)**.
2. Select **Zygisk** and confirm the injection warning. Auto never selects
   Zygisk on its own.
3. Tap **Save**, restart the device and check the Dashboard. Until the restart
   the current backend can still be running.

To leave Zygisk, choose **Auto**, **kmod** or **KPM** on the same screen,
save and restart. To return specifically to KPM, choose it directly. Core
checks the chosen backend before making the change. Auto lets you leave even
if there is no compatible alternative. In that case Native protection will
be unavailable. The provider and other modules stay in place.

After editing the rules for an app, force-stop and reopen that app so its
new processes receive the change.

## Updates and recovery

On the Dashboard, **Java** and **Core** show the results of their respective
checks. Tap **Core** to see whether Zygisk reported installing hooks in the
test process. If the test detects a VPN and the report is missing, check the
provider. A missing report alone does not mean that the VPN is visible.

If Core cannot confirm loading, check that your Zygisk provider is enabled
and supports your Android version. A module can appear in the provider's
list even when it never loads in an app. Check Java on the Dashboard too.
After a provider update, restart the device. If the problem persists,
[collect a report](collect-report.md). The message alone cannot identify a faulty provider.

Install an updated full Core ZIP through your root manager. Core prepares
the new libraries if you selected Zygisk. Restart the device. If you disabled
the Zygisk provider in Magisk and Core became unavailable, restore the
provider and restart first. If an update or migration is refused, keep the
existing installation and check the message in the app.
