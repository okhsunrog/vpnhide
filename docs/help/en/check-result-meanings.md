# What each diagnostic result means

- **Verified** — the test confirmed the expected result with the necessary control observations.
- **Leak** — the protected test process saw the test signal. Another unfinished check does not cancel that result.
- **Unverified** — the test did not obtain enough information. A timeout alone does not mean a leak.
- **Blocked by Android** — the system restricts access. The socket check passes when Android consistently denies binding to both test VPN and ordinary interfaces. Other restrictions can leave a check unverified.
- **Infrastructure failure** — Core could not finish the run. Check the stated reason before retrying.
- **Cleanup incomplete** — Core cannot confirm that temporary resources have been removed. This can delay a new run.
- **Outside scope** — the selected backend or enabled features do not cover this
  reader. For example, direct syscalls bypass Zygisk's libc hooks. The limitation
  stays visible even when the covered libc check succeeds.
- **Not applicable** — this platform has no supported scenario, such as
  PendingIntent on Android 9–11. Excluded readers do not affect the verdict.

## Retained evidence

Earlier evidence can remain visible while offline, after config changes or after
an interrupted attempt. Its currentness and source context qualify what it proves.
Reconnect to Core or resolve an unknown operation before interpreting it as current.

There is no requirement to turn on a VPN or add VPN Hide to a split-tunnel list.
Dashboard availability is independent of those settings. A current worker result
also does not certify old game processes; restart the target app after Save.

See [What diagnostics checks](what-the-check-proves.md) and
[Saving and applying](saving-applying.md).
