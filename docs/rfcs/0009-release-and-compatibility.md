# 0009 · Releases, installation and compatibility

**Decision · 15 December 2026.** This supersedes [0004](0004-core-attention-notifications.md)
for scheduling update checks. The [release procedure](../releasing.md) still
describes existing tooling. Do not cut a release based on this design.

## One sequence, two installable artifacts

Use one monotonically increasing sequence of stable releases and numeric
`vX.Y.Z` tags. Each changed component takes the release number. An unchanged
component keeps **its previous version, versionCode and exact signed bytes**.
Skipped numbers are expected. Do not create a third independently managed
“installed bundle version”. Track the actual APK and Core separately.

| Public tag | APK | Core | Existing user action |
|---|---|---|---|
| v2.0.0 | 2.0.0 | 2.0.0 | Initial 2.0 installation or migration |
| v2.0.1 | 2.0.1 | 2.0.0 | Update APK only |
| v2.0.2 | 2.0.1 | 2.0.2 | Update Core only |
| v2.0.3 | 2.0.1 | 2.0.3 | Update Core only |
| v2.1.0 | 2.1.0 | 2.1.0 | Both in this example because the RPC changed incompatibly |

Every stable release publishes a compatible pair, `vpnhide.apk` and the full
`vpnhide-core.zip`. Metadata may accompany them. No separate public backend
download is required. Name the changed component(s), retained versions, required
actions and restart scope in release notes. The maintainer chooses release
scope. Changes to shared source may require both artifacts. Verify the pair,
the origin of reused assets and their original signatures and digests.
A re-upload date or new release tag must not imply a new executable build.

Old clients [from 0.5.0](https://github.com/okhsunrog/vpnhide/blob/v0.5.0/lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/UpdateChecker.kt#L84-L96)
through [1.3.1](https://github.com/okhsunrog/vpnhide/blob/v1.3.1/lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/UpdateChecker.kt#L145-L162)
read the latest numeric tag and look for an APK. A Core-only release must
remain discoverable even years after 2.0.0. New clients compare their own
installed versions to the advertised **component** versions. Preserve the old
module identities in legacy feeds. Never offer Core as an in-place replacement
under another module's ID.

## 2.0 release candidates

The maintainer chose an opt-in GitHub Pre-release for the 1.x → 2.0 transition.
Use exact tags `v2.0.0-rc.N`, with N from 1 through 99. Ship both components
with the same label and code 19900 + N. This leaves 10301 < RC < 20000.
RPC compatibility and the signed Core build sequence remain independent.

Share the specific GitHub release page with volunteers. Only a manual install
selects a candidate. Keep one stable update feed and leave the legacy feeds
alone. A candidate APK knows its own Core download and signed descriptor even
before the first 2.x announcement. After a later candidate APK is installed,
it can offer its matching Core over an earlier candidate. A published stable
pair supersedes every candidate in either installation order. No channel
selector, subscription or automatic installation is needed.

See the [candidate procedure](../releasing.md#20-release-candidates).

## Compatibility boundaries

- Compatible APK and Core versions can differ without a warning. A UI fix must
  not force a Core update or reboot. Identify whether the code loaded by
  system_server changed. A Core-only fix must not require another APK.
- Support a bounded RPC compatibility window. Additive features can require a
  newer component without disabling basic operations. For an incompatible
  change require the compatible pair, disable unsafe edits and keep recovery
  and version guidance available in either update order.
- Preferred design for review: keep the typed Rust client, tarpc and JSON.
  Only break the base generation on incompatible changes. Negotiate optional
  capabilities with a stable handshake. Unknown optional capabilities can be
  ignored. Unknown mandatory semantics cannot become success. Avoid full
  replacement by an older client that drops unfamiliar fields. Cross-test old
  and new clients/servers with independent messages. Exact handshake format,
  generation numbers and transition window remain open.
- Version the in-tree driver independently from Linux, APK and Core. Support
  older drivers whose implementation version is unknown when their actual
  contract is compatible. A new APK RPC number alone never requires a kernel
  rebuild. Keep native wire, on-disk settings and supervisor readiness independent.
  Revisit Zygisk runtime compatibility after the packaging trial.
- Keep existing trust, signature, artifact identity and rollback checks.
  A release number is not an executable authorization. Decide the signed metadata
  layout and component-specific build floors before reusing a signed artifact
  from an earlier workflow. Do not regenerate signatures just to change a tag.

## Updates and notifications

**30 December 2026 · Component checks.** Announce both builds in
[`update-json/release.json`](../releasing.md#unified-distribution-and-legacy-feeds).
The foreground caches successful announcements and recomputes the offer
when the connected worker changes. A known staged Core waits for reboot
before another standalone ZIP offer. A staged module's version does not
identify the running worker. WorkManager reuses current module facts when
available and reads only the greeting on a cold start. A missing worker
cannot rule out an APK update. Do not
offer a standalone Core downgrade or an incompatible ZIP to the running APK.
The existing numeric tag and public pair remain discoverable by 1.x clients.
The feed contains no device data and authorizes no installation.

**31 December 2026 · Core installation.** Keep both
[installation methods](../core-maintenance.md#installation-from-the-apk)
for initial setup, repair and compatible Core updates. Use one primary action.
Default to confirmation in the root manager without granting VPN Hide root.
Offer direct installation through the selected manager's CLI as an explicit
opt-in. Show the choice alongside the action and in Settings → Updates.
Remember it in the APK. Never probe root on startup, choose a method based
on the presence of a grant, or switch methods automatically. Choosing a
method does not start installation. Ask which manager to use if ambiguous.

Both methods require the same authenticated download. No local ZIP picker.
If the manager cannot be reached, offer a manual download for installation in
the manager. Never offer an unverified workaround for a rejected package.
Opening the manager or completing a CLI call cannot confirm a running Core.
Check module state on return and the running build on reconnection.
Remove new submissions from the old APK updater. Retain the existing wire
contract and recovery for previously admitted work. Review further retirement
separately. Revisit the two choices after field feedback. No new usage tracking.

The APK owns optional network checks for both components and displays Android
notifications. Reuse WorkManager, permission handling, settings and deduplication.
Keep checking possible when the daemon is absent. A network failure does not
establish that versions are current. Distinguish an available update from a
required compatibility repair. Root-manager notifications should follow the
actual Core version even when the project publishes an APK-only release.

No unattended installation or automatic reboot. Normal 2.0 update path: explicit
APK installation and the root manager's full ZIP installation as needed. Keep
the previous working setup until the replacement is safely prepared. Updating
both need not be physically atomic. A user must be able to interrupt, reconnect
and complete either order without relying on a compatible RPC to repair that RPC.
Keep restrictions of the earlier managed updater confined to that path.

Bundling Core inside the APK, cross-RPC live replacement and a new background
update engine are not 2.0 prerequisites. Core is
the source for operational health. Whether and how it signals the APK about
persistent problems is open. Do not turn temporary recovery into a stream of
notifications.

## Installation and migration

- Prepare an automatic transition from released 0.x/1.x after the user's
  installation action. Preserve package choices and credentials appropriately.
  Keep [direct legacy readers](../migration.md) in later 2.x versions. Do not
  require installing intermediate versions. Retire only recognized obsolete
  components after verifying their replacement. Preserve unresolved sources.
- Exercise 0.7.1, early and late 1.x, clean installs and updates with and without
  Ports. Include Zygisk plus Ports, disabled old modules, mixed profiles, loss
  of the client, interrupted manager work and an unsupported system. Follow
  [0007](0007-native-lifecycle.md) for existing Zygisk users.
- The APK is required for normal use in this cycle. Check both install orders,
  including a boot before APK installation. A socket rebind alone does not
  establish Native or Java readiness. Long-term APK-less operation and trust
  after reinstalling a differently signed APK need a separate decision.
- No promise to migrate every unpublished 2.0 journal schema. Define a safe
  transition for test devices that preserves user config and outstanding
  ownership/recovery evidence. Do not erase an unknown operation to permit a load.
- Separate UI preference reset, VPN Hide policy reset and full removal. Reset
  must not strand stale policy. Full removal includes owned settings, secrets
  and components, respects manager ownership and explains any reboot. Leave
  external providers and the user's kernel alone. See the
  [implementation order](../core-module-lifecycle.md#disable-and-removal).
- **29 December · Reset hiding settings.** Clear user-selected apps, per-app
  roles and overrides, Ports rules, hidden apps and exceptions, including
  entries for uninstalled apps. Restore the default auto-hide and optional
  protection settings. Auto-hide can discover installed VPN clients again.
  Keep the managed self-test target, Core installation, backend preference,
  KPM credential, logging preferences and interface settings. This lets
  users start over without repeating setup. See the [reset implementation](../config-coordinator.md).
- **29 December decision.** Removing only Core through a root manager preserves
  user settings for repair or reinstallation. Full erasure requires an explicit
  action in VPN Hide. Keep Core free of an `uninstall.sh` handler. Reinstalling
  with a [confirmed Zygisk choice](../core-maintenance.md#conditional-zygisk-directory)
  uses the new ZIP's libraries without inheriting the previous boot's grant.
- **29 December · full removal (option A).** Cancelling the confirmation in
  VPN Hide changes nothing. Warn before confirmation that Core starts erasing
  rules, the saved KPM key and private state as soon as it accepts the request.
  Cancelling Android's uninstall prompt keeps the APK. Undoing the removal
  mark in the root manager keeps the module. Neither restores erased data.
  Do not retain a rollback copy or defer erasure to the next boot, when Core
  may no longer run. See the [cancellation tests](../archive/2026-12-29-android-qualification.md#reset-and-removal).

## Later work

Telemetry would be a change from the published no-telemetry promise. If pursued,
ask on first install **and** upgrade from pre-consent versions. Respect refusal
and allow a later change. Exact model and firmware matter for OEM diagnosis.
Include the [system page size](0007-native-lifecycle.md#28-december-2026--kernel-page-size)
in the future field review to measure demand for other kernel builds.
Review fields, linkage, transport, retention and language before claiming
anonymity or shipping collection. Keep operational counters, aggregate analytics
and explicitly shared support reports separate.

Per-app troubleshooting is a possible 2.1 feature. Use local structured
evidence first. [PR 367](https://github.com/okhsunrog/vpnhide/pull/367) is an
unmerged support sketch tied to the old routing gate. Do not make a cloud service
a prerequisite for setup, protection or self-tests. Do not send private messages,
package inventories, logs or credentials as implicit usage statistics.
