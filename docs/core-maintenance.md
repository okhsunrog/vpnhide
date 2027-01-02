# Authenticated Core replacement

## Installation from the APK

[0009](rfcs/0009-release-and-compatibility.md) gives setup, repair and
Core-only upgrades one button. Tap the method next to it or open Settings →
Updates. The APK stores just the choice locally. Changing it, reopening the app
and checking for updates do not request root or install anything.
There is no ZIP picker. The root manager owns module staging and promotion.

- The button on the startup screen uses the signed target in the APK and
  the matching release tag. If the Dashboard has no cached announcement,
  tapping Install requests one. For the same APK republished with a newer
  compatible Core, the app downloads that signed Core directly. An unavailable
  feed leaves the embedded target usable. A rejected package stops the install.
  When the greeting identifies an older Core, offer that same repair.
  With a newer Core, direct the user to the app release instead.
- For a compatible Core-only upgrade, the Dashboard uses the component
  announcement to locate the signed descriptor. Both routes authenticate
  the descriptor with the compiled key and build floor, enforce the RPC
  and journal range and verify the exact bounded ZIP before granting access.
  An announced update also checks the version inside the authenticated
  `module.prop`. Changing a feed URL cannot change the download host.
- The [APK adapter](../lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/maintenance/CoreDownload.kt)
  streams into private cache, keyed by signed package hash. It never grants
  access to a partial file. Another tap discards abandoned fragments for
  that package and checks cached bytes again before reuse.
- By default, [manager entry points](../lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/maintenance/RootManager.kt)
  scope the read grant to one file and one recipient. KernelSU Next and
  KowSU use explicit module activities. [KowSU](https://github.com/KOWX712/KernelSU/blob/6dce769e13c22b066ca72303ef2a35444d9de535/manager/app/src/main/AndroidManifest.xml#L113-L145)
  accepts the same ZIP MIME type for modules and kernel images. Its
  `com.kowx712.supermanager` package keeps the `me.weishu.kernelsu.FlashModule`
  alias. KernelSU, SukiSU-Nova, BakaSU, APatch and FolkPatch
  receive a package-scoped ZIP intent. Android resolves the handler in the
  selected package, including renamed activities and aliases. Magisk 31.1
  or later receives an external ZIP request without a trusted token.
  A manager can be absent, hidden or incompatible. The **Download ZIP** link
  uses the resolved release when no recipient is available. The user can
  install the browser download manually through the manager itself. A rejected
  signed download stops both methods and offers no such fallback.
- [Direct installation](../lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/maintenance/RootCoreInstaller.kt)
  requires a separate root grant for VPN Hide. Only a foreground install action
  can run the selected manager's fixed module installer through `su`.
  The KernelSU family shares `ksud`, APatch and FolkPatch share `apd`, and
  Magisk uses its own installer. A manager choice routes the request and
  does not establish a running driver, a KPM runtime or an active backend.
  The input is the verified private file. The APK accepts no arbitrary path or command
  and captures no installer log. A refused grant, missing executable or pending
  module change stops the attempt. A timeout or failure after dispatch leaves
  the result unknown. Check Modules before retrying.
- If several managers are visible, ask which to use. An absent confirmation
  activity does not exclude CLI support. If no manager package is visible,
  direct mode asks the user to identify the manager. Neither path retries
  through the other. The download can be cancelled before dispatch.
- Opening a manager says nothing about cancellation or success. The manager
  owns confirmation and staging. Check its Modules screen if the result
  is unclear. On return from a Core update the Dashboard refreshes module
  facts. Once a pending change is visible, the return prompt drops the
  download link and asks the user to restart after the manager confirms
  success. Without a staging marker the user can retry. Resuming the APK
  never repeats the installation or starts
  a self-test. Android force-stop can revoke the URI grant before the manager reads it.
  The running Core is observed independently after reboot.

## Existing Core command and recovery

The APK no longer starts `StageCoreReplacement`. The service,
wire types, reader and existing-operation UI remain available for earlier
clients and recovery. The private command path below has its own admission,
readback and retention rules. Both current methods use the manager's ordinary
installation path. Neither creates one of these receipts.

Compatibility versions are owned by [build-contract](../crates/build-contract/src/lib.rs)
and the shared protocol crate. APK/Core IPC and journal compatibility do not
require rebuilding an otherwise compatible user builtin kernel. The executor can stage an update through a qualified manager; it never reboots
or writes a boot image.

The existing app socket authenticates its peer UID and directory ownership. It
does not verify APK signing certificates. An app-supplied ZIP hash or an unsigned
payload catalog therefore cannot authorize new root executable bytes.

Trusted CI exports only the public identity of the existing Android keystore
before building Core. `VPNHIDE_CORE_TRUST_FILE` pins that identity in the Rust
package-trust library; it is a build input, with no runtime environment override.
`VPNHIDE_BUILD_SEQUENCE` is the same workflow run number multiplied by1000 plus
its bounded attempt number. Installation authority requires both a nonempty key
pin and a positive compiled sequence. PRs receive neither installation authority
nor signing secrets. An unconfigured developer build remains usable but cannot
prepare privileged package replacement.

After the complete [Core bundle](core-module-lifecycle.md#entrypoints-and-layout) is assembled and checked,
the same existing private key signs an exact bounded descriptor prefixed by
`VPNHIDE-CORE-REPLACEMENT-v1\n`. Java KeyStore/Signature never exports the private
key and never generates a fallback identity. RSA2048–8192/SHA256 PKCS1 and exact
P256/SHA256 or P384/SHA384 ASN.1 signatures are supported. Rust verifies against
only its compiled public identities using ring; envelope-supplied keys and
algorithms are not accepted. See [Java Signature](https://docs.oracle.com/javase/8/docs/api/java/security/Signature.html)
and [ring signature verification](https://docs.rs/ring/0.17.14/ring/signature/index.html).

The descriptor binds module ID, exact ZIP hash/size, source commit, signed build
sequence, RPC and journal compatibility, frozen kernel control version and
post-customize daemon hashes for both ABIs plus the exact payload-manifest hash.
The APK embeds that signed target after Core assembly and before APK signing.
The descriptor also accompanies the Core Actions artifact and the release
asset set. Release ZIPs advertise the [root-manager update feed](releasing.md#unified-distribution-and-legacy-feeds).
That feed supplies version and download information to the manager. Core's
replacement command never takes its authorization from the feed.

Preparation requires the expected target hash/commit and retained accepted floor.
An older signed sequence is refused. Equal sequence is idempotent only for the
same previously accepted package. The compiled current sequence supplies a lower
bound even before the first maintenance record exists. The APK currently uses
its own workflow sequence as the minimum when checking its embedded descriptor.
An APK-only release cannot embed an older Core descriptor under this policy
and still offer that ZIP through the managed installer. Manual installation
through the root manager remains independent of this APK check. Compatible
user builtin kernels do not need rebuilding because APK/Core or journal
versions changed.

Core accepts source bytes only from the fixed authenticated app directory under
`files/core-maintenance/<authenticated-hash>.zip`. Descriptor-relative nonblocking,
no-follow opens reject symlinks, FIFOs, other nonregular files and hardlinks.
It copies into the journal parent's private `maintenance-packages` directory,
checks source identity/change metadata, syncs and verifies the private copy, then
publishes with rename-NOREPLACE and verifies again. A retained read-only CLOEXEC
descriptor binds the prepared result to those bytes. The active module directory
is never a staging destination. Existing valid private bytes can be reused even
if the app source has subsequently changed or disappeared.

An exclusive file lease serializes preparation across independent instances.
Only private inert `copy-<operation>` leftovers are recovered under that lease;
final packages are retained for the durable executor. At most two bounded final
packages are admitted, each at most256MiB. With no retained replacement and an
exclusive preparation permit, authenticated preparation releases only known inert
prior packages, retaining the accepted floor package and incoming target. An
active operation's package cannot be pruned. A full store otherwise refuses. Unknown files,
exposed directories, damaged stored packages and uncertain storage stay errors.

`package::FloorStore` now retains accepted sequence/hash state in the private
journal parent, outside both replaceable code and pruned receipts. Preparation
requires its exclusive lease and reads the real floor rather than accepting a
caller-supplied zero. Copying a package remains inert: it does not advance the
floor. A separate acceptance API takes the private-copy token for the same
persistent directory and rechecks its ownership, identity, length and actual hash
without changing the retained reader's offset. A changed private copy cannot
advance the floor. The shared trust policy refuses lower sequences and a
different package at an equal sequence. Malformed state, exposed ownership/modes,
symlinks, special files and hardlinks fail closed; absence alone is initial zero.
Atomic acceptance syncs the temporary file, renames and syncs the parent.
Post-rename sync failure is explicitly uncertain and can reconfirm the same
package without resetting the visible floor. Only bounded root-owned inert
temporary files are recovered under the lease.

Floor, staging and daemon instance exclusion share a scoped nonblocking file-lock
guard from `bounded-process`. KPM activation, its ownership checks and the
runtime observer wait up to the existing command deadline for a local KPM
operation to finish. The observer then reads the actual module list and
status. This prevents a concurrent counter snapshot from making a live KPM
appear unavailable and invalidating the self-test. A competing process still
blocks admission immediately. Counter snapshots remain opportunistic.
No configuration command is replayed.
Explicit release in the owning process prevents inherited pre-exec
descriptors from extending a finished scope. Dropping a child's copy cannot unlock
its live parent. This preserves exclusion and never removes the lock inode.
See the [maintenance fork regressions](archive/2026-11-03-maintenance-lock-lifetime.md)
and [KPM lifetime correction](archive/2026-11-03-kpm-lock-lifetime.md).

## Durable command and manager dispatch

`StageCoreReplacement` carries a bounded signed envelope and expected target,
not a client-selected path, URL, executable or manager. Preparation runs outside
the writer: publisher authentication, anti-rollback, private-copy/full-ZIP
validation, the actual live/running image fence, manager contract and positively
identified legacy inventory. The prepared token retains those exact inputs.

The writer syncs accepted work before acknowledging the operation, accepts the
private package floor, then syncs dispatch intent before spawning the retained
manager ELF. A disconnected caller does not cancel accepted work. The same
operation ID deduplicates; no error/timeout/unknown dispatch is automatically
replayed. `replacement` is retained independently of receipt pruning, while the
last replacement receipt is pinned. FullReset/Cleanup refuse retained replacement
work. Unverified generations hold ordinary config/runtime Repair writes as well;
status reads remain available, so Repair cannot bypass the generation gate.

Manager discovery uses fixed root-owned paths, ELF identity, bounded version/help
queries and, for KernelSU/APatch, actual module-list evidence. Multiple distinct
managers or effective custom metamodule install/uninstall scripts refuse
preparation. The platform `/data` ancestor has Android's system ownership and
mode ([AOSP init](https://github.com/aosp-mirror/platform_system_core/blob/android-16.0.0_r1/rootdir/init.rc#L594)); the privileged `/data/adb` boundary and executable
ancestors remain root-owned and non-writable. Both the original discovery alias
and retained resolved executable are rechecked before effects. The legacy Core
command uses a cleared environment, explicit `BOOTMODE=true`, a retained
executable and the private package FD. Its time limits are 120 seconds for
installation with 64 KiB of output and 3 seconds for read-only queries.
Neither exit code 0 nor installer output establishes a staged image.

After dispatch, Core verifies the full staged image and signed daemon identity
for the actual installed ARM ABI, rechecks the live/executing image and prepared
manager/legacy sources, journals retirement intent, then creates only the fixed
legacy modules' disable/remove markers in both live and staged locations. The
legacy module ID and author plus a complete retained file/tree fence are required.
Unknown or changed modules refuse. Old code is not deleted before replacement
readiness; markers do not unload existing hooks. PendingRestart confirms staging,
not running protection, and never triggers a reboot.

Before native startup, read-only reconciliation verifies boot identity and the
actual `/proc/self/exe` inode. In the same boot, PendingRestart can retain the
proven old runtime. On a later boot, the compiled trust pin authenticates the
retained target again, the accepted floor must match, and the active signed image
must match its staged content and executing inode. Pre-boot legacy retirement
must have been recorded (or the prepared inventory must have been empty), with
positive current absence/retirement readback. Missing/wrong proof blocks native
startup rather than selecting another backend. A pre-dispatch crash can release
its hold only after unchanged live/running/legacy and absent-staging proof.
Later proof releases held resources without rewriting a historical Unknown
receipt. No manager retry or reboot occurs during reconciliation.

The APK still displays the observed status of a previously accepted operation.
While preparation, staging, restart or ambiguous recovery is pending,
the installer button stays unavailable. A missing reply does not authorize
a retry. The ordinary Save and Cancel paths remain independent.

Manager readback must not use active module.prop as installed generation proof.
Upstream installers update that file while staging new code. Pin the original
live executable/catalog, explicitly request BOOTMODE staging, reject hot-install
and effective third-party metamodule installers, and independently verify the
staged daemon/catalog before legacy removals. Magisk's global remove-modules CLI
must never be used for per-module cleanup. These adapter contracts do not certify arbitrary forks.

Magisk 31.1 may expose byte-identical copies of the same executable under
`/data/adb/magisk` and `/debug_ramdisk`. Both paths must pass the ownership and
ELF checks. Distinct Magisk images or multiple manager families still block
selection. For Magisk's `--help` only, exit code 1 can be a usage response.
The response must advertise the installer option on its own line. Other
nonzero statuses remain unsuccessful.

Reference sources checked for that staging boundary are
[KernelSU module dispatch](https://github.com/tiann/KernelSU/blob/28db74f6f4692e97006ce9ebd8b19b9cc614b5b7/userspace/ksud/src/module.rs),
its [installer](https://github.com/tiann/KernelSU/blob/28db74f6f4692e97006ce9ebd8b19b9cc614b5b7/userspace/ksud/src/installer.sh),
[APatch's installer](https://github.com/bmax121/APatch/blob/e8e4651c16fb5075882a25813c8732285fdb3505/apd/assets/installer.sh),
and [Magisk's installer functions](https://github.com/topjohnwu/Magisk/blob/33bfff7ce750c27f157ddb4580e36bf842d6d95b/scripts/util_functions.sh).
All choose `modules_update` through `BOOTMODE` and update live module metadata
before the code swap. KernelSU also has an explicit hot-install dispatch and
effective metamodule installer selection. These source observations are inputs
to the bounded adapter implementation, not device/fork qualification or proof
that an exit code confirms a staged/running replacement.

### Manager-readable Zygisk ZIP

[KernelSU Next 3.4.2](https://github.com/KernelSU-Next/KernelSU-Next/blob/v3.4.2/userspace/ksud/src/module.rs#L641-L646)
resolves the ZIP to a filesystem path before reading its module metadata.
An anonymous sealed archive is readable through its open descriptor but
fails this lookup. For installation, paired updates and withdrawal, the
[manager adapter](../crates/core-daemon/src/maintenance/manager.rs) keeps
the sealed bytes and creates a temporary read-only ZIP under Core's private
directory. It verifies the copy against the original, hands the manager a
pinned descriptor, then checks file identity and content again. The temporary
name is removed on return. A process killed during dispatch may leave an inert
ZIP. It never authorizes a retry. Named authenticated Core packages already
have a private path.

An unsuccessful manager call leaves the operation uncertain. Record only
exit status, timeout, output truncation or an I/O error category. Never infer
success from output. Verify both manager destinations on the recovery path.

On [Magisk 31.1 in Android ARM64 QEMU](archive/2026-12-28-zygisk-runtime.md#magisk-311-on-arm64)
the manager accepted the ZIP and created a writable metadata placeholder
and staging parent. The current readback rejects those modes. Matching
library hashes alone cannot turn this into a confirmed installation.

The shared Rust host tooling now forms descriptor schema2 from the exact final
package bytes and typed compatibility constants. It includes service, sepolicy
and module.prop identities. Core's post-customize image fence checks the selected
ABI daemon, manifest, complete passive payloads and execution identity;
manager staging markers cannot be accepted as a running replacement. Schema1
install descriptors are rejected without changing the public trust-store format.
The portable `artifact-model::core_layout` owns the permitted Core producer,
final ZIP and installed-file namespaces. Assembly, descriptor creation and staged
image verification refuse extra boot scripts, mount trees and payload members.
Device inspection walks retained directory descriptors, bounds entries/deadline,
and refuses symlinks, special files and writable/unowned members. Known installer
metadata may remain; an empty regular `update` marker is inert staging metadata.
A verified image retains this layout requirement on subsequent unchanged-image
checks, while historical source inspection remains available for migration.
The signed ZIP is always passive. Installed-image verification requires the
expected discovery layout and authenticates both mirrors against the signed
manifest when published. Missing-Core bootstrap remains separate.

New GKI payload admission also checks the exact ELF's normal module-version
records: `module_layout` and every imported symbol must have a CRC. Trusted
signatures/hashes and declared init capabilities cannot substitute for those
records. The kernel loader still validates their values; this is not private ABI
proof. Historical source fencing deliberately accepts older catalogs so an
unqualified old generation can be retired safely rather than blocking recovery.
The [build qualification](../kmod/BUILDING.md#export-and-loader-version-qualification)
uses the same portable Rust inspector; generic non-MODVERSIONS test kernels have
a separate scope and cannot qualify a new GKI replacement.


## Conditional Zygisk directory

For a new installation the [choice writer](../crates/core-daemon/src/server/backend_choice.rs)
publishes or withdraws the ABI pair in `vpnhide_core/zygisk/` on the same
filesystem. A [single rename](../crates/core-daemon/src/maintenance/zygisk_projection/bundled.rs)
changes discovery. The pending choice records the current boot, installation
identity and any recognized legacy inventory. On restart the writer checks
the actual directory against the same image. An unchanged layout leaves the old
choice intact. A completed rename confirms the requested choice. A changed
installation or unexpected file cannot confirm it. The terminal receipt drops
this extra data. Neither outcome requires a manager replay.

The incoming installer's handoff uses the persisted, explicitly confirmed
choice and the new ZIP's verified payloads. It never copies the previous
grant. The manager promotes service and libraries together on reboot.
The previous running module keeps its own files during staging. A concurrent
directory switch refuses a pending manager update.

After removal through the root manager, a later boot can retain an explicit
Zygisk choice even when the old Core directory is gone. The installer accepts
that absence or an empty, root-owned 0700 directory created by APatch. It
rechecks the original state and identity before and after publishing the ABI
pair from the incoming ZIP. A marker or any other content requires the usual
installed-image checks. A pending choice, exposure in this boot, unresolved
maintenance or another installation blocks this recovery path. The next boot
still needs its own authorization.

Magisk can [record a library load failure](https://github.com/topjohnwu/Magisk/blob/33bfff7ce750c27f157ddb4580e36bf842d6d95b/native/src/core/zygisk/daemon.rs#L203-L223)
in `zygisk/unloaded`. Allow this empty, root-owned regular marker in a
published installation so a failed load cannot prevent an update or exit.
Reject links, multiple hard links, writes by other users, nonempty markers
and unknown entries. The marker is never distributed or copied into a new
installation. The self-test measures the behavior of a new process after
policy publication.

## Managed Zygisk companion

This section describes compatibility with the earlier two-entry installation.

Replacement of a confirmed managed recipient prepares its ABI pair only from
authenticated incoming ZIP members. A separate durable marker precedes that
manager effect. Core and companion staging must both verify before PendingRestart;
missing/extra code or changed old source/grant retains uncertainty. Same-boot
restart keeps the old code and current journal-owned policy. Signed source and
exact promoted companion are checked before new-boot bootstrap; no silent live
refresh or reboot occurs.

A confirmed inert withdrawal stays withdrawn during a later paired Core source update.
The retained tombstone and signed new source bind the subsequent negative proof;
old source evidence cannot authorize new kernel admission. Historical publication,
withdrawal and Unknown receipts are preserved. The manager install hook supports bounded old-Core continuity below.
The [manual ZIP experiment](archive/2026-12-28-zygisk-runtime.md#returning-to-auto)
shows that the remaining withdrawal directory still prevents a standalone
Core upgrade, even after Auto has successfully selected KPM.
Core replacement still refuses incidental legacy retirement instead of deleting
a working installation. Explicit warned separate-module adoption is bounded as
described below; it does not claim automatic continuation.


## Standalone upgrades

The ordinary installer leaves standalone 0.x/1.x modules intact. On the
first boot with the full package, the [migration planner](../crates/core-daemon/src/server/backend_choice/offer.rs)
checks the actual running Core executable, manifest and installed files.
One recognized standalone family can coexist with the old Ports module.
Mixed independent families, competing staged modules, foreign owners and
unverified replacements do not qualify for automatic retirement.

For a compatible kernel destination, Core can prepare the move to Auto itself.
An enabled standalone KPM keeps KPM when eligible. An active Builtin takes
priority. An enabled standalone Zygisk installation needs a user decision.
The APK presents an eligible kernel alternative when available. Remaining
on Zygisk requires the injection warning. The offer itself only records that
the dialog was displayed. The choice goes through the regular writer.

The [pending switch](../crates/core-daemon/src/maintenance/zygisk_projection/bundled.rs)
holds the exact old inventory until verification. A kernel destination leaves
Core discovery passive. A Zygisk destination publishes the verified pair.
Only the captured old entries receive manager retirement markers. A worker
restart checks the same request and cannot turn a prepared handoff into
current Native delivery. The next device boot still has to establish the
actual recipient. This commonly takes two boots from 1.x, one for Core
and one for manager retirement. Configuration import is [independent](migration.md).

The earlier paired path also supports explicit warned adoption of a recognized old separate `vpnhide_zygisk`
module when the current Core source is passive. The prepared token retains the
exact owned live/staged legacy tree and file descriptors. The existing command
writer verifies the newly staged ABI pair from current Core payloads before a
separate durable retirement intent; only then may it create the old module's
fixed disable/remove markers. Old library bytes and user policy are retained.
Interrupted dispatch or retirement remains Unknown without manager replay. New
boot admission independently checks old retirement and actual promoted code;
neither marker creation nor exit zero proves existing hooks have exited. This
path requires the normal explicit injection warning and does not infer consent
from an installed module, imported preference or old payload. Standalone legacy installations without a trustworthy Core Native receipt still
need this explicit warning; module presence does not establish prior use.


## Old-Core install continuity

The manager-selected incoming daemon runs `install-handoff` as root before the
manager replaces the old Core tree. Fresh passive installs have no continuity
side effects. An unused old autoload payload is not published as standby.

For actual old root-autoload Zygisk use, the helper requires the exact latest
confirmed Native receipt and canonical policy, its current-boot owned grant,
old executable identity obtained from the root socket peer, complete old source,
and exact incoming passive Core/ABI bytes. Later user intent or an independent
hold refuses inheritance. The root manager authorizes this initial package
installation; the helper checks the actual closed layout and byte bindings, not
an app-supplied catalog as independent signing authority. Subsequent privileged
Core updates retain the existing signed-package contract.

The helper retains source/grant descriptors and serializes installers. It writes
immutable root-private `install-handoff/intent.json` before atomic same-filesystem
publication of a grant-free `modules_update/vpnhide_zygisk_runtime` pair. The
optional `published.json` records completed readback. It does not write canonical
policy, the live journal, old grant, old module markers or provider settings;
it neither runs a nested manager nor stops the old daemon. Core module metadata
retains control/activation compatibility for an old manager’s live metadata copy;
that metadata cannot make a passive Core an eligible recipient.

On a genuinely new boot, exact active pair, absent staged copy/grant and actual
running passive Core inode are checked before the existing command writer records
inherited intent. This is a separate private receipt, not a manufactured injection
warning. The original Native receipt and old grant remain historical. The
managed recipient still requires current-boot bootstrap and exact readback
before ordinary policy authorization. Compatible-kernel offers additionally need confirmed current
Zygisk policy and real kernel eligibility. No automatic family switch occurs.

Interrupted intent/publication is never dispatched again. Retry reads back the
exact existing pair or refuses; malformed/incomplete private records retain a
hold. A missing handoff for the last confirmed user Zygisk choice refuses startup
rather than silently selecting a kernel. An unconfirmed policy change or later non-Zygisk choice invalidates adoption;
a latest confirmed Zygisk receipt for the same old source retains current policy.
An already managed recipient must be updated through the paired Core updater;
a different manual Core-only install refuses to preserve the existing runtime.
Standalone legacy use without these Core receipts still requires warned adoption.
Filesystem fixtures cover these boundaries; real manager/SELinux/provider and
reboot acceptance remain separate. The secondary32 hook is excluded.
