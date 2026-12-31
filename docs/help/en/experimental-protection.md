# Experimental protection (filesystem paths)

**Settings → Experimental protection → Hide VPN filesystem paths** turns on an
extra hook group that hides the VPN interface's filesystem entries — paths like
`/sys/class/net/<iface>` and `/proc/sys/net/{ipv4,ipv6}/{conf,neigh}/<iface>`.

## You almost certainly don't need it

It's **off by default**, and standard Native protection is normally enough. No
known real-world app currently relies on this detection vector. Turn it on only
if you're specifically testing filesystem-path detection.

There's a real cost: on kernel backends these are **global VFS hooks** that can
slow filesystem operations for everyone, which is why they're opt-in and
reboot-gated.

## What it requires and how it behaves

- Needs an active **kmod, KPM, or Zygisk** backend.
- On **kmod / KPM** it intercepts the paths globally in the kernel (a stronger
  contract) and takes effect **after a reboot**.
- On **Zygisk** it's best-effort libc filtering inside the selected apps — raw
  syscalls and path aliases can bypass it — and takes effect after you **restart
  the selected apps**.

If the kernel needs a reboot, the Dashboard shows a yellow warning. Until
you reboot, the two path checks may still detect the VPN. Other leaks
still appear in red.

With Zygisk, the setting
shows what apps will use when they start. If an app was already open, stop it
and open it again.

## Detection surfaces it doesn't cover

If Diagnostics reports a surface as *"Outside scope,"* filesystem paths are one of
the things this setting closes. Others may need a kernel-level backend where your
device supports one — see
[Detection vectors and coverage](detection-vectors.md).

## Global hooks, selected targets

“Global” describes where the kernel hooks are installed, not a command to hide
paths from every app. Filtering still follows target configuration. This option
only addresses filesystem-path detection; it cannot turn every “Outside scope” row
into a pass. For a self-built Built-in integration, check the capabilities of your
kernel build and the setting's status instead of assuming an app or core update
adds missing kernel hooks.
