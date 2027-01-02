# 0006 · Core state and recovery

**Decision · 15 December 2026.** Ordinary saves use variant D. This replaces the
general receipt-history requirement for ordinary settings, including any such
requirement in earlier RFCs. Implementation is incremental. See [running code](../core-architecture.md)
and [work index](../../ROADMAP.md). Rust names below illustrate the model.

**Implementation note.** Current direct delivery uses [typed policy states](../../crates/core-rpc/src/runtime.rs).
The verified Native binding owns policy and attempt details. Ports owns
delivery per family and the latest firewall attempt.
A Save omits an unchanged component and otherwise returns its actual delivery
state. The [remaining boundaries](../core-architecture.md#remaining-limits)
include specialized commands and incomplete receiver identity on some platforms.
The current host series removes the former operation-ID field edit endpoint.
Ordinary Repair, managed target preparation and delivery to an already
running kernel recipient use direct reconciliation. Keep source-bound import,
grant and interrupted activation recovery until replacements have passed
their crash tests. The private journal still reads historical commands.
Schema 23 records each specialized command directly. Only historical receipts
need the previous edit representation. Recovery keeps the effective candidate
for unfinished writes and grant handoff. The sketches below illustrate ownership. Reuse the wire
types where practical.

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
does not establish rejection. Core queues a read behind admitted work and
rejects earlier worker epochs. Within an epoch the writer merges unrelated
edits and rejects overlapping stale changes. Its bounded in-memory field guards can advance the conflict floor,
forcing an older editor to re-read.

## Rust model from the review

These are domain boundaries and examples of the intended types. Naming, nesting
and transport adapters can evolve. Do not create a parallel set of unused models.
Move one owner and its consumers at a time.

```rust
struct Core {
    config: ConfigStore,
    device: DeviceSettings,
    environment: Environment,
    runtime: Runtime,
    diagnostics: Diagnostics,
    maintenance: Maintenance,
    publisher: Publisher,
}

struct CoreHandle {
    commands: CommandSender,
    state: watch::Receiver<Arc<CoreSnapshot>>,
}

struct ConfigStore {
    current: CanonicalConfig,
    revision: ConfigRevision,
    path: PathBuf,
}

struct Runtime {
    native: NativeRuntime,
    ports: PortsRuntime,
    framework: FrameworkState,
}

struct SaveRequest { edits: Vec<ConfigEdit> }

struct SaveResult {
    revision: ConfigRevision,
    native: ApplyResult,
    ports: ApplyResult,
}

enum SaveError {
    InvalidConfiguration(ConfigError),
    Conflict(ConfigConflict),
    CapacityExceeded(CapacityError),
    StorageUnavailable,
    PersistenceUncertain,
}

enum ApplyResult {
    Unchanged,
    Applied,
    PendingRestart,
    Unavailable,
    Failed(ApplyError),
}
```

The writer answers `save(request) -> Result<SaveResult, SaveError>` directly.
An Ok result means the desired settings are durable. Each component can still
report a problem. A lost transport response is a separate condition. A successful
read after reconnect establishes the current values, without proving who wrote them.

Prefer a typed policy to combinations of flags and optional values. For example
`JavaPolicy::Disabled | Enabled(HookSelection<JavaHook>)` and
`PortsPolicy::Disabled | All | Preset(PortPreset) | Custom(Vec<PortRule>)`.
Use a scoped edit such as `SetPorts { package, policy }`. Keep released JSON
interchange and platform readers behind adapters.

## Reconciliation

```rust
enum NativeRuntime {
    Initializing,
    Inactive(InactiveReason),
    Starting(NativeBackend),
    Running(ActiveBackend),
    Failed(BackendFailure),
    Conflict(BackendConflict),
    Unknown(ObservationError),
}

struct ActiveBackend {
    implementation: BackendImplementation,
    policy: ApplyState<NativePolicyId>,
    health: BackendHealth,
}

struct NativePolicyId {
    backend: NativeBackend,
    generation: BackendGeneration,
    digest: PolicyDigest,
}

enum ApplyState<T> {
    Unknown,
    Pending,
    Applying,
    Applied { policy: T },
    RestartRequired(RestartScope),
    Unavailable,
    Failed { reason: ApplyError },
}

struct PortsRuntime {
    ipv4: ApplyState<PortsPolicyId>,
    ipv6: ApplyState<PortsPolicyId>,
}
```

Only a running backend owns an active policy and health. Installation,
preference, availability, a next-boot choice and runtime remain distinct.
See [0007](0007-native-lifecycle.md). `reconcile()` derives the required Native
projection and Ports rules from current settings and environment. Exact
projections may substitute for digests when simpler. Startup, a Save and an
environment change can all request reconciliation.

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

### Automatic app selection experiment

The maintainer approved a separate branch for testing. The released Russian
filter still only changes the list. An independent, opt-in setting asks Core
to add Java, Native, Apps or Ports to matching packages across profiles.
The [shared matcher](../../crates/core-rpc/src/automatic_apps.rs) uses the
same case-sensitive package prefixes as 1.3.1. A translated label, an
already selected row or the view's system-app filter cannot create a match.
Platform service UIDs are ineligible.

On enabling roles, ask whether to include installed apps. Core needs a complete
inventory to distinguish existing packages from new ones. Keeping current
choices records the unchecked roles of existing matches as exceptions.
Explicitly unchecking a role also creates an exception. Checking it clears
that exception. Exceptions are package-specific, survive reinstall and apply
when enabling the rule again. Turning a role off in the rule stops additions
and keeps saved choices. Forgetting the package also forgets the exceptions.

The result uses ordinary app roles. The existing observer checks the list on
startup and after package changes without requiring the APK to open. An
incomplete inventory keeps the previous choices and is retried by that observer.
Never silently admit a subset of a group that exceeds a known Native limit.
Keep existing assignments current and report the capacity problem.
Use the complete inventory to reject a group that cannot fit any backend
even before Native selection. A family-specific exclusion can change the count.
The first app launch can race policy delivery even after the installer returns.
An app opened immediately may need a restart. See the
[writer](../config-coordinator.md#automatic-app-selection).

### Forget settings · 28 December 2026

Keep manual rules and exclusions across Android uninstall and reinstall.
Unchecking a role only changes that role. In **Settings → Unavailable apps**,
show saved roles and exclusions, including a package with only an exclusion.
Start with no selection. Selecting rows edits only the open dialog. On a
partial scan, warn about missing profiles and offer refresh instead of
selecting all. Cancel discards the selection.

**Forget settings** removes all roles, overrides, automatic membership and
exclusions for the selected package IDs in a single Save. General automatic
rules apply on reinstall. This restores the explicit cleanup behavior from
[1.2.5](https://github.com/okhsunrog/vpnhide/blob/v1.2.5/lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/SettingsData.kt#L42-L54).
The 1.3.1 UI had switched to a role-only removal while its tests still used
the earlier helper. See [the retention request](https://github.com/okhsunrog/vpnhide/issues/128)
and [manual unchecking](https://github.com/okhsunrog/vpnhide/issues/377).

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
