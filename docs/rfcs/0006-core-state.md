# 0006 · Core state and recovery

**Decision · 15 December 2026.** Ordinary saves use variant D. This replaces the
general receipt-history requirement for ordinary settings, including any such
requirement in earlier RFCs. Implementation is pending. See [running code](../core-architecture.md)
and [work index](../../ROADMAP.md). Rust names below illustrate the model.

## Why this boundary

[1.3.1](https://github.com/okhsunrog/vpnhide/blob/v1.3.1/docs/root-mutation-transport.md)
ran short-lived privileged commands. One durable record fenced a late su launch
and recorded the last command's lifetime. Kotlin coordinated the larger operation.
A persistent worker can own a Save after its client disappears. The user needs
their choices restored and the present outcome explained. Reconstructing which
instance first applied a rule rarely helps.

At the review baseline, changing a single toggle with 100 synthetic Java targets
and 64 retained operations generated about 11.8 MB of process writes for a roughly
13 KB canonical file. This was an isolated host measurement using process
`wchar`, without Native or Ports. It does not measure phone latency or flash wear.
Repeating old candidates on every write is avoidable regardless of storage engine.

## Owners and lifetime

| Data | Lifetime and owner |
|---|---|
| Package settings, roles, explicit exceptions, debug intent | Portable canonical JSON, one Core writer. LSPosed reads directly. Preserve the released interchange format. |
| Manual backend preference, last working choice | Device-local. The latter is a hint, rechecked on boot. |
| Current kernel ownership, incomplete load and possible conflicting effects | Keep the minimum evidence needed across worker restarts within the same device boot. Check real boot identity. |
| Incomplete installer, retirement, update, migration, reset or cleanup | Specialized durable records until the affected component can safely settle. Some effects survive reboot. |
| Credentials, package trust and rollback floor | Dedicated protected storage. Keep secret material out of config exports, operation metadata and logs. |
| Current component state, in-flight work, assessment | In memory. Re-observe after worker restart. Bound technical logs separately. |
| Drafts and UI preferences | APK. Preserve drafts across Activity recreation. APK removal may discard local UI preferences. |

## Ordinary Save

1. Submit typed, scoped changes. Serialize mutations under one owner, with
   bounded admission. A caller disappearing after admission does not cancel
   execution. Reject stale queued work before it can have a late effect.
2. Apply edits to fresh state. Do not write an entire stale screen snapshot.
   Preserve unrelated fields, profiles, manual exceptions and later draft edits.
   Broad import/reset requires an explicit command. Keep conflict protection for
   valuable edits without persisting per-field revision history.
3. Validate shape, ownership and knowable limits. Keep immediate picker feedback
   and final checks in Core. A missing backend alone must not prevent Save.
   Refuse a known overflow before committing. For incomplete observations keep
   known working rules and explicitly defer affected delivery. Never project a
   partial inventory as an authoritative empty one.
4. Commit changed JSON atomically with correct metadata and durability. Publish
   saved values only after confirmation. A failure before replacement preserves
   the old file. On uncertain post-rename sync, re-read and establish durability
   before another write. A damaged or unsupported file must not become defaults.
5. Derive and apply only affected component policies. Report the result of
   Native and Ports independently, including IPv4/IPv6 disagreement. A known
   delivery failure leaves the user's successful Save intact. A failed component
   may be retried even when its desired JSON is unchanged.
6. Return a typed result and publish state. Keep bounded progress while active.
   No ordinary operation history on disk **or in memory**. No durable ID
   allocation, replay queue or terminal receipt lookup for every Save.

A disconnected client reconnects and reads current state. If work might still
be pending it waits for fresh settled state. Never blindly resend a command,
clear a newer draft, or manufacture a definitive past result. A transport timeout
does not establish rejection. The precise reconnect barrier and conflict policy
for two writers changing the same field remain design choices.

## Reconciliation

```rust
// Conceptual domain types. Keep the existing wire adapters until cutover.
enum Delivery {
    Unknown,
    Pending,
    Applying,
    Applied(PolicyIdentity),
    RestartRequired(RestartScope),
    Unavailable(SetupReason),
    Failed(ApplyError),
}
struct Runtime {
    native: NativeRuntime,
    ports_v4: Delivery,
    ports_v6: Delivery,
    framework: FrameworkState,
}
```

Compare the desired projection with a confirmed delivery for the **same current
recipient**. A Java-only edit should not cause a firewall rewrite. A new UID can
require one even when JSON is unchanged. Invalidate previous delivery on lost
ownership, receiver restart, external rule replacement or failed reapplication.
Do not infer success from a file, an old receipt or equality of user config alone.

On startup, read current intent, resolve incomplete maintenance, inspect actual
owners, then reconcile independent components when ready. Retry transient
failures within bounds. Unsupported prerequisites wait for a relevant change.
An unknown installer effect blocks a conflicting transition until resolved.
Keep unrelated functions available where dependencies permit. Preserve the
reason and the safe next action. An unresolved disk write is a genuine dependency
for consumers that need confirmed settings.

Retain a single state publication and distinct worker epoch, publication revision,
configuration revision and device boot ID. Revisions may be scoped to an epoch.
Observers, diagnostic collectors and capture jobs return identified results.
Reject late results without blocking reads while a long operation runs.

## Package changes and drafts

- Resolve per-profile UIDs afresh on installation, removal or replacement. Remove
  stale runtime assignments. Retain the package's desired settings until explicit
  deletion. A missing scan can also mean temporary profile unavailability.
- Permit clearing a missing package in the manual list and in the cleanup UI.
  A removed draft row must display unchecked until Save or Cancel. See
  [issue 377](https://github.com/okhsunrog/vpnhide/issues/377).
- Keep Save/Cancel and configured rows stationary while editing. Agent Bridge is
  a developer client. Account for Core's own changes even when nobody else is
  editing. [Released editor behavior](https://github.com/okhsunrog/vpnhide/pull/233).
- Allow for opt-in rules such as applying selected roles to new matches of the
  Russian-app filter. Offer an explicit choice about existing matches. Manual
  exceptions survive reinstall and automatic reevaluation. Keep one matcher if
  shared with Core. Auto-selecting observers is distinct from the existing
  auto-hidden VPN package list. Feature timing is open. No whitelist for 2.0.

## Retirement and acceptance

Replace readers before removing their source. Inventory Native delivery, Ports
status, Android pending Saves, diagnostics, exports, leases, reset tools,
migration, Zygisk and update recovery. Preserve the singleton lock, privilege
checks, current-boot safety, pending cleanup and trusted update state. A generic
journal wipe cannot perform this migration.

Exercise disconnect before and after acceptance, process death around rename,
partial delivery, reconnect with newer edits, two unrelated edits, true conflict,
changed UID, locked profile, capacity overflow and an interrupted installer.
Compare bytes written per small Save for a fresh and a long-lived installation.
A recovered system should not need a user action to acknowledge an old timeout.
