# VPN Hide · product goals

Read this first for product decisions. [Architecture](architecture.md) maps the
system. [Decisions](rfcs/README.md) describe intended behavior and unresolved
choices. [ROADMAP](../ROADMAP.md) tracks what still needs work.

## Who we build for

Someone installed a root manager by following a guide. They want to choose a few
apps, understand whether setup worked, and get on with using their phone. An
experienced user may want to choose a backend or individual options. Put that
control in advanced settings. Support both without making the beginner learn
about KMI, ABI, hook counts, SELinux domains or the names of installer archives.

The project reduces supported **local** VPN signals for selected apps. It cannot
guarantee another app's behavior, server acceptance, a particular exit IP, or the
route taken by every connection. See the [threat model](threat-model.md).

## What matters when goals compete

1. **Keep the phone usable and preserve the user's choices.** Avoid conflicting
   native backends, surprise process changes, connectivity failures and silent
   truncation. Prefer a scoped, explained limitation to risking unrelated apps.
2. **Make the ordinary path short.** One APK and one full Core ZIP. Ports is
   included. Core chooses a supported implementation where possible. Explain
   missing external prerequisites in the app, before a user guesses at a ZIP.
3. **Recover automatically when safe.** If the desired settings are durable,
   restore the current system from them. An ambiguous installer result can prevent
   a conflicting transition. It must not strand unrelated settings behind “Busy”.
4. **Tell people what works and what to do.** A self-test answers whether the
   tested local observations were hidden. Show which apps are configured
   separately. Explain the next useful action once. Put technical detail in
   diagnostics and user-initiated reports.
5. **Keep the project maintainable by one person.** A new check, protocol,
   persistent record or service has a lifetime cost. Describe the user failure it
   addresses, the simplest alternative, and what it lets us delete. Keep costly
   proofs in development tests where they answer the same question.

## Cases to keep in mind during review

| Experience | Design consequence |
|---|---|
| A user downloads several kernel variants because the Android number looks familiar. [Issue 359](https://github.com/okhsunrog/vpnhide/issues/359) | Core selects the variant. Explain missing prerequisites without asking the user to experiment. |
| A game accelerator only routes a fixed list. VPN Hide cannot join it. [1.3.1 guide](https://github.com/okhsunrog/vpnhide/blob/v1.3.1/docs/help/en/game-accelerators.md#L20-L26) | The self-test must run with VPN off, excluded, or active. Do not prescribe a routing change to make a test run. |
| The self-test passed but no target was selected. [Forum post 289](https://4pda.to/forum/index.php?showtopic=1120926&view=findpost&p=143249447) | Distinguish readiness from protecting particular apps. The managed self-target does not count as a user selection. |
| A limit silently dropped selected UIDs. [Issue 267](https://github.com/okhsunrog/vpnhide/issues/267#issuecomment-5280668955) | Show capacity during editing and check again at delivery. Preserve the previous working policy on invalid input. |
| A missing profile blocked the entire picker. [PR 304](https://github.com/okhsunrog/vpnhide/pull/304) | Show known data with a scoped warning. Missing rows must not implicitly remove saved choices. |
| A user skipped versions and appeared to lose settings. [PR 305](https://github.com/okhsunrog/vpnhide/pull/305) | Direct upgrades from released legacy versions remain a test case in later 2.x releases. |
| An installation only needed a reboot. [PR 287](https://github.com/okhsunrog/vpnhide/pull/287) | Distinguish prepared, running and failed. Recommend reinstall only if it can help. |

These reports motivate decisions. They do not establish the frequency of a fault
or certify a fix in the current build. The maintainer's [scope rationale](https://github.com/okhsunrog/vpnhide/issues/51#issuecomment-4277262603)
and [trade-offs for global defaults](https://github.com/okhsunrog/vpnhide/issues/248#issuecomment-5248292747)
explain why more coverage or a stronger proof is not automatically a requirement.

## Boundaries for 2.0

No requirement for a real VPN, periodic full retesting, an inventory of every
running target process, preservation of every historical Save result, or a full
external detector suite. Default-on telemetry, automatic installation without a
user action and automatic reboots are outside the agreed behavior. Do not ship
new collection based on a discussion of future analytics. Keep private support
messages and device reports out of the repository.
