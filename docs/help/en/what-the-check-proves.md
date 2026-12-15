# What the self-test checks

Core creates temporary test objects and checks what a protected test process
can see. For example, the test can check that an ordinary interface remains
visible while the test VPN interface is hidden. You can leave your VPN off
or keep VPN Hide outside the tunnel.

Opening the app shows the retained result. Select **Retry** to request a new
run. You do not need to keep this screen open.

## What evidence proves

A check needs a valid comparison. An empty answer alone cannot establish
success. A timeout in another check does not erase an observed leak.
The expected checks depend on the backend, Android version and enabled
features. A run can cover Java and Ports without testing a native backend.
See [Result meanings](check-result-meanings.md).

## Scope and limits

A successful result applies to the tested process and configuration.
Verify that you selected the intended app and saved your changes. A running
app may still be using earlier settings. The test does not check the route
or public IP of another app. If an app still refuses to work, include its
version and steps to reproduce in a [report](collect-report.md).
