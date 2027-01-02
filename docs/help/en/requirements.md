# Requirements and compatibility

**Root** is required for VPN Hide Core. With the default installation method,
the app needs no root grant. Only direct installation requires one.
Most users start with Java and Native. You can enable individual layers.

| Component | Requires |
|---|---|
| App | Android 9+, arm64 or armv7; the release build, installed in the main user (a `.dev` build or a secondary-user copy cannot reach core) |
| Core | The **VPN Hide Core** module (`vpnhide-core.zip`, same release as the app) installed and enabled in Magisk, KernelSU or APatch |
| Java and Apps roles | LSPosed / LSPosed-Next / Vector, with VPN Hide enabled for System Framework |
| Native — kmod | Compatible arm64 GKI kernel with the required probe support; use the Dashboard's recommendation |
| Native — KPM | Supported arm64 kernel family and KernelPatch runtime, such as APatch or KPatch-Next |
| Native — Zygisk | One active provider, such as Magisk Zygisk, Zygisk Next, NeoZygisk or NyaZygisk |
| Ports | Nothing extra: part of the core module |

Kernel backends are arm64-only. On a device without a compatible kernel backend,
[Zygisk](zygisk-install.md) is a fallback with reduced coverage. KernelSU does not
by itself supply the Zygisk implementation needed by that backend.

**Prefer a compatible kernel backend.** Zygisk hooks run inside app processes;
banking, anti-fraud and other protected apps may detect the provider or injected
code and refuse to work. Zygisk is a fallback with reduced coverage, not the
recommended starting point. A kernel backend does not guarantee invisibility or
hide an installed Zygisk provider or root. Direct syscalls can bypass libc hooks.

## What to install

Start with [First install](first-install.md), then [read how Core selects a native backend](choosing-native.md).
Kernel hooks avoid injecting libc hooks into the target process, but do not promise
invisibility to every anti-tamper or root check. VPN Hide does not hide root or
provide Play Integrity attestation.

Built-in is an advanced **self-built kernel integration**, not a supported ready-made
kernel download. It is described separately in [Choosing Native](choosing-native.md).
