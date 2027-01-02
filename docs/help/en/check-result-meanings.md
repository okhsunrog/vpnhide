# What each diagnostic result means

Tap a check to see what the test process observed. **Open guide** goes to
the article for that check. You can run the test with your VPN off and
without changing split tunneling.

## How to read the result

- **Hidden** — the test process could not see this VPN signal. The check passed.
- **Protected by Android** — the system restricted access. For example, Android
  may prevent apps from binding a socket to a network interface. The test
  confirmed that the restriction works. This counts as a pass. No action is needed.
- **Detected** — the test process saw a VPN signal. Check Java and Core on the
  Dashboard. If the signal remains visible after you address any setup issues,
  [collect a report](collect-report.md).
- **Checking…** — Core is still gathering data. You can leave this screen.
- **Could not verify** — the available information was inconclusive. Android
  may have timed out or denied a request without enough evidence to confirm
  protection. Retry the test. Save a report if the problem persists.

## Why some checks do not count

Checks for optional features that are off are omitted from the list.
For example, [VPN path hiding](experimental-protection.md) is off by default.
Enabling it adds two folder checks. **Passed 20 of 20** means all checks in
the current test plan passed.

**Skipped** means a component required for this check is missing or inactive.
Read the reason under the check and review Java and Core on the Dashboard.
The remaining checks cannot confirm that the missing component works.

**Not available here** means the test needs a different Android version.
For example, the PendingIntent check requires Android 12 or later. No settings
need to change.

A check may use several ways of reading the same information. With Zygisk,
the result covers calls through the library. It excludes direct system calls.
[Compare native backends](choosing-native.md).

## Retained evidence

You may see **Previous results** when Core disconnects or conditions change.
Check the Core connection on the Dashboard and wait for an updated result.
A detected signal remains in the report even if another check was interrupted.
If Core is still removing temporary test data, wait before retrying.

The test covers the test process. Check your selection in Hiding and restart
the selected app after saving changes. See [What diagnostics checks](what-the-check-proves.md)
and [Saving and applying](saving-applying.md).
