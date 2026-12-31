# lsposed module — architecture & reuse rules

Read the [repository rules](../AGENTS.md), [product goals](../docs/product.md)
and [architecture map](../docs/architecture.md) first. Reuse an existing helper
where it fits. Check the production Kotlin caller and generated Rust binding
together. This guide describes current APIs. See [0006](../docs/rfcs/0006-core-state.md)
for the planned retirement of ordinary receipts. Do not create new receipt
consumers. [0008](../docs/rfcs/0008-self-test-and-dashboard.md) defines Dashboard
semantics. [0009](../docs/rfcs/0009-release-and-compatibility.md) puts update
checks and Android notifications in the APK. Respect consent and platform
permissions. Do not start a self-test from an ordinary screen read.

## Where things live

The app package is no longer one flat directory. `hook/` is the load-bearing
split (next section); the rest group a feature's screen, its cache and its pure
model together:

| package | holds |
|---|---|
| `hook/` | everything LSPosed loads into `system_server` |
| `picker/` | the Hiding tab: app list, target model, per-app caches |
| `diagnostics/` | retained Core evidence, Android worker observations and the Diagnostics screen |
| `migration/` | Android adapters for shared Rust legacy previews and strict canonical import; bounded SAF reads and UI dialogs |
| `settings/` | Settings and its sub-screens, plus the UI preference store |
| `debug/` | the bundle, the logcat recorder, kernel-image export |
| `statistics/`, `startup/` | the Statistics tab; MainActivity and startup wiring |
| `ui/`, `generated/` | design system and codegen |

What stays in the root package is the shared vocabulary both sides use —
`CanonicalConfigData`, `StorageConfig`, `ShellUtils`, `RootSnapshotCache`, `HookMaskData`, `HookRegistry`,
`DashboardData`, the agent bridge. Moving those buys import churn and nothing
else; they belong to no single feature.

## Diagnostic ownership

Core owns autonomous execution and assessment. `DiagnosticsCache` and
`AutonomousDiagnosticSnapshotOwner` expose retained accepted evidence to screens,
agent and exports; reads never admit a run. `FrameworkFixtureWorker` performs
bounded real Android observations. `HookDiagnostics` and `NetworkViewCapture` are
manual forensic adapters, not verdict owners. No foreign-VPN/split-tunnel gate or
main-process diagnostic executor remains. See `docs/diagnostics.md`.

## Process boundaries in one APK

The single most important thing about this module: `hook/` is loaded by LSPosed
**into `system_server`**. Compose and editors run in the main app process.
The dedicated `:diagnostics` service runs separately. The `hook/` package
carries no Compose, no Activity, no app resources — and nothing outside it may
touch `de.robv.android.xposed` (absent in the app process). The shared vocabulary
they both use (canonical-config parsing in `CanonicalConfigData`, mask vocabulary in `HookMaskData`, `LsposedStats`,
`LogTags`) stays in the root package. `HookPackageBoundaryTest` enforces both
directions, since `internal` is module-wide and the compiler will not.

`HookEntry` gates server-only class loading; `SystemServerHooks` owns the actual
hook installation. Keep their optimizer boundary in `proguard-rules.pro`.
`assets/xposed_init` names the entry class (`…vpnhide.hook.HookEntry`) and
`proguard-rules.pro` keeps it — moving or renaming it means editing both.

## Data flow

- **Read path:** one persistent process `CoreSession` publishes confirmed config,
  debug lease, autonomous diagnostics and the native read model. Heavy batched core
  `RootSnapshot` probes supply inventory/counters/forensic details to typed snapshots
  (`DashboardState`, `TargetsSnapshot`) derived in pure functions → Compose.
  Root-derived projections carry the source observation ID and the accepted typed
  publication, joined identically after a fresh or seeded probe. Current native
  observation, desired config, delivery receipts and actual measurements are
  separate evidence. Dependent invalidation
  rejects obsolete loads; retained last-good screen values can temporarily belong
  to different observations while refreshes finish.
- **Write path:** field intents → process-owned `CanonicalConfigRepository` /
  `ConfigCoordinator` → one atomic typed field batch against fresh core state.
  Core owns the phase plan and durable recovery; the app has no phase executor or
  `CoreConfigIo`. Explicit import/bootstrap and SuperKey/cleanup use durable generated
  `CoreCommand` variants. Ordinary field edits use `saveFields` and a direct result. On disconnect use `readSettledState` without replay. Switches observe coordinator intent
  and confirmed values; Activity `CanonicalEditorViewModel` instances retain
  drafts and register conflicts. Observation refresh happens separately. LSPosed
  reads canonical JSON directly from `system_server`. See
  `docs/config-coordinator.md` for ownership, recovery and current migration limits.

## Load-bearing abstractions — reuse these

- **`StateCache<T>`** — base for app-scoped observation caches. It delegates to
  process-owned `ObservationCoordinator`; loading/error/value flows project one
  immutable observation. A new observation cache **extends this**; never hand-roll
  jobs or publish side metadata inside `load`. Root-derived caches declare
  `source = RootSnapshotCache.dependency`; app inventory uses `inventoryDependency`
  to avoid scanning icons after config-only changes. Use `ContextStateCache` when
  loading needs application context plus restart state. Readiness must use `current`,
  not retained `value`. See `docs/observation-coordinator.md` for lifecycle and
  publication rules. Diagnostic runs are a separate domain, not an observation cache.
- **`DiagnosticsCache` / `AutonomousDiagnostics`** — subscribe to the Core-owned
  retained run and assessment. `AutonomousDiagnosticSnapshotOwner` accepts Core,
  config and root source identities in one immutable packet. Reads, startup,
  opening tabs, export and agent state perform no diagnostic admission.
  `retryDiagnosticsAndDashboard` is the explicit user request; process-owned
  pending taps coalesce, and request replies never publish results. Core owns
  required checks, attribution, completeness, verdict, cleanup and cache.
  Render `AutonomousDiagnosticSnapshot`; preserve historical evidence with its
  currentness and root-join qualifications. Missing proof is unverified, never
  green. The old local DiagnosticDomain/coordinator is removed; do not restore it or use foreign-VPN routing as a prerequisite.
- **`RootSnapshotCache`** — the batched heavy root read (core's `RootSnapshot`
  probe). CoreSession owns current config, native selection and diagnostic evidence; do not
  derive a competing authority from a retained root snapshot. Need new detail on the Dashboard/Hiding path? Add a section to
  core's root snapshot (`crates/core-daemon/src/device_probes/root_snapshot.rs`);
  don't add another root read that races the snapshot. No foreign-VPN readiness listener remains.
- **Core installation** — use the same verified download for both methods.
  The only APK process launch allowed by `tests/check_no_root_exec.sh` is
  `RootCoreInstaller` after the user chooses direct mode and taps Install or
  Update. Keep root probes, arbitrary ZIPs, background installation and automatic
  retries out of this path. See [0009](../docs/rfcs/0009-release-and-compatibility.md#updates-and-notifications).
- **`core/CoreRoot`** — bounded generated `CoreDiagnosticProbe` reads, logcat
  commands and debug leases over the shared core session. Privileged mutations
  use generated `CoreCommand` through the config coordinator. A new root read is
  a new core probe, never a shell line. Do not add serialized JSON control codecs:
  config, commands, publications, refusals and receipts cross UniFFI as generated
  records/enums; raw text belongs to import/export and forensic probe payloads.
- **`ShellUtils`** — startup readiness and a fixed Core self-target request; no
  app-derived bootstrap replacement or legacy-import orchestrator. Also the parsers
  `parseConfigLines`, `parseKeyValueLines`, `parsePackageUidMap` (no shell
  despite the name). Package rows, UID union and per-user scan status now delegate
  to `native-policy::package_inventory` through local typed FFI; profile display
  names/kinds and in-process Android acquisition remain adapters. **Never write another `pm list`
  or `key=value` parser** — there used to be four; there is now one of each.
- **`ConfigChannels`** — the automatic hidden-package refresh. Startup reads core
  state without forcing `RepairActivation`; repair stays an explicit command. Delivery to the native backend and Ports is core's
  job: it applies each saved config to the one backend it selected this boot.
  **Don't** hand-build per-backend runtime config in Kotlin; core derives each
  backend's wire from the canonical JSON.
- **`CanonicalConfigRepository`** — all app configuration intent, superkey and
  cleanup actions, and explicit repair go through its coordinator. Submit field
  intent or a pure transform; never save a cached full snapshot. Ordinary writes
  use typed Batch, full Replace is import/bootstrap only. Preserve core phase
  evidence. Unknown submission recovery queries the same core-issued op ID; compound commands
  must never be blindly replayed. See `docs/core-architecture.md`.
- **`CanonicalEditData`** — UI intent/draft adapters delegate pure reduction,
  field diffs, write paths and validation to `core-rpc::config_edit` through
  local generated UniFFI. Reuse this owner; do not restore Kotlin merge/diff or
  schema-validation policy. Explicit same-value intent and UI draft protection
  remain app responsibilities; preview does not replace Core admission.
- **`CanonicalConfigData` / `StorageConfig`** — shared canonical JSON models/parsing,
  local FFI adapters for `core-rpc::config_selection` role builders, picker Save
  and manual/auto-hidden reconciliation, plus migration adapters. Preserve partial
  inventory and debug-intent semantics; do not recreate their Kotlin policy.
  The hook's direct read parser stays isolated from new app-only FFI calls.
  The app never writes the file
  itself: core does, atomically, for each accepted edit. The canonical JSON is the persistent
  target config; legacy `targets.txt` / UID files are migration inputs or
  derived runtime state, not app-owned user config.
- **`TargetPickerScaffold`** — `TargetPickerScreen<T>`, `TargetRowShell`,
  `TargetChip`, `AppListScrollbar`. The unified Hiding list is built on these
  primitives; a new picker/list view should be too.
- **`StatusUi`** — `StatusColors` (pinned status palette — **never** use
  `MaterialTheme.colorScheme.errorContainer` etc. for status; Material You
  remixes them off-meaning), `StatusBanner`, `FileSaveShareRow`,
  `shareFileViaProvider`.
- **`NativeStatusSnapshot`** — immutable copies of Core's native selection,
  attempts/provenance, delivery, runtime and setup projection. Do not restore a
  Kotlin backend selector or derive policy requirements from installed hooks.
- **`NativeChecks`** — forensic vector/registry metadata only, no local suite or verdict.
- **`DashboardIssue` / `dashboardIssues`** — every dashboard banner is decided
  here, purely, from a `DashboardFacts`; `toMessage` (in
  `DashboardIssueRender.kt`) is the only half that words it. A new banner is a
  new `DashboardIssue` case plus its branch in the renderer — **never** a
  `res.getString` inside `loadDashboardState`, which is what made the guard list
  untestable for a year. Emission order in `dashboardIssues` is what the user
  sees; `DashboardIssuesTest` pins it.
- **`watchSystemDataDir`** — one shared `/data/system` FileObserver for
  SystemServerHooks, PackageVisibilityHooks, HookLog and FrameworkFixtureHooks.
  It dispatches each consumer's event mask and polls config/fixture metadata
  once per second as a missed-event fallback. Reuse it for this directory.
- **`VpnHideLog` / `HookLog`** — gated logging; don't `Log.*` directly on hot
  paths (stealth).

## Rules

- **Domain policy belongs in shared Rust.** Reuse Core/shared crates for backend
  selection, limits, UID accounting, validation and diagnostic assessment. Kotlin
  must not add a parallel classifier or verdict owner. Pure Android presentation
  and draft transformations belong in top-level `*Data.kt` functions with tests;
  `resolveLsposedState` and `dashboardIssues` are examples of the remaining UI
  adapters, not permission to recreate removed backend classifiers. Keep resource
  rendering thin and retire obsolete branches and all localized strings with the
  replaced UI path. Current distribution offers only the full Core package;
  historical backend metadata does not authorize separate backend downloads.
- **Keep functions short** (detekt fails new non-`@Composable` methods over
  ~60 lines). If an orchestrator grows, extract a pure helper.
- **Add a unit test** for any new pure function (JUnit, `src/test`).
- **`grep` before adding** any parser / formatter / status
  colour — it probably already exists above.
- **Changing a `@Serializable` type that reaches the debug bundle bumps the
  bundle schema.** `BundleSchemaGoldenTest` pins the serialized shape; when it
  fails, refresh the golden (`UPDATE_GOLDEN=1 ./gradlew :app:testDebugUnitTest
  --tests '*BundleSchemaGoldenTest*'`) and, if a field was removed/renamed or
  changed meaning, bump `VPNHIDE_STATE_SCHEMA` + add a row to
  [docs/debug-bundle.md §2.1](../docs/debug-bundle.md). Sealed subclasses that
  land in the bundle need an explicit `@SerialName` — without one kotlinx emits
  the fully-qualified class name, which changes the moment the class moves.

## Quality gates

- **Native build inputs:** keep the common `coreFfiCrates` input set in
  `app/build.gradle.kts` aligned with core-ffi's production/build path dependencies
  (inspect `cargo metadata` when changing that graph). Android JNI and host
  bindings use the same set, workspace manifest/lockfile, public trust export and
  build sequence. Do not add the dev-only root engine to APK dependencies. Cargo
  cannot notice a changed crate or build environment when Gradle skips its task.

- **ktlint** — formatting/style. Pre-commit hook (`.githooks/pre-commit`) + CI.
  Fix with `ktlint --format "lsposed/**/*.kt"`.
- **detekt** — complexity, function/file length, dead private members, bug
  patterns (the smell ktlint can't see). Config in `config/detekt/detekt.yml`.
  CI-enforced (`./gradlew :app:detekt`), runs clean with **no baseline**.
  When a new finding is genuinely inherent (a lookup table, an embedded shell
  script, priority-dispatch), opt out **at the call site** with
  `@Suppress("RuleName")` + a one-line reason — visible in the code, not hidden
  in a baseline. Only disable a rule in `detekt.yml` (with a comment) when it
  doesn't fit the codebase at all.
- **CPD** (copy-paste detector) — finds cross-file duplicated blocks that
  detekt can't (re-implemented parsers / save-builders are the classic
  AI-duplication smell). CI-enforced (`./gradlew cpdCheck`); report at
  `build/reports/cpd/`. Tune `minimumTokenCount` in the root `build.gradle.kts`
  if it ever false-positives.
