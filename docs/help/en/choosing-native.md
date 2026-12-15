# Which native backend to use

Native hiding covers detection below the Java framework, including libc, direct
syscalls, netlink and `/proc/net`. Install the app and the **full `vpnhide-core.zip`
from the same build**. Core includes the backend payloads and selects a compatible
implementation automatically.

**Prefer a compatible kernel backend.** Zygisk hooks run inside app processes;
banking, anti-fraud and other protected apps may detect the provider or injected
code and refuse to work. Zygisk is a last-resort alternative with reduced coverage, not the
recommended starting point. A kernel backend does not guarantee invisibility or
hide an installed Zygisk provider or root. Direct syscalls can bypass libc hooks.

## The choices

- **Built-in:** Core uses a compatible VPN Hide driver already integrated into
  your kernel. Installing Core does not add this driver to a stock kernel.
- **Kernel module (Kmod):** Core selects a compatible bundled `.ko` using kernel
  evidence. See [the kernel-module guide](kmod-install.md).
- **KPM:** a bundled kernel backend requiring a working authenticated KernelPatch
  runtime. See [KPM requirements](kpm-install.md).
- **Zygisk:** a bundled userspace alternative requiring a compatible Zygisk provider.
  Direct syscalls can bypass libc hooks. See [Zygisk requirements](zygisk-install.md).

Java/LSPosed and Native cover different paths. The Apps role needs Java/LSPosed;
Ports is part of Core. See [Detection vectors](detection-vectors.md).

## Keep one native backend

Core keeps native backends mutually exclusive. All alternatives inside the
universal Core ZIP belong together; their presence is not a conflict. Old separate
VPN Hide modules or an independently loaded backend may need migration. Follow
Core's recovery guidance and keep your configuration and working installation
until the replacement is prepared and verified. Do not load kernel payloads by hand.

## Let the Dashboard pick

Core makes the selection; the Dashboard shows selection, application and retained
diagnostic evidence. Missing compatibility or incomplete coverage remains visible.
A backend being present is not proof that protection works. See
[Installed but not active](module-not-active.md).

## Advanced kernel choice

In **Settings → Native backend (advanced)**, choose Auto, Kmod, KPM or Zygisk
and tap **Save**. Core checks that the choice can handle your settings. An
accepted change of backend takes effect after you restart the device yourself.

A compatible Built-in driver is part of the current kernel. Core uses it
automatically. If you had selected a different backend, the app shows that
Built-in is active and keeps your choice for a later kernel. You can clear the
saved preference by choosing Auto.

After Built-in, Auto keeps the previous Kmod or KPM backend if it still works
with the current kernel and settings. For a fresh selection, Auto prefers
Kmod and considers KPM only when its required runtime is already set up.
If Auto can confirm that a failed attempt left nothing running, it can try
the other compatible kernel backend once. If the result is uncertain, Core stops.
Manual choices stay fixed.

Zygisk requires
explicit confirmation of its injection and detection risks. Preparing its
files does not confirm protection. You can decline a migration offer and
keep the current Zygisk setup.
