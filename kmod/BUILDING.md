# Building vpnhide-kmod

Users install the complete Core ZIP and its matching APK from [Releases](https://github.com/okhsunrog/vpnhide/releases). Core selects from the bundled backends automatically. This contributor guide builds internal payload inputs for full Core assembly; its component ZIPs are not separate user installations.

## Quick build

One command — same script CI runs, no container invocation to memorize:

```bash
uv run kmod/build.py --kmi android14-6.1     # one variant
uv run kmod/build.py --all                   # every supported GKI
```

The script builds natively inside a prepared DDK or with an explicit kernel
tree. Otherwise it uses Docker, falling back to podman with `--userns=keep-id`
and `:Z`. The output is `vpnhide-kmod-<kmi>.zip` at the repo root.

Requires `docker` or `podman` and the pinned Rust toolchain for shared artifact validation/provenance. The wrapper prepares a static Linux `vpnhide-tooling` executor and mounts it into the minimal DDK image. CI supplies the same-checkout prebuilt executor through `VPNHIDE_TOOLING`; a direct minimal-container invocation must supply it too. See [shared host tooling](../docs/development.md#shared-host-tooling).

### DDK images

The six profiles through 6.6 use `genksyms` and the upstream
`ghcr.io/ylarod/ddk-min` tag pinned by `DDK_IMAGE_TAG` in [build.py](build.py).
For the two 6.12 profiles the wrapper builds [derived images](../.github/docker/ddk-6.12/Dockerfile)
from a digest-pinned base. The generation 7 image also fetches a pinned
Android common kernel commit. Each first build compiles a kernel and modules.
Docker caches that layer independently of VPN Hide sources. CI uses Buildx
and passes the loaded image ID to the same wrapper. Each packaging run
rebuilds the small external module so an old checkout cannot reuse stale CRCs.

Both 6.12 profiles use `CONFIG_GENDWARFKSYMS=y`. Following
[Android's kernel build](https://android.googlesource.com/kernel/build/+/72896261a1612d43fc2fa4c7788fd3ecddbed8d3/_setup_env.sh#127),
set `KBUILD_GENDWARFKSYMS_STABLE=1` **when compiling the kernel that produces
`Module.symvers`**. Setting it only for the external module leaves the old
import versions in place. The C-only DDK must preserve Android's
`CONFIG_CFI_ICALL_NORMALIZE_INTEGERS=y` even without the Rust Kconfig
selection that normally enables it. Matching CRCs alone cannot prevent
a CFI fault during initialization. An explicit `--kdir` uses the supplied
tree as prepared.

When updating a pin, compare the packaged ELF's version records with the
corresponding Google GKI build and exercise the actual module in Linux QEMU.
Include the KMI generation and kernel page size in comparisons. The
independent QEMU test images compile their own kernels and matching modules.

### Export and loader-version qualification

The build recompiles the kernel's host `modpost` checker in the owned
`kmod/target/qualified-modpost/` directory. A host C compiler and prepared kernel
host headers are required (the pinned DDK images provide them). Some DDK sources
comment out export resolution and CRC ownership. The shared Rust adapter restores
only those two recognized statements in a private source copy; an unrecognized
checker fails. It does not modify the installed DDK, manufacture CRCs or bypass
the kernel loader. Kernel-owned modpost flags and `Module.symvers` inputs remain
intact, including recursive configuration and output-target expansion.

Before packaging, `vpnhide-tooling elf require-gki-contract` checks the actual
ELF for the hash-bound init/preflight contract and normal CRC records for every
import plus `module_layout`. Assembly, descriptor creation and Core's new
activation/replacement admission independently enforce GKI CRC completeness.
Old source generations remain readable and fenced for migration/retirement.
Generic `CONFIG_MODVERSIONS=n` QEMU experiments use the separate inspection path;
they do not qualify a production GKI payload. Complete records are necessary,
not proof of a matching device kernel or private structure ABI. Production
experimental KMI admission remains disabled pending its separate evidence gates.

### Identifying the source-build KMI

```bash
adb shell uname -r
```

The output looks like `6.1.75-android14-11-g...` — the generation is `android14-6.1`.

The `android14` component identifies the kernel generation, independently of the installed Android version. This table is for contributor build inputs; the app does not require a manual GKI choice.

| `uname -r` pattern | GKI generation |
|---|---|
| `5.10.xxx-android12-...` | android12-5.10 |
| `5.10.xxx-android13-...` | android13-5.10 |
| `5.15.xxx-android13-...` | android13-5.15 |
| `5.15.xxx-android14-...` | android14-5.15 |
| `6.1.xxx-android14-...` | android14-6.1 |
| `6.6.xxx-android15-...` | android15-6.6 |
| `6.12.xxx-android16-6-...` | android16-6.12 |
| `6.12.xxx-android16-7-...` | android16-6.12-kg7 |

Both 6.12 profiles target 4 KiB pages. An explicit generation excludes
incompatible profiles. Without it, Core needs matching evidence from at
least two distinct live modules in a complete inventory. Conflicting
evidence blocks the choice even if the scan was incomplete. Neither the
patch level nor catalog order selects a generation.

## Local build with kernel source

If you prefer building against a local kernel source tree (e.g. for development or debugging), point `--kdir` at it. The script then runs natively without spinning up a container:

```bash
uv run kmod/build.py --kdir ~/kernels/android14-6.1 --kmi android14-6.1
```

You can also drop a `kmod/.env` file with `KDIR=` / `KERNEL_SRC=` / `CLANG_DIR=` (see `.env.example`) and use [`direnv`](https://direnv.net/) to load it automatically. The script picks those up via env, no flag needed.

## Install and test

The component ZIP is an internal assembly input, not a standalone installable
backend. Test isolated kernel behavior with the bounded [QEMU harness](test/README.md).
For separately authorized Android acceptance, assemble the complete same-commit
Core bundle and use the supported root manager to install it with its matching
APK. Core selects and owns the backend. Verify the actual effective state after
the required lifecycle boundary; a successful build or staged ZIP is not proof
of a running module.

Read-only developer observations can include:

```bash
adb shell "su -c 'lsmod | grep vpnhide'"
adb shell "su -c 'dmesg | grep vpnhide'"
adb shell "su -c 'cat /proc/vpnhide_ctl'"
```

The optional `.ko` filesystem-hiding probes are controlled from the app's
Settings screen and applied on the next reboot. For direct development loads,
pass `filesystem_hiding=1` to `insmod`; omitting it leaves the global VFS hooks
unregistered.

## Troubleshooting

**`insmod: Exec format error`** — check the kernel log for the exact reason.
For a symbol version disagreement, compare the module's CRCs with the target
kernel's exports. A matching Android branch and Linux series alone do not
establish compatibility. A missing export is a separate issue.

**`insmod: File exists`** — module already loaded. The module is intentionally
non-unloadable because root module managers replace or remove it across a
reboot; reboot before loading a different build.

**kretprobe not firing** — check `dmesg | grep vpnhide` for registration messages and `/proc/vpnhide_ctl` for correct UIDs. Target app UIDs change on reinstall — re-resolve via the VPN Hide app.

**`uv run kmod/build.py` says "neither podman nor docker found"** — install one (`apt install docker.io` / `dnf install podman`), or build natively against a local kernel source via `--kdir`.
