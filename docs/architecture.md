# VPN Hide 2.0 · architecture map

**Read the arrows as ownership.** The 15 December 2026 decisions describe the
target. The [Core reference](core-architecture.md) and links below document the
current implementation. See [product goals](product.md) and [work index](../ROADMAP.md).

```mermaid
flowchart TD
    UI[Compose screens and Agent Bridge] --> Client[UniFFI and Rust client]
    Client -->|typed commands over local socket| Core[Core worker]
    Core -->|one state publication| Client
    Core -->|atomic replacement| Config[Canonical JSON]
    Config --> Java[LSPosed in system_server]
    Core -->|policy for one family| Native[Native backend]
    Core --> Ports[Ports]
    Core --> Test[Self-test coordinator]
    Test --> Android[Android diagnostics process]
    Test --> Child[Core collector for kernel backends]
    UI -->|verified ZIP via confirmation or direct install| Manager[Root manager]
    Manager --> Supervisor[Core supervisor]
    Supervisor --> Core
```

| Owner | Owns | Entry points |
|---|---|---|
| APK | UI preferences, drafts, Android APIs, notifications, update checks and user-initiated Core downloads | [Kotlin guide](../lsposed/AGENTS.md), [client](../crates/core-client/src/lib.rs), [installation](core-maintenance.md#installation-from-the-apk) |
| Core worker | Privileged decisions, durable settings, selected Native family, delivery, Ports, recovery, diagnostics and reports | [startup](../crates/core-daemon/src/main.rs), [boot](../crates/core-daemon/src/boot.rs), [writer](../crates/core-daemon/src/command_engine.rs) |
| Supervisor | Worker lifetime, bounded restart, narrowly supported same-boot replacement | [service](../crates/core-daemon/src/service.rs), [lifecycle](core-module-lifecycle.md) |
| Root manager | Module installation, staging and promotion on reboot | [maintenance](core-maintenance.md) |
| Native implementation | Apply the supplied policy within the selected family's capabilities | [wire](protocol.md), [limits](limits.md) |
| LSPosed | Independent Java policy read in system_server. No blocking RPC on framework calls | [storage](storage.md), [hook boundary](../lsposed/AGENTS.md) |

A single public Core ZIP contains alternatives. One installed implementation owns
Native at a time. [RFC0007](rfcs/0007-native-lifecycle.md#zygisk-packaging-experiment)
selects one installed Core entry with a conditional `zygisk/` directory.
The separate managed runtime remains a compatibility path for earlier installations.

## Four questions for every screen

- **Configuration** — what did the user save? Package names, roles and settings
  belong to the canonical file. Device-local backend preference survives a
  temporary Builtin override and stays out of portable exports.
- **Environment** — what can this device provide now? Installed packages and UIDs,
  profiles, kernel, manager and available components may change without a Save.
- **Runtime** — what is actually selected, loaded, applied, pending or unavailable?
  Java, Native and Ports can fail independently. Status belongs to the current
  recipient and relevant policy.
- **Diagnostics** — what did a particular test observe under which conditions?
  Report a known leak even after a later timeout. A test cannot establish which
  version every running process has consumed.

The top-level status is derived from these facts. It is not a fifth source of truth.

## Where the design changes current behavior

| Scenario | Current implementation | Agreed direction |
|---|---|---|
| Save and restart | Ordinary APK field changes return directly. Specialized commands retain IDs. Only current-worker delivery is published. | [0006](rfcs/0006-core-state.md) removes ordinary history. Restore from current intent, observe the recipient, then apply what is needed. |
| Native selection | Auto prefers Builtin and retains a compatible kmod or KPM across boots. Fresh selection ranks kmod ahead of KPM. | [0007](rfcs/0007-native-lifecycle.md) retains a working choice, prioritizes Builtin, allows eligible KPM and limits fallback. |
| Self-test | The Core collector uses a TUN twin on kernel backends. The Android worker measures Java and the Zygisk process when selected. | [0008](rfcs/0008-self-test-and-dashboard.md) scopes success, invalidation and user feedback. |
| Update | The [announcement](releasing.md#unified-distribution-and-legacy-feeds) gives the APK and WorkManager both component versions. They compare the running Core build from `hello` separately. The root manager uses the Core versionCode. CI still embeds an exact Core descriptor. | [0009](rfcs/0009-release-and-compatibility.md) gives changed components the release number and retains unchanged signed artifacts. |
| Old installation | Core imports [released settings](migration.md) and can [replace one standalone family with Ports](core-maintenance.md#standalone-upgrades). | [0009](rfcs/0009-release-and-compatibility.md#installation-and-migration) retains direct upgrades. Manager and provider combinations need separate tests. |

For changes inside a boundary follow the linked reference and the production
callsites. For changes to a boundary read its decision, the 1.x behavior and the
acceptance scenarios first. Keep privileged execution out of APK/host libraries
and out of the system_server policy reader.
