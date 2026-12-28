# App state: current transition contract

> Current transitions. For intended changes read [0006](rfcs/0006-core-state.md) and [0008](rfcs/0008-self-test-and-dashboard.md).

Core owns privileged operations and autonomous diagnostics. Kotlin owns the
process-lived read replica, intent/draft coordination and Android presentation.
The [historical contract](archive/2026-11-02-app-state-transitions.md) preserves
old transitions; its removed VPN gates and suite executor are not current APIs.
See [Core architecture](core-architecture.md), [config coordination](config-coordinator.md),
[observations](observation-coordinator.md) and [diagnostics](diagnostics.md).

## Owners

| State | Owner | Publication rule |
| --- | --- | --- |
| Canonical policy, journal, operation outcome and effects | Rust Core single writer | Persist intent before effects; committed policy and runtime application are separate. |
| Current/retained Core publication | Process-owned CoreSession reducer | Fence connection generations, epochs and revisions; disconnect withdraws current evidence. |
| Picker draft and Save/Cancel | Process-owned config coordinator | Keep local intent until confirmed commit/reconciliation; observations never write policy. |
| Root inventory and Android observations | ObservationCoordinator/adapters | Publish one immutable source packet; an older completion cannot replace a newer generation. |
| Diagnostic run, plan, fingerprint, assessment and cleanup | Core autonomous coordinator | Read-only consumers never admit a run; controlled workers submit observations. |
| Dashboard, agent and exported diagnostic read models | Accepted publication/source join | Retain historical evidence with its applicability; do not relabel capture time as measurement time. |

## Transition rules

| Event | Required behavior |
| --- | --- |
| Process/Activity creation | Attach to shared session and owners; Activity recreation does not create another writer, suite or recording. |
| Core unavailable or incompatible | Retain useful history as unavailable current evidence; expose bounded recovery/Retry. No empty-default write or false successful startup. |
| First compatible publication | Adopt its epoch/revision; join config/root/diagnostic identities only when compatible. No startup suite from opening the APK. |
| App scan without changes | A comparison that produces no field edits completes locally as `Unchanged`. Keep the accepted root observation. A real write, lost connection or changed input still invalidates it. |
| Picker toggle | Update the draft immediately; shared Rust/Core capacity and UID accounting prevent excessive selection. Keep the Save/Cancel footer. |
| Save | Submit typed field edits with the accepted epoch and base revision. Core validates again and owns all root phases. |
| Reply lost or timeout | Read settled current state for Save. Query the original ID for a durable command. Do not blindly retry a write or roll back a newer user intent. |
| Conflict or known refusal | Reconcile the affected draft against accepted state and show the concrete reason; preserve unrelated edits. |
| Apply failed/unknown | Committed configuration remains distinct from Native/Ports delivery. Preserve holds and surface the affected resource. |
| Transport reconnect | Read the new publication under a new generation/epoch; stale replies cannot overwrite it. Uncertain mutations are queried, not replayed. |
| External VPN on/off or APK split-tunnel change | No Dashboard gate, main-process suite admission or VPN-required prompt. Connectivity observations remain only where real hook/fixture/forensic work needs them. |
| Diagnostic Retry | Coalesce pending UI intent, request Core admission, and consume the published result. Opening a screen or reading state does not request another run. |
| Export/log capture | Package retained evidence and bounded forensic capture under Core-owned leases. Do not start a fresh self-test or claim captured logs prove older measurements. |
| Worker/process/fixture failure | Keep confirmed leaks, incomplete controls, infrastructure and cleanup outcomes distinct. Missing required control evidence cannot count as success. |

## Freshness and coverage

A retained observation is display history while loading, stale, failed or quarantined.
An accepted config revision is distinct from the general publication sequence;
unrelated read-model updates must not manufacture config conflicts. Core's
assessment and its source run are published atomically.

Native setup/runtime evidence, policy delivery and measured hook effectiveness are
separate. A fresh worker does not prove that old game processes consumed a new
Zygisk policy. A library mapping is not authorization or successful hook install.
Missing required control evidence cannot count as success. The result covers
the measured process. It cannot certify all running targets.

Fingerprint narrowing and separate lightweight policy health remain incomplete;
see [ROADMAP](../ROADMAP.md). Do not claim that all debug/capture-only publications
already avoid heavy cache invalidation. Core's required plan comes from supported
contracts and enabled features, not the installed mask or successful observers.

## Startup and lifecycle acceptance

Initial component data loads with a neutral indicator. A missing initial
observation is distinct from an inactive component. Reopening the app with
an unchanged auto-hide set must not withdraw the current Java status or
trigger a second root read. A current, joined self-test can confirm that
the Java hook source matches the APK despite a different app version.
Without matching evidence for this boot, retain the full version comparison.

Test cold Core readiness, competing root snapshot admission, reconnect and explicit
Retry on the final code. Normal ordering must not create
`core root snapshot probe exit=-1`; an actual failure must remain visible.
With [conditional Zygisk publication](rfcs/0007-native-lifecycle.md#zygisk-packaging-experiment),
show Auto, kmod and KPM when leaving an authorized Zygisk backend. Keep the
pending choice distinct from applied policy until the device restarts.
Do not infer a new reboot/prompt/staging policy from these state rules.
