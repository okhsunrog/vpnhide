# Zygisk placement and IPv4 records · 28 December 2026

Historical tests on Android 17. [RFC0007](../rfcs/0007-native-lifecycle.md#zygisk-packaging-experiment)
records the choice of release layout. The initial B prototype used a developer ZIP
with the libraries already present in the Core module and a temporary
selection path. D used the existing managed runtime. Both isolated their
test state from the regular Core installation. Neither test ZIP is a
distribution artifact.

## Module lifecycle

A small Zygisk library recorded its version, module directory identity and
process ID in a dedicated test application after specialization. The app
recorded its own process ID independently. The same library bytes were used
for both layouts at each version. The service probes counted starts for the
current boot. These checks extend the [service-only trials](2026-12-28-zygisk-service-startup.md).

| Observation | B, libraries inside Core | D, separate runtime |
|---|---|---|
| Only the main part updated, then rebooted | New library | Old library until the runtime also updated |
| Main entry disabled, then rebooted | No library callback | Runtime still produced a callback |
| KernelSU Next 3.4.2 without a provider | Service started | Service started |
| Magisk 31.1 without a provider | Core RPC unavailable | Core RPC available |

The partial update deliberately changed only the main part. The normal
paired updater was not used. On Cuttlefish x86-64 with QEMU/KVM the
combined Core service returned when a provider was restored. The module
and settings were unchanged. NeoZygisk 2.3 debug, NeoZygisk 2.4 release,
Zygisk Next 1.5.3 and ReZygisk 1.0.0 each delivered both callbacks in five
fresh starts. This tested discovery and RPC with an x86-64 service build,
not ARM Native filtering.

On Pixel 7 Pro both callbacks were missing with NeoZygisk 2.3 debug even
though its inventory listed the modules. Both returned with 2.4 release.
The result reproduced on a second switch between the two builds.

## Core activation on Pixel

The ARM64 pilots used the RPC 53 APK from `1118fc87`, Core based on
`2a00ec84`, KernelSU Next 3.4.2, NeoZygisk 2.4 and Vector 2.2. Only
VPN Hide itself had the Native role. The optional path checks were on.

- B's first prototype stopped before probing the worker on the second
  boot because the previous authorization had expired. In a second
  prototype an exact match to the previously recorded owner allowed a
  fresh observation with no active grant. The new boot received a new
  grant. The existing migration installer refused a combined-to-combined
  reinstall while Zygisk was selected. After returning to Auto, the second
  prototype accepted a passive ZIP. The [later trial](#switching-without-reinstalling-core)
  tested publication and withdrawal inside a single installation.
- D rejected both entry and exit at the original mode 0777 of the
  root-owned modules directory under a 0700 parent. Temporarily restricting
  the same directory to 0755 allowed both operations with unchanged Core
  checks. The original permissions were restored. Disabling Core alone left
  the runtime in the provider's inventory with an expired grant. Manual
  installation of a different Core image was refused both while active and
  [after withdrawal](2026-12-28-zygisk-runtime.md#returning-to-auto).

## IPv4 address count

[1.3.1](https://github.com/okhsunrog/vpnhide/blob/v1.3.1/crates/checks/src/lib.rs#L253-L281)
enumerated a preallocated buffer. The current [collector](../../crates/checks/src/address.rs)
also measures the two size queries around the read. With the original
library both B and D passed the libc list check and failed the size check.
The same ARM64 B prototype then ran with the updated [ioctl handler](../../zygisk/src/hooks/ifconf.rs).
The Core executable, APK, settings and assessment code stayed fixed.

| Library | Full runs | Result |
|---|---:|---|
| Original | 3 | 21/22 each, libc `IfconfSize` leaked |
| Updated, first boot | 6 | 22/22 each |
| Updated, second boot | 4 | 22/22 each |

The direct syscall control still saw the fixture, as expected by the
[coverage model](../../crates/diagnostic-model/src/coverage.rs). A separate
Linux network namespace exercised the handler with real ioctls and 192
buffer capacities across three address sets. These included repeated
addresses on an interface, short buffers and a list larger than the stack
buffer. ARMv7 was cross-built only.

One preliminary kmod boot needed an explicit Repair to confirm delivery
before the original Zygisk test. After the ten successful Zygisk runs,
disabling NeoZygisk and rebooting preserved the user's choice. KernelSU
still started Core but no Native implementation was applied. Enabling
the same provider and rebooting restored Zygisk with a fresh authorization
and 22/22 without Repair or a ZIP reinstall.

## Switching without reinstalling Core

A separate B prototype based on `49baaae4` started with one Core entry.
The installation ZIP contained passive libraries only. The test removed
the installer input from the device after the initial install. To publish,
the prototype copied the verified ABI files into a temporary directory
inside Core and renamed it to `zygisk/`. Withdrawal renamed the complete
directory out of discovery before removing it. Neither operation invoked
the manager. The module directory, executable and payloads kept the same
file identities. Executable, manifest, payload and settings hashes matched
throughout. There was no second module or staged Core update.

### Pixel 7 Pro

The ARM64 trial reused the APK and provider setup above. The test client
ran under the APK UID and used RPC 53, including the normal warning
acknowledgment. Only the diagnostic app had the Native role. The prototype
used a separate state directory and the regular diagnostic worker. Both
ARM libraries matched the manifest. Only ARM64 executed.

| Step | Top-level directory | Applied Native | Self-test |
|---|---|---|---|
| Fresh Auto | Absent | kmod | 22/22 |
| Choose Zygisk | Present | kmod, restart pending | Previous result retained |
| Reboot | Present | Zygisk | 22/22 on startup and two new runs |
| Choose Auto | Absent | Zygisk, restart pending | A new run still passed 22/22 |
| Reboot | Absent | kmod | 22/22 on startup and a new run |

After withdrawal NeoZygisk still listed the Core module until the reboot.
The next boot reported the old authorization as `PriorBoot`, with no
active Zygisk recipient. The kernel module was present again. No manual
Repair was needed in this cycle.

Selecting Zygisk and then Auto before the reboot removed the directory
and cleared the pending state immediately. The next boot kept kmod and
passed 22/22. The existing [choice list](../../crates/core-rpc/src/backend_choice.rs)
offers only Auto when leaving active Zygisk. Once withdrawal is pending
it offers no further choice until reboot. The reverse cancellation below
was a directory experiment on x86-64.

A second entry started with KPM in Auto. A new run while Zygisk was
pending still passed 22/22 on KPM. After reboot Zygisk passed three
times. A further reboot with no edits kept the published libraries,
issued a new boot-specific grant and passed two more runs.

Leaving Zygisk for Auto selected kmod even though KPM had been working
before entry. The [previous kernel hint](../../crates/core-daemon/src/journal.rs)
comes from the last Native startup. Zygisk supplies no kernel hint, so
[Auto ranking](../../crates/core-daemon/src/payloads/selection.rs) favors
eligible kmod. Selecting KPM manually then took one more reboot.
Selecting Auto again kept KPM. This is a limitation of the available
choices when a user wants to return specifically to KPM.

All 20 distinct sessions passed 22/22 within the selected backend's
coverage, including nine on Zygisk, seven on kmod and four on KPM.
The 21 filesystem snapshots spanned nine boots of one trial installation.
Installing the prototype and restoring the original software were outside
the switching series.

### Cuttlefish x86-64

QEMU used KVM. Magisk 31.1 ran the same directory operations through a
test helper in the module service context. A small x86-64 library
recorded discovery in the test app as described above. The service
answered RPC 53. The guest had no supported Native backend. This
experiment covers the provider and service lifecycle only.

| Magisk with built-in provider | Matching callbacks in fresh processes |
|---|---:|
| Publish before reboot, two cycles | 0/4 |
| Reboot with directory present | 6/6 |
| Withdraw before reboot, two cycles | 4/4 |
| Reboot with directory absent | 0/6 |
| Publish then cancel before reboot | 0/3 after reboot |
| Withdraw then cancel before reboot | 3/3 after reboot |

With the built-in provider disabled and no external provider, the passive
layout still served RPC. With the directory present there was no Core
process and three RPC connections failed. Restoring the provider and
rebooting restored RPC and three callbacks in three new processes. A
simulated pending manager update blocked publication before any change.
The guest used one test installation over 13 boots. All 26 filesystem
snapshots agreed on the installed files and settings.

These trials establish the reboot boundary and feasibility of switching
in place. The prototype does not provide recovery between directory
publication and preference persistence. It did not test a signed Core
upgrade, general app targeting, migration or a second ABI at runtime.

## Integrated switching and recovery

The production chooser in `a7ceb849` added direct exit to Auto, kmod or
KPM. The combined directory and the APK warning use the existing RPC 53
request. Tests below include an isolated build that can terminate its
worker or installer at a specified persistence boundary. That facility
is absent from production Android builds.

On Pixel 7 Pro with KernelSU Next, the interrupted choice kept its prior
value before the directory rename. After the rename the restarted worker
confirmed the changed choice without resubmission. An interruption during
the installer's publication aborted the update and left the old process
working. The next successful update preserved an explicit rule for a
separate test application and received a fresh grant on the next boot.

A process restart after the exit request could renew the running Zygisk
grant. The historical installer check mistook that newer operation number
for a new choice. Core `1957a9aa` recovered the preserved failing state
on upgrade. With the same non-self rule, terminating the ordinary worker
again after requesting KPM reproduced the operation order. The old
session still passed 22/22 with Zygisk, then KPM passed three times after
one reboot. Direct exit to kmod passed twice. No second module was staged.

Cuttlefish ARM64 with QEMU TCG, KernelSU Next, NeoZygisk 2.4 and Vector 2.2
started in kmod, entered Zygisk, installed a Core update with different
library hashes, and returned directly to kmod. All three states with
path hiding enabled reached 22/22 after startup. Cold worker start and
stop deadlines were exceeded during heavy guest activity. The guest's
automatic system report was stopped during these trials. Production
timeouts were unchanged.

The x86-64 KVM guest used Magisk 31.1, a test build of the service for
x86-64 and the ARM catalog. Reproduced interruption before and after
rename in both directions, update refusal during installer failure,
successful update and exit via Auto. With Magisk's built-in provider,
the unsupported library produced an empty `zygisk/unloaded` marker.
Both exit and installation refused it until the fix in `e98e9776`.
Updating the same installation and withdrawing the directory then worked.
The guest did not establish ARM hook coverage.

During one Pixel 7 Pro boot the selection required both Zygisk ABIs on a
64-bit-only device. A paired experiment on that phone ran the two
inventory functions under the same process churn. The earlier scan
reported an ARM32 requirement 26 out of 750 times, each with a vanished
PID. The revised scan in `317ed7be` reported zero. A missing 64-bit
zygote, a live secondary zygote or an unreadable process that remains
present still requires the conservative result. The failing boot did not
record the exact process that disappeared.
