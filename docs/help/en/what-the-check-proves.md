# What the self-test checks

Core creates temporary test objects and checks what a protected test process
can see. For example, the test can check that an ordinary interface remains
visible while the test VPN interface is hidden. You can leave your VPN off
or keep VPN Hide outside the tunnel.

The Dashboard shows the latest result. Tap **Checks** to see individual
results and **Retry** to request another run. You can close the screen.
Tap **Java** or **Core** for component details. **Ready to use** means the
self-test passed and you still need to choose apps in **Hiding**.

Opening the app, editing another app’s settings or switching logging on and
off does not request another test. Core runs it again when the backend or
the set of checks changes.

## What evidence proves

A check needs a valid comparison. An empty answer alone cannot establish
success. A timeout in another check does not erase an observed leak.
The expected checks depend on the backend, Android version and enabled
features. A run can cover Java and Ports without testing a native backend.
See [Result meanings](check-result-meanings.md).

The network list, capabilities and link properties have separate results.
The list check also asks Android for a VPN network by type. The capabilities
check looks for a VPN-specific object even when the flags look ordinary.
The default network check compares the active network reported by the
legacy and modern Android APIs. An inactive VPN in the list of supported
network types is normal.
The test checks the NOT_VPN flag and the routes on two test networks.
For each of these networks it compares callback data with direct responses
from Android. A mismatch means the answers disagree. The details distinguish
this from seeing a test VPN signal. Your actual routes stay unchanged.

## Scope and limits

A successful result applies to the tested process and configuration.
Verify that you selected the intended app and saved your changes. A running
app may still be using earlier settings. The test does not check the route
or public IP of another app. If an app still refuses to work, include its
version and steps to reproduce in a [report](collect-report.md).
