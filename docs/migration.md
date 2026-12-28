# Configuration migration boundary

> Settings and module migration are separate. See [installation and migration](rfcs/0009-release-and-compatibility.md#installation-and-migration)
> and [standalone module replacement](core-maintenance.md#standalone-upgrades).
> Maintain direct upgrades in later 2.x releases.

Support direct upgrades from both 0.x and 1.x. Do not remove an adapter merely
because intermediate releases have existed for a long time.

- `crates/migration-policy` owns direct 0.x package-role conversion,
  profile/shared-UID observer mapping, merge/replace and self-target rules.
  `core-daemon/src/maintenance.rs` owns fixed source inventory/identity, cleanup
  eligibility, backups and archive execution. Kotlin owns preview/dialog adapters.
  Its formats come from the restored importer (`a2a389af`), not a new guessed
  schema. Derived Java UID files are cleanup inputs, not a competing source of
  user intent; package lists are authoritative.
- The shared Rust `core-rpc::canonical` codec validates explicit 1.x/current JSON
  imports through typed local UniFFI; `migration/CanonicalImportData.kt` only maps
  the result and bounds SAF bytes using the shared Core limit. The codec accepts
  schema 1 boolean/list/native-object roles and rejects unknown versions and
  malformed present fields, including an empty explicit port policy. Legacy app
  import/export normalize port-rule order/duplicates and UI mode labels through
  the shared Rust codec, keeping the coordinator roundtrip stable. Export is
  compact so formatting cannot make an admitted backup exceed the import limit.
  Self-target preview uses `migration-policy::with_self_target`; the APK has no
  duplicate self-role rule. No filesystem effects occur during parsing.
- `core-rpc/src/canonical.rs` is the single pure disk/import adapter. Schema 1 is
  also the current 2.x LSPosed contract; persistence remains in `config_file.rs`.
  The command engine consumes normalized typed config, not legacy formats.

The direct `system_server` reader remains a deliberately tolerant Kotlin adapter,
separate from strict import and app mutation policy. It preserves explicit Ports
wire order and never materializes presets or calls the app FFI. Ports/native
fields do not participate in Java hook policy. A bad Ports rule cannot discard
an otherwise usable Java target. An isolated-classloader behavior test executes
this reader with UniFFI/JNA classes unavailable; no native-class request occurs.
App catalog loading is lazy so constructing shared reader models cannot load JNI.

Both import routes use ordinary typed core commands and the same candidate
validator. Persist precedes cleanup. A failed write leaves source files untouched;
uncertain effects are recovered by operation ID, never blindly repeated. Once a
successful import archives fully interpreted, unchanged sources, it is complete.
The verified snapshot and retired inode remain in Core's private maintenance store. If sources
remain, repeated merge is idempotent. Unresolved observer UIDs, invalid lines, incomplete snapshots or unreadable sources
prevent automatic deletion; explicit Discard is still available. Missing config
permits bootstrap; an existing blank, malformed or unsupported file does not.

Representative fixtures under `fixtures/migrations/` cover pre-1 package/UID
sources and schema-1 roles. Host tests cover atomic roundtrip, failed Persist and
restart/deduplication without repeated cleanup. Pure format/strict rejection tests live with the Rust owner. JVM tests cover
the generated import bridge, independent Kotlin interchange compatibility, bounded
SAF reading, repeated legacy merge and retained partial sources. These tests do not establish Android filesystem labels or real upgrade
installation behavior; those remain device acceptance checks.

The typed `MigrateLegacy` command does not accept a candidate config or client cleanup flag.
Core derives it from its captured sources. Replace refuses empty or incomplete
input; bootstrap refuses an existing user-configured setup. Merge may preserve
partial/unresolved sources for a later complete reconciliation. Ordinary schema-1
file imports continue to use the strict canonical codec and `Import` command.
Production boot prepares the managed target directly for configured users
and fresh installations. On first adoption a released schema-1 file may contain
only VPN Hide itself. If there are no configured user apps and Core has yet
to commit settings, Core checks the known legacy sources. A present canonical
file with a committed Core revision remains authoritative even if the user
removes the final target. This uses the current revision and survives pruning
of earlier receipts. Nonempty or unreadable inputs take the dedicated
import path, which requires complete observations before merging. It never
retires legacy files. APK preparation supplies neither a replacement config
nor a legacy candidate. The Dashboard suppresses an import prompt only
when the current configuration covers the complete preview. Settings still
allows inspection of retained files. Neither action grants cleanup permission.
The compatibility `Import(cleanup_legacy=true)` path also independently checks
Core-read source coverage; caller eligibility alone cannot delete anything.
