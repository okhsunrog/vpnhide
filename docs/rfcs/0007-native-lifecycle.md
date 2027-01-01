# 0007 · Native selection, continuity and Zygisk

**Decision · 15 December 2026.** Replaces selection and transition policy in
[0001](0001-automatic-gki-kmi-selection.md), [0003](0003-conditional-zygisk-publication.md)
and [0005](0005-unified-backend-lifecycle-policy.md) where they conflict. Keep
artifact, ownership, explicit consent and recovery safeguards. The
[28 December decision](#zygisk-packaging-experiment) selects the layout.
Installer qualification remains separate.

## One Native family

```rust
enum BackendPreference { Auto, Kmod, Kpm, Zygisk }
enum NativeBackend { Builtin, Kmod, Kpm, Zygisk }
enum LoadableKernelBackend { Kmod, Kpm }
```

The implemented preference type excludes Builtin from manual requests.
Only kmod and KPM can appear in a kernel load intent. Same-boot pins remain
a distinct internal input. See the [implementation reference](../core-architecture.md#backend-preference)
for the current rules. An in-tree driver comes with the kernel.
Expose its status and version when known. Do not put it in the manual list.
Keep the stored preference even when Builtin takes precedence. Distinguish the
user's selection, observed owner, actual policy delivery and next-boot change.
An expected override is explainable without showing “unverified” forever.

| Situation | Agreed behavior |
|---|---|
| Conflict, untrusted ownership or possibly unfinished activation | Establish safe ownership before competing activation. Never test coexistence on a phone. Preserve independent functions. |
| Compatible Builtin present | Prefer it over Auto or manual selection when safe. Do not load kmod or KPM alongside it. If prior Zygisk use needs retirement, resolve that boundary first. |
| Builtin present but unusable | Explain the incompatibility. No competing native load. |
| Builtin disappears on a later kernel | Re-evaluate the saved preference against current conditions. A stored name alone cannot authorize an unsafe or new Zygisk activation. |
| Explicit kmod or KPM | Honor the choice when available. Explain a missing prerequisite and offer a deliberate change if unavailable. |
| Auto with working compatible kmod or KPM | Keep it. Do not replace working KPM merely because kmod is now eligible. |
| Fresh Auto or previous choice no longer viable | Prefer compatible Builtin, then eligible kmod, then KPM when the required environment is already available. No automatic external runtime installation or boot modification. |
| No suitable kernel alternative | Offer Zygisk with an informed choice and prerequisites. An observed provider or imported config alone is insufficient. |
| User leaves Zygisk with no alternative | Allow withdrawal and return to Auto. Explain missing Native after the transition. Do not trap the user in the old choice. |

## When a choice may change

- A kernel change includes a user-installed custom kernel. Re-evaluate actual
  compatibility, preserve what works and show one informational explanation of
  a successful automatic change on the next app visit.
- Automatic selection can proceed past an ineligible candidate or a proven
  no-effect refusal only when the previous executor is finished, absence of
  conflicting effects is established and remaining checks pass. An arbitrary
  nonzero exit, timeout or missing observation is insufficient.
- After activation, partial coverage and failed diagnostics never initiate
  a chain of replacements. Keep useful coverage and explain measured impact
  under [0008](0008-self-test-and-dashboard.md).
- Switching an active family requires a user-controlled reboot. Until then keep
  the current working setup where safe and show what will change. A prepared
  change is not an active backend. Do not automatically reboot.
- Keep the KMI and artifact verification requirements of 0001. No modification
  of candidate bytes or bypass of loader checks. Approval of this policy does
  not admit experimental preflight into production.

## 28 December 2026 · kernel page size

Defer separate 16 KiB kernel modules beyond 2.0. The
[loader tests](../archive/2026-12-28-gki-ddk.md#final-package-and-separate-16-kib-experiment)
establish a real compatibility difference but do not measure demand.
Keep 16 KiB alignment for userspace binaries. Record the system page size
in [state exports](../debug-bundle.md) independently of Core availability.

## 28 December 2026 · experimental 6.12 generation selection

The 1.3.1 release had one `android16-6.12` payload. In this experiment a
single Core ZIP includes the existing generation 6 path and a new
`android16-6.12-kg7` profile for generation 7. The [loader trials](../archive/2026-12-28-gki-ddk.md#android-16-kmi-generation-7)
explain why one binary cannot serve both. The SHA and version checks for
the chosen file stay in force. The CFI configuration must match the DDK
before either 6.12 profile is eligible.

An explicit generation in the Android 16 kernel release excludes other
generations within that family. A contrary live module vetoes selection.
Without a generation, require the existing complete, distinct live module
quorum to agree on one. Neither patch level nor list order breaks a tie.

### 1 January 2027 · numbered GKI releases on 5.10 and 5.15

These catalogs contain one payload per Android branch. A complete
[GKI release](https://source.android.com/docs/core/architecture/kernel/gki-versioning)
such as `5.15.197-android13-2` selects that branch even when vendor modules
omit the Android label. A bare Android token or a number elsewhere in a
custom suffix cannot settle a tie. The existing live-module quorum can
still resolve an otherwise ambiguous release. Conflicting evidence still
vetoes selection, including evidence from a partial inventory. Auto and
manual kmod use the same resolver. The loader still checks the selected
file. No other branch is tried on a failed load.

Manifest schema 2 requires all eight profiles. Schema 1 remains readable
with exactly the seven original profiles in a complete bundle. A reader
that only understands schema 1 cannot stage a schema 2 target. Verify a
root-manager upgrade and recovery on a device before adopting this layout.

## Zygisk user contract

One public Core ZIP, no independent activator or user-managed second policy.
Preserve an existing working choice on compatible updates. For a released 1.x
Zygisk installation with a genuinely usable kernel alternative, **offer a
choice** during migration. Do not silently switch or repeatedly prompt. Without
a viable alternative skip the comparison. Confirm ambiguous ownership or new
use explicitly. Maintain a way to leave Zygisk independent of an upgrade offer.

After ordinary settings changes explain that affected apps need a restart.
[1.3.1 behavior](https://github.com/okhsunrog/vpnhide/blob/v1.3.1/docs/help/ru/saving-applying.md#L23-L37)
is sufficient. Do not require a census of running apps or proof that all old
processes consumed new settings. A missing census does not prove old effects
have ceased. Keep the checks required to prevent activation conflicts.

Store the current identity and unfinished transitions needed for safe recovery.
A fixed history of successful transitions must not create a lifetime switch or
update limit. Represent installation, pending maintenance and measured health
separately. Do not assume deleting an installed file unloads running code.

## Direct Zygisk policy experiment

**29 December 2026.** After the [device trials](../archive/2026-12-29-zygisk-direct-policy.md)
the maintainer approved merging direct policy publication (D) into main. Packaging stays [B](#zygisk-packaging-experiment), with one Core entry.
The earlier experiment that used a separate runtime also called that layout D.
This experiment changes when Core authorizes the library, independently of
where it is installed.

With Magisk 31.1 on Pixel 7 Pro the module received the app callback. Its
loaded library was a memory copy and its descriptor was already closed.
The [provider loads the library before the callback](https://github.com/topjohnwu/Magisk/blob/v31.1/native/src/core/zygisk/module.cpp#L323-L359).
Requiring that descriptor prevented activation on an otherwise working provider.
The released [1.3.1 module](https://github.com/okhsunrog/vpnhide/blob/v1.3.1/zygisk/src/lib.rs)
read its settings locally at process startup.

The following replaces the mapped-image and pre-activation
worker requirements in [0003](0003-conditional-zygisk-publication.md#state-and-durable-boundaries)
and [0005](0005-unified-backend-lifecycle-policy.md#zygisk-continuity-and-explicit-selection).

- Preserve explicit consent, reboot boundaries, kernel exclusion, recovery
  and ownership checks. Validate the installed ABI pair against Core's
  catalog. A missing or changed recipient cannot receive the policy.
- Publish the existing boot-scoped authorization. Each process validates the
  envelope, boot and policy format locally. No process needs a companion
  connection or a reply from Core to start.
- Run the ordinary self-test after publication. Successful delivery establishes
  what a new process can read. Only a test result describes measured behavior.
  It covers the worker's ABI and cannot establish which payload or settings
  an already-running app consumed.

A lighter mandatory handshake (C) could identify a cooperating library build
before publication. It still makes startup depend on an extra exchange. D
accepts that an older compatible library cached by a provider can remain in
use until reboot. No live refresh, automatic fallback or proof of the bytes
mapped in every app is promised.

## Zygisk packaging experiment

**Decision · 28 December 2026.** Use B, one installed `vpnhide_core`
module with a conditional top-level `zygisk/` directory. The distributed
ZIP keeps the ABI libraries in `payloads/zygisk/`. Fresh Auto and kernel
choices leave them there. Only an explicit, informed Native Zygisk choice
publishes the verified libraries where the provider discovers them.
Leaving Zygisk withdraws that directory. Neither switch should require a
ZIP install or a second entry in the root manager.

Changing families takes a reboot. Show the choice prepared for the next
boot separately from the running backend. A provider can keep using
libraries after their directory disappears. Preserve the current owner's
policy until the boot boundary. Each boot requires a fresh authorization.
A directory or a previous boot's grant cannot supply it. The
[direct policy experiment](#direct-zygisk-policy-experiment) changes the
evidence used before publication.

**Exit choice · 28 December 2026.** Offer Auto, kmod and KPM when leaving
authorized Zygisk. Check an explicit destination before withdrawing the
directory. Auto remains available without a compatible kernel. Returning
specifically to KPM must not require a detour through kmod.

New installations use B. The old paired path remains scoped to earlier
managed installations and their recovery. See the [implementation](../core-maintenance.md#conditional-zygisk-directory).

**Prerequisite decision · 28 December 2026.** Full operation requires a
working Zygisk provider for the supported Java setup, including when the
Native backend runs in the kernel. Losing Core RPC when Magisk skips a
module containing `zygisk/` is an accepted limitation until the user
restores a provider and reboots. Do not introduce a second service just to
keep Core available in that case. An external provider can work with
Magisk's built-in toggle off. A failed RPC alone cannot identify the cause.
This prerequisite does not grant consent to load VPN Hide's own Native
Zygisk backend. See the [device comparison](../archive/2026-12-28-zygisk-layout-comparison.md).

The comparison considered these layouts.

| Alternative | Value | Risk to measure |
|---|---|---|
| B · one installed module with conditional contents (chosen) | One version and one update/removal path | Core service startup, disablement, recovery and upgrade when the provider changes |
| D · Core builds and stages a managed runtime locally (earlier installations) | Core can remain independent of provider startup | Second manager entry and interrupted paired operations |
| E · CI packages a nested runtime ZIP | Same public download and possible manual recovery from the app | Pair compatibility, installation and recovery still require verification |

An always-present top-level Zygisk directory has different startup and consent
properties. A separately published user ZIP would reintroduce a setup decision.
Neither is the preferred default. Do not infer the result from Magisk alone.
In the inspected revisions [Magisk filters its module list](https://github.com/topjohnwu/Magisk/blob/33bfff7ce750c27f157ddb4580e36bf842d6d95b/native/src/core/module.rs#L718-L730)
and [uses it for service scripts](https://github.com/topjohnwu/Magisk/blob/33bfff7ce750c27f157ddb4580e36bf842d6d95b/native/src/core/bootstages.rs#L158-L160).
NeoZygisk [checks the caller](https://github.com/JingMatrix/NeoZygisk/blob/edfa820a79d8f0ab39a29c5c2be0f03a6fc58851/loader/src/ptracer/stage.cpp#L237-L242)
and [can dispatch those scripts itself](https://github.com/JingMatrix/NeoZygisk/blob/edfa820a79d8f0ab39a29c5c2be0f03a6fc58851/loader/src/ptracer/stage.cpp#L576-L584).
[ZygiskNext requirements](https://github.com/Dr-TSNG/ZygiskNext#magisk) alone do
not establish service behavior. Library discovery and Core startup are separate.

Use a harmless service probe first. Compare Magisk with the built-in provider,
Magisk with each external provider separately, KernelSU Next with an external
provider, and a Core-only control. Include APatch where supported. Record actual
versions, service launch count, RPC readiness, settings retention, update, user
disablement and return to another family. Keep qualification specific to
each tested combination.

## ABI and compatibility

Ship ARM64 and ARM32 support for APK and Zygisk. Kernel backends remain ARM64.
On a 64-bit-only system there is no secondary ABI to verify. On a mixed system
the provisional decision is to report the verified scope, without requiring a
second diagnostic process to admit the working ABI. Missing evidence is never a
pass for that ABI. Keep the secondary launcher out of 2.0. See the [deferred
device and QEMU checks](../../ROADMAP.md#open-experiments).
