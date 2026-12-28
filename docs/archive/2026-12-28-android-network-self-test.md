# Android network self-test and 1.3.1 comparison

Device evidence from 28 December 2026. For the current contract see
[diagnostics](../diagnostics.md#android-network-observations).
The Pixel 7 Pro ran Android 17, KernelSU Next 3.4.2, KPatch-Next with KPM,
NeoZygisk and Vector. Both optional filesystem checks were enabled.

## Timing the complete Core run

Measured elapsed time from the explicit request until the completed
publication arrived via state_since. Each build was installed as an APK
and Core pair and booted before measuring. All 162 requests finished with
22 of 22 groups verified. The table reports medians in milliseconds.

| Conditions | Runs per pair | RPC 51 · 9d7552bc | RPC 52 · 3764c98d | RPC 53 · 6a0a24f4 |
| --- | ---: | ---: | ---: | ---: |
| Warm-up | 2 | 3233 | 3018 | 3282 |
| Wi-Fi, VPN off | 20 | 3533 | 3414 | 3610 |
| Airplane mode, Wi-Fi off, no default network | 10 | 3501 | 3475 | 3524 |
| Wi-Fi restored | 2 | 3545 | 3532 | 3785 |
| Test VPN excludes VPN Hide | 10 | — | 3392 | 3622 |
| Test VPN includes VPN Hide | 20 | — | 3499 | 3531 |

The VPN was a local test service with a restricted app list and no traffic
forwarding. UID routing was checked before and after the VPN series. RPC 52
separated three synchronous outcomes and added NOT_VPN, route and callback
comparisons. RPC 53 also checked the by-type network handle and transport
information. Adding these checks used existing phases. The observed median
differences from RPC 51 were 77 ms on Wi-Fi and 23 ms offline. The individual
timings overlap. This experiment cannot isolate the cost of any one check.
Opening the APK again after a force stop kept session 35 on RPC 53.

The isolated [1.3.1 code](https://github.com/okhsunrog/vpnhide/tree/v1.3.1/lsposed/app/src/main/kotlin/dev/okhsunrog/vpnhide/diagnostics)
used an app-only test VPN and the installed 2.0 hooks. The app called the
original check functions and parsed the release helper's output. ADB ran
the fixed helper as root separately. Excluding test-channel transfer and
including helper duration, the median of 20 paired measurements was 189 ms.
All 28 results were available each time. This excludes the old eligibility
gate, startup, other screen refreshes and publication. It measures the
check functions only. It cannot predict the latency of opening either APK.

## An independent legacy comparison

[Issue 368](https://github.com/okhsunrog/vpnhide/issues/368) reports
an active legacy VPN type while the modern network reports Wi-Fi. This
comparison is distinct from both synchronous versus callback agreement
and the legacy query for the VPN type. The [host regression](../../lsposed/app/src/test/kotlin/dev/okhsunrog/vpnhide/NetworkViewDataTest.kt)
reproduces the contradiction for connected and disconnected legacy replies.

Repeated the tag's synchronous network view in the separate test app with
2.0 APK `6a0a24f4` and Core `d984b991`. With the ordinary Wi-Fi network,
31 comparisons agreed. These include protected and unprotected controls,
with and without the local VPN. An unprotected VPN reported Wi-Fi **and**
VPN in the modern view and Wi-Fi in the legacy view. Agreement alone is
therefore insufficient to establish hiding.

With an explicitly empty underlying network list or no physical connection,
27 samples lacked the legacy answer and the comparison was inapplicable.
There were no contradictions on this phone. The issue remains open. In two
additional series with VPN Hide itself routed, the autonomous suite passed
22 of 22 five times with an empty underlying list and four times in airplane
mode without Wi-Fi. Those nine results cover the synthetic suite. The
active legacy comparison remains part of the separate network view.

## Final Pixel series

Installed the ordinary development APK and full Core ZIP from `1118fc87`,
verified their installed hashes and kept the original provider, KPM and
settings. The automatic run and the next 76 requests all finished with 22/22.
The automatic run was already published when read, so only requests were timed.

| Conditions | Requests | Median, ms |
| --- | ---: | ---: |
| Wi-Fi with worker timing logs | 12 | 3214 |
| Warm-up | 2 | 3236 |
| Wi-Fi without VPN | 20 | 3272 |
| Airplane mode without Wi-Fi | 10 | 3214 |
| Wi-Fi restored | 2 | 3191 |
| Test VPN excludes VPN Hide | 10 | 3176 |
| Test VPN includes VPN Hide | 20 | 3202 |

In separate twelve-run Wi-Fi series the median duration from the first
Java phase to the final response went from 2337 ms on APK `6a0a24f4` and
Core `d984b991` to 1947 ms on the final pair. The full request went from
3554 to 3214 ms. Identical fixture text now reuses its decoded value,
with independent checks of the current file and lease on each use.
These numbers describe one phone and include normal run-to-run variation.
