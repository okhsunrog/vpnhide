# VPN Hide · instructions for contributors and agents

## Start here

1. Read [product goals](docs/product.md) and the [architecture map](docs/architecture.md).
   The ordinary user should never have to choose a KMI or a separate Ports ZIP.
2. Locate the task in [ROADMAP](ROADMAP.md). Read the relevant
   [current decision](docs/rfcs/README.md) and implementation reference.
   0006 covers state, 0007 Native, 0008 diagnostics and 0009 distribution.
   Older RFC defaults and dated progress reports can be superseded.
3. Trace the production caller, data owner and consumers before editing. Check
   [CONTRIBUTING](CONTRIBUTING.md) and the scoped [APK rules](lsposed/AGENTS.md).
   For build or test work see [development](docs/development.md). More references
   by task are in the [documentation index](docs/README.md).

## How to decide

- The maintainer owns user-visible semantics, compatibility promises, release
  scope and acceptable trade-offs. Preserve released 1.x behavior unless a
  change is agreed. Use the separate release worktree as described in
  [the contribution process](CONTRIBUTING.md#changes-to-existing-behavior).
  Reuse explicit maintainer approval within its agreed scope without asking again.
  A review or design discussion alone does not request implementation.
- Distinguish reproduced failures, defects established by source, credible
  safety risks, limitations and hypotheses. Cite the scenario and impact.
  A stronger possible guarantee alone is not a missing feature.
  Keep strict checks for data loss, conflicting activation and privileged code.
- **Get explicit maintainer approval** before adding a mandatory check that
  could block a previously working feature. The same applies to new protocols,
  new mechanisms for authorization or storage, and changes that substantially
  complicate a component's lifecycle. An RFC alone does not establish approval.
  This includes proposals an agent wrote or marked as accepted.
- Explain the concrete user problem, what happens without the change, the
  simplest alternative, compatibility and maintenance costs, and what can be
  removed. For mandatory checks, explain what users experience when the
  feature works but the check cannot verify it. Give the same justification
  for a new process, retry, poll or release condition.
- **Review existing complexity too.** When you encounter possible
  overengineering, trace why it exists and which callers depend on it.
  Bring the trade-off to the maintainer for review even if you found it
  during an unrelated fix. Continue independent work while the decision is open.
- Favor restoration of current intent for ordinary settings. No new history
  of completed Saves. Keep specialized crash safety until its replacement has
  passed fault tests. Never clear uncertain state just to unblock a test.
- Keep desired settings, observed runtime, policy delivery and self-test results
  distinct. A transient fault should not permanently block independent work.
  Give the user a concrete action only when needed. Never convert timeouts or
  missing evidence into a pass. Review opportunities to delete complexity.
- Reserve warnings for a problem that affects the user or requires an action.
  When current evidence shows the OS already provides the requested protection,
  keep the missing hook in technical details and exports. Preserve warnings
  for real leaks, failed setup and unresolved gaps.
- Every user-facing diagnostic status must answer three questions in plain
  language. What happened? Is this expected? What, if anything, should the
  user do? Put the essential explanation beside the result and link to
  relevant help from details. Omit only whole checks disabled by an optional
  feature setting from the self-test UI. Explain other exclusions and retain
  every outcome in exports. Distinguish a confirmed OS restriction from missing evidence.
  Keep the wording consistent across screens, translations and offline help.
- Use concrete Rust types and exhaustive enums for meaningful differences.
  Reuse one domain owner across clients. Keep Android UI, drafts, resource
  rendering and platform APIs in Kotlin. A language change alone is not a goal.
- Verify with a positive case and a meaningful failure case. State precisely
  what ran on host, Linux QEMU, Android QEMU and physical devices. Compilation
  and a green simulated test do not establish device behavior. A TODO, archived
  approval or past device session is not permission for new external actions.
  On the dedicated dual-boot test Pixel use only the Android slot. Never touch
  the NixOS slot. Keep device identifiers and private reports out of public docs.

## Project layout

Monorepo for hiding VPN interfaces from selected Android apps. Runtime components plus tooling:

- `kmod/` — kernel-level native backends: `.ko` kretprobe module per GKI generation, plus KPM for KernelPatch
- `builtin/` — the in-tree (CONFIG_VPNHIDE=y) kernel backend: the driver plus `scripts/integrate.py` that vendors it into a kernel tree. It has no module in 2.0: core adopts it when `/proc/vpnhide_ctl` reports backend `0x4`
- `zygisk/` — Rust Zygisk module, inline `libc` hooks via shadowhook
- `lsposed/` — LSPosed module + Compose target-picker app
- `core/` — the required `vpnhide_core` module (`core/build.py` produces the daemon base archive, CI assembles the full ZIP): `module.prop`, a one-line `service.sh` exec stub, `sepolicy.rule`, the install-time `customize.sh` and the `vpnhide-core` binary. Runtime orchestration stays in Rust (CI: `core/tests/check_module_scaffold.sh`)
- `crates/` — the Rust workspace: backend wire `protocol`, core-side `activator` library (loading/delivery and Ports), shared native `checks`, and core's shared types (`core-rpc`), transport (`core-client`), generated typed UniFFI API (`core-ffi`) and privileged engine (`core-daemon`). The APK never links the engine.

## Workflow rules

- Follow the [RPC development policy](docs/development.md#rpc-during-local-development).
  Group incompatible edits during a host-only series. Check compatibility
  before separate installation or distribution. Do not bump RPC per edit.

- Use `uv run` for Python, `uv add` and `cargo add` for dependencies. Prefer Rust
  edition 2024. For JS/TS use Vite+ (`vp` and `vpx`). Keep normal build caches.
  Use the designated disk-backed task directory for temporary artifacts.

- **Add a changelog entry BEFORE committing user-visible changes:**
  ```sh
  uv run scripts/changelog.py <type> "<EN text>" "<RU text>"
  # types: added | changed | fixed | removed | deprecated | security
  ```
  This writes a Markdown fragment to `changelog.d/<type>-<slug>-<hex4>.md` — nothing else. `CHANGELOG.md` is regenerated only at release time (that's what keeps PRs from conflicting on it). Commit just the new fragment alongside the code change. To preview pending entries: `uv run scripts/preview-changelog.py`. Skip the entry for internal refactors / docs-only / CI-only / test-only changes.
- **Do not bump `VERSION` or run `uv run scripts/release.py` unless the maintainer explicitly asks for a release.** Fragments under `changelog.d/` don't need a version number. `release.py` rotates every fragment into `history[0]` of `changelog.json`, deletes the fragment files, and is maintainer-only.
- **Don't put `#NN` in commit messages or PR titles to refer to local review notes.** GitHub auto-links `#NN` to PR/issue numbers in this repo, and the cross-reference will almost certainly point at the wrong PR. Real GitHub references (`fixes #38` where #38 is an actual issue) are fine — verify the number first.
- **Open regular PRs by default.** Use draft PRs only when the maintainer explicitly asks for a draft.
- **Keep branch names, PRs, commits (including trailers) and changelogs free of assistant attribution. Draft review replies in chat for the maintainer to post.**

## Runtime and tooling ownership

- **One Rust implementation owns each format, protocol, validation rule and domain
  policy.** Before adding a tool, inspect the existing workspace crates and reuse
  or extract a portable shared library. Host packaging, maintenance and test
  tools must consume those types and behavior, not create a second implementation
  in Python or shell. Do not regex-parse Rust source to obtain version constants,
  capacities, supported KMIs or compatibility rules; expose them through a typed
  shared API or the common host CLI.
- **Shell is bootstrap/process/environment glue.** Complex plans, recovery,
  structured results and PASS/verdict evaluation belong in a testable typed tool.
  Keep only the minimal shell required to enter a QEMU guest, invoke a toolchain,
  or hand control to the compiled executor. Python remains appropriate for host
  adapters, generators and build orchestration that do not duplicate domain
  policy. This is not a blanket language ban.
- **A replacement includes its consumers and retirement.** Move callsites to the
  shared owner and delete the replaced classifiers/parsers/executors and obsolete
  expectations in the same completed slice. Do not keep a parallel legacy owner
  as a fallback; retain only explicitly scoped migration/compatibility readers.
- **Keep independent verification.** Preserve adversarial fixtures, golden wire
  contracts and independently constructed invalid inputs. Sharing a parser must
  not turn all tests into producer-to-consumer agreement. Runtime always checks
  the real bytes, identity and postconditions; a host report or publisher label
  cannot replace those checks.
- **Keep host and privileged dependencies separate.** The common host CLI may
  depend on portable contract/format libraries, not the root daemon or the whole
  device runtime. Privileged state and runtime operations stay in Core. The
  sole APK process exception is the user-selected [direct Core install](docs/core-maintenance.md#installation-from-the-apk).
  Keep the exact launcher guard, module-scaffold checks and authorization. Host
  fixture runners and manager-owned installer shims are separate from Android
  runtime orchestration.

## Documentation maintenance

- Before changing user-facing behavior in 2.x, compare it with the latest 1.x
  release in a separate worktree and discuss the difference with the maintainer.
  Follow [the contribution process](CONTRIBUTING.md#changes-to-existing-behavior).
- Keep [ROADMAP.md](ROADMAP.md) as the sole current feature/work index, with bounded
  status, next steps and links to decisions. Separate remaining code from actual
  device, signing or publication gates; a helper/model/test is not a completed flow.
- Update the relevant current contract in `docs/` with its implementation change.
  Trace production callsites before describing behavior as current. Do not retain
  deleted owners, gates, commands or UI instructions in active architecture docs.
- User instructions live in `docs/help/{en, ru, zh}` and ship in the APK. Change all
  affected locales together, preserve article IDs/deep links, and regenerate the
  help README with `uv run scripts/gen-help-index.py` rather than editing it by hand.
- Record explicit decisions and reopened/paused scope in `docs/rfcs`. Preserve an
  imported proposal's historical text and distinguish its original status from
  later implementation approval. A newer pause overrides an older acceptance.
- Archive chronological ledgers, audits and old experiments under dated
  `docs/archive` paths, with source pins and historical warnings. Preserve evidence
  and anchors; do not create another active status ledger under `notes/`.
- Validate moved local links/anchors and generated indexes. Do not manufacture
  completion by rewriting docs around missing code or weakening behavior tests.

## Build entry points

Single-command builds for both CI and local — the same scripts run in both places.

- **kmod**: `uv run kmod/build.py --kmi <kmi>` (or `--all`). Local and CI builds use the same Docker/podman wrapper. `DDK_IMAGE_TAG` selects the genksyms images. For `android16-6.12`, use the [derived DDK](.github/docker/ddk-6.12/Dockerfile) with stable DWARF symbol versions. See [the build and update procedure](kmod/BUILDING.md#ddk-images).
- **KPM**: `uv run kmod/kpm/build.py` — builds the KernelPatch module and flashable `vpnhide-kpm.zip`.
- **zygisk**: `cd zygisk && uv run build.py` — host-side cargo-ndk build, same script in CI image.
- **core** (required `vpnhide_core` module): `uv run core/build.py` — cargo-ndk build of the `vpnhide-core` daemon (arm64 + armv7), initially packaged as `core/target/vpnhide-core.zip`. This is the base archive. Only the assembled [full package](docs/releasing.md#unified-distribution-and-legacy-feeds) is for installation; same script in CI.
- **lsposed APK**: `cd lsposed && ./gradlew :app:assembleRelease`.

Android linker alignment is owned by `build-contract::ANDROID_MAX_PAGE_SIZE`. Core, the APK FFI and Zygisk build scripts consume it for both ARM ABIs. Preserve that contract and verify all actual ELF LOAD alignments and offset/address congruence after building; ARMv7 toolchain defaults can remain 4 KiB. Host builds do not receive the Android linker argument. ELF qualification is not Android device acceptance.

## Reading device diagnostics from logcat

Core owns autonomous diagnostic runs and retained evidence. Opening the APK does
not run checks and needs no foreign VPN. Use the explicit diagnostic Retry for a
new run. Production logging remains gated by the canonical Debug logging setting;
ask the user to enable it when device logs are needed. Do not edit canonical JSON
through su. Explicit debug captures use Core-owned bounded logging leases and
preserve existing measurements rather than claiming a post-logging self-test.

For an authorized logcat recording select the device explicitly. Start with
`adb -s SERIAL logcat -c && adb -s SERIAL logcat > FILE` and stop recording at
session end. Do not use a one-shot dump for a recording. Prefer the app's agent
bridge for functional state. Capture screenshots for actual visual questions.

See [KPM](kmod/kpm/README.md) for supported families, [kernel build](kmod/BUILDING.md)
for kmod and [Native policy](docs/rfcs/0007-native-lifecycle.md) for selection.
Producer ZIPs are internal build inputs. Never load conflicting implementations.
