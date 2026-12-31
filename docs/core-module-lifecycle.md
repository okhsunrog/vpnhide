# Core module lifecycle

> [0007](rfcs/0007-native-lifecycle.md) governs Native selection and the conditional Zygisk directory. [0009](rfcs/0009-release-and-compatibility.md) defines the upgrade goals.

Users install the full universal `vpnhide-core.zip` with a compatible APK. The
Magisk-format main module is `vpnhide_core`; Core owns selection, policy and effects.
See [architecture](core-architecture.md), [maintenance](core-maintenance.md) and
[current work](../ROADMAP.md). A base daemon ZIP is only an internal build input.

## Entrypoints and layout

`core/module/service.sh` directly execs `vpnhide-core service`. `customize.sh`
places the selected ARM ABI executable, sets its mode and calls the root-only
`install-handoff` Rust entry point; a refused handoff aborts installation. `sepolicy.rule` is
manager-applied policy. Recovery installer shims are installation adapters. The
scaffold check enforces these boundaries; backend activation is not shell logic.

The full package contains two daemon ABIs before customization, a verified
payload manifest, all [kmod profiles](../crates/artifact-model/src/manifest.rs),
KPM and one passive Zygisk ABI pair. The [6.12 profiles](rfcs/0007-native-lifecycle.md#28-december-2026--experimental-612-generation-selection)
cover two KMI generations using separate files in the same ZIP.
There is no top-level `zygisk/` in the distributed ZIP. Auto considers
Builtin, kmod and KPM. On an explicit Zygisk choice Core publishes the two
ABI libraries under `vpnhide_core/zygisk/` in its installed directory.
Switching back to Auto, kmod or KPM withdraws the directory. Both changes
take effect on reboot. Backend switching and package replacement have
distinct pending-restart states. See [switch and update recovery](core-maintenance.md#conditional-zygisk-directory).

## Service startup

The Rust service preset establishes production paths, ownership and bounded logging
before threads start. Instance guards protect durable writer identity. Core loads
canonical policy and journal; unknown effects remain held rather than replayed.
The app socket supervises app-directory availability and can recover independently
of the daemon. No running Activity is required.

Native preparation waits for PackageManager/complete UID observations outside the
writer. The verified catalog, app inventory, backend choice, payload identity and wire
policy are frozen before journaled effects. Core adopts an applicable builtin or
selects eligible bundled candidates. Unknown loads, policy gaps and possible
Zygisk hook exposure constrain any explicitly requested transition; installed alternatives are not conflicts
merely because their files coexist. Legacy installed/runtime evidence remains
isolated for migration/recovery.

When Zygisk is selected, the Core module owns the catalog and receives
the boot-specific authorization. Only previously managed installations
have a separate recipient. Core verifies both identities on restoration.
Independent module inventory still checks the standalone `vpnhide_zygisk`
directory, including the last scan before dispatch. A late independent
installation must still prevent conflicting activation.

After a Core restart in the same boot, a pending entry leaves the current
kernel in charge of Native. During a pending exit, the provider can still
hold the library. Core retains that boot's policy only for the recorded
directory and grant. An expired grant cannot enable the new boot.

For the earlier separate runtime, publishing the temporary empty Zygisk policy does not establish that an
Android worker started. If startup failed at that point, an explicit Repair
rechecks the current boot, source, recipient and authorization. A newer user policy, a changed
backend choice or an existing selection excludes this retry. Only uncertain
writes use the durable bootstrap settlement path.

Native/Ports boot application and backend observation have their own bounded work.
Autonomous diagnostics owns its fixtures and background admission; external VPN
presence and APK split-tunnel membership are not readiness prerequisites.

## Updates

A manager-staged replacement is not the active/running generation. Installers may
update the live `module.prop` while staging; pin executable/catalog identities and
verify staged bytes independently. Interrupted/unknown effects keep durable holds.
Do not remove old modules before the verified replacement is ready.

The APK can [hand a verified ZIP to the manager](core-maintenance.md#installation-from-the-apk)
without a Core connection. For an older incompatible Core, offer that repair.
For a newer incompatible Core, point to the matching APK. Neither method
automatically reboots the device.

The earlier Core replacement command uses the durable writer, bounded
manager dispatch, staged readback, guarded legacy retirement and post-boot
running-image verification. PendingRestart confirms only the prepared package.
Compatible client/UI-only APK changes need not imply a Core reinstall; actual
Java hook, runtime and contract changes have separate lifecycle requirements.
A UI-only APK change requires no device reboot. Updating hooks already loaded
in `system_server` may require one. Preparing a backend is
separate from rebooting; Core never reboots the device automatically.

For a standard KernelSU manager install, a Core supervisor with live activation
support can start the new worker directly from `modules_update/vpnhide_core`.
The root installer records the exact staged image and the previous manager
update marker. The supervisor waits for the marker to change, the installed
metadata to match, and KernelSU to remove the customization script. Live
activation is limited to a confirmed Builtin session with matching RPC and
journal versions, unchanged service and SELinux files, and no outstanding
managed replacement or Zygisk lifecycle. The supervisor drains its original
worker, verifies the staged bytes again and starts the pinned executable.
Failure to reach readiness returns to the original executable in the same boot.
KernelSU still owns module promotion on the next boot.

## Disable and removal

A manager-disabled Core may no longer start. Existing kernel hooks, process hooks
and Ports rules are not unloaded merely by disabling or deleting files. Current
Core has no independent backend activator that repairs it from another module.

Removing only Core in a manager preserves configuration, credentials and
private state for reinstallation. Core ships no `uninstall.sh`. The APK can
[reset hiding settings](config-coordinator.md) while keeping Core installed.

Only an explicit **Remove VPN Hide** request from the user starts the
[terminal operation](../crates/core-daemon/src/server/removal.rs). The
writer checks the current epoch, revision, holds and capture state. Core
[checks its own module](../crates/core-daemon/src/maintenance/removal.rs)
against the worker executable and refuses a staged update or legacy conflict.
An unavailable Core never authorizes an offline wipe.

Core first runs its existing durable reset, including Native policy, Ports,
Zygisk revocation and saved key cleanup. A known delivery failure can leave
a live effect until reboot. Unconfirmed cleanup preserves recovery data.
Counter snapshots and backend observations share read access. The final
wipe needs exclusive access because even a status read can recreate
`vpnhide_kpm/ctl.lock`. If a read is in progress the request can report
busy before touching data. A later queued write cannot recreate the journal.
Only after cleanup does the writer mark the verified Core directory for
manager removal. It then erases private Core data and retires the writer.
The old reset receipt alone cannot confirm that the module is marked.
Android uninstalls the APK with a separate system confirmation. The root
manager removes the module at reboot. Earlier erasure is irreversible even
if the user cancels a later step. Neither path modifies the kernel or provider.

## Fixtures and production boundaries

`service` and internal `service-worker` establish the compiled production preset
and clear inherited `VPNHIDE_*` overrides. Plain executable runs are not sandboxes:
fixture callers must explicitly isolate config, journal, socket and effect paths.
App socket failure retries the endpoint rather than replaying boot effects.

Real manager staging, SELinux, provider catalogs and device reboot acceptance remain
separate from host tests. Never use the manager's global module-removal command
for a single VPN Hide component.

## Managed discovery preparation boundary

This section only describes the earlier separate module and the compatibility
and recovery paths retained for it.

`artifact-model::zygisk_projection` defines the closed inert image:
`module.prop`, `vpnhide-projection.json`, `zygisk/arm64-v8a.so` and
`zygisk/armeabi-v7a.so`. The descriptor binds an operation, source commit, exact
raw and normalized manifest digests and both final library identities. The
recipient is exactly `vpnhide_zygisk_runtime` with control2/activation1/projection1.
There is no service, independent updater, installer logic, targets file or hook
authorization in this image. The Core ZIP still carries only its passive pair.

The Root preparation component pins the actual device boot, running Core, enabled source and
checked manager, verifies/copies the final bytes into a sealed archive, and removes
temporary preparation files before admission. Its readback distinguishes a complete
staged tree, complete active tree and metadata-only active placeholder; a placeholder
alone or manager exit0 cannot verify readiness. Symlinks, extra scripts/trees,
foreign targets, writable files and either missing ABI fail closed. These are
filesystem evidence fixtures, not certification of a provider's scan/boot lifecycle.

A journal17 work/dispatch component now enforces persistence before manager spawn,
retains uncertain outcomes without redispatch and provides read-only boot/code
observations. Boot binds the confirmed installation to the policy recipient
before selection, with source/recipient directory leases and
exact retained authority readback. Unknown residue records a possible-exposure
fence, and new kernel loads recheck residue around durable admission. This is
read-only code/namespace evidence, not authorization or backend readiness.
Prepared policy and same-boot restore freeze this recipient's path, directory,
descriptor and both library identities separately from the Core catalog (journal18).
A bounded opaque authorization file is not grant evidence during code validation;
boot qualification still needs an exact retained grant.
The informed public chooser now submits to the existing writer. It never
performs publication itself. Boot separately publishes a journal19 empty
authority for confirmed retained code, with no replay after uncertainty and no
user-policy application claim. The earlier managed recipient requires
current-boot authority with exact readback. The ordinary self-test checks
the behavior of a new process after the actual policy is published.
The managed writer connects explicit publication, boot-bound withdrawal and
authenticated Core/companion update. Current-boot code/grant stays in place;
new kernel admission needs fresh new-boot tombstone/no-grant proof. Source-only
updates after withdrawal preserve that inert tombstone. Explicit Repair can settle current-boot bootstrap Unknown from exact source and grant readback. Historical Unknown and exposure remain. Later non-Zygisk choices and warned reentry after withdrawal retain separate receipts and prior-cycle history. Explicit withdrawal may settle an absent or exact older bootstrap grant without reauthorization; other holds, Unknown and exposure remain. Explicit warned legacy adoption and bounded old-Core install continuity are connected; same-family reauthorization without an exact current grant remains held. The secondary32 launcher/system-server hook is deferred by the maintainer outside current delivery and is absent from this checkout; unproven legacy Zygisk replacement remains refused.
See [the writer contract](core-architecture.md#managed-lifecycle-writer).
