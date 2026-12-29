# Decisions and proposals

**Start with [product goals](../product.md), [architecture](../architecture.md)
and [ROADMAP](../../ROADMAP.md).** This index records intent. Production
callsites and tests establish current behavior. A decision does not certify a
device, authorize a release or make every proposed implementation detail binding.

## Current decisions · 15 December 2026

| Topic | Read first | What remains open |
|---|---|---|
| Save, recovery, conflicts, automatic rules | [0006 · Core state](0006-core-state.md) | Concrete types and reconciliation boundaries, timing of rule UI |
| Selection, KPM, switching, Zygisk, ABI | [0007 · Native lifecycle](0007-native-lifecycle.md) | [Direct policy experiment](0007-native-lifecycle.md#direct-zygisk-policy-experiment), manager/provider trials, update and ABI evidence |
| Self-test and protection summary | [0008 · Diagnostics](0008-self-test-and-dashboard.md) | UI copy, parity gaps and qualification of replacement controls |
| Distribution, migration, compatibility, notifications | [0009 · Releases](0009-release-and-compatibility.md) | Exact handshake and metadata, manager recovery, future support and telemetry |

These decisions override older text **only within their stated scope**. In
particular, distinguish a compatible KPM candidate from installing its external
runtime, and a public Core ZIP from the number of installed manager entries.

## Earlier records

| RFC | Continuing relevance |
|---|---|
| [0001](0001-automatic-gki-kmi-selection.md) | KMI selection and final artifact verification. 0007 governs family choice. Experimental preflight is not production approval. |
| [0002](0002-autonomous-diagnostics.md) | Autonomous workers, controls and cleanup. Read the dated November amendments and 0008 before the imported proposal. The original exhaustive proof scope is not a release checklist. |
| [0003](0003-conditional-zygisk-publication.md) | Provider research, explicit consent and ownership concerns. See 0007 for the chosen layout. |
| [0004](0004-core-attention-notifications.md) | Android notification constraints. 0009 places update checking in the APK. Operational wake and deduplication design remains open. |
| [0005](0005-unified-backend-lifecycle-policy.md) | Earlier continuity, image identity, reboot and readiness decisions. 0006–0009 amend history, fallback, migration and compatibility. |

## Keep decisions usable

Use the next number for a new decision. State the problem, released baseline,
decision, rejected alternatives, consequences, open questions and how to check
them. Mark proposals explicitly. For a change of direction, date the amendment,
name the affected sections and link both ways. Preserve imported proposals and
historical evidence. Put implementation progress in ROADMAP and long experiment
reports in the [archive](../archive/README.md). Never turn an old task-specific
permission, an example or a test count into policy.
