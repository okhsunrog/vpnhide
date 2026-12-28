# Collect a debug report

Use **Settings → Debugging**. Choose a snapshot for a configuration or module
problem, or a recording for a problem that happens while using another app.

## Snapshot: what is happening now

1. Review the last self-test result. Tap **Retry** only if you want a new run.
2. Tap **Collect debug log**. **Verbose logs** is on by default. Turn it off for a smaller snapshot without logs.
3. **Installed-app list** starts off each time. With verbose logs enabled, you can include the installed packages, UIDs and profile names for this report only.
4. Review the suggested kernel and Java attachments. You can change them under **Additional settings**.
5. Tap **Export**, then save or share the ZIP.

Export reads the retained Core evidence, including incomplete runs and infrastructure
errors. It works independently of your VPN and split-tunnel settings.

## Recording: reproduce a problem in another app

1. In **Settings → Debugging**, use **Start recording** before reproducing the issue.
2. Switch to the target app, force-stop/reopen it if needed, and reproduce the problem.
3. Return to VPN Hide, stop recording, then save or share the resulting file.
4. In the report, describe the expected and actual behavior, the target app/version,
   the approximate time of the failure, and whether that app was inside the VPN tunnel.

Verbose export temporarily enables logging during collection. It cannot recover
details that were never logged. To capture a problem in another app, start
recording before the problem occurs.

**Debug logging** in **Settings → For developers** is useful when continuous logging
outside a capture is requested. Enable it before reproducing, and turn it off
when finished. A capture restores the logging state it found beforehand.

## Choose what to share

Include the full installed-app list only when requested. For a recording,
stop as soon as you reproduce the problem.

The report includes configuration, module states and diagnostic results. Verbose
capture adds logs and network/system details. Omitting the full app list does
not remove configured package names or every app/network detail from logs.

Use the contact links in the app to agree on a support channel and send the
archive to the developer instead of posting it publicly. This limits who receives
the data; it does not make the report anonymous. Attach the diagnostic report
when reporting a problem: its logs and state are needed to investigate the cause.
