# Historical evidence and proposals

## December 2026 experiments

- [Java hooks and self-test coverage since 1.3.1, Pixel and QEMU cold starts (Russian)](2026-12-31-java-hook-coverage.md)
- [GKI symbol versions and DDK loader tests](2026-12-28-gki-ddk.md)
- [Android self-test coverage and timing since 1.3.1](2026-12-28-android-network-self-test.md)
- [Zygisk directory and Core service startup](2026-12-28-zygisk-service-startup.md)
- [Managed Zygisk activation, updates and self-tests](2026-12-28-zygisk-runtime.md)

## Pre-review snapshot · 15 December 2026

These source-pinned records preserve earlier details and historical limitations.
Use the [decision index](../rfcs/README.md) for design and the [work index](../../ROADMAP.md)
for status.

- [Roadmap before the review](2026-12-15-ROADMAP.md)
- [Architecture review, Save measurements and recovery cases](2026-12-15-architecture-review.md)
- [Core implementation and hardening history](2026-12-15-core-architecture.md)
- [Diagnostic collectors, tests and qualification history](2026-12-15-diagnostics.md)

## Earlier records

These dated documents preserve implementation history, audits, experiments and
unapproved ideas. Their old status, commands, UI and test counts are historical.
They are not the current work index or authority to implement a reopened design.

- [Integrated kmod TUN twin run](2026-11-29-core-tun-twin.md)
- [kmod VFS follow-up qualification](2026-11-29-kmod-vfs-qualification.md)
- [Cuttlefish kmod VFS inlining](2026-11-29-cuttlefish-kmod-vfs-inlining.md): exact kernel disassembly and live trace of the filesystem coverage gap.
- [Native TUN twin qualification](2026-11-29-native-twin-qualification.md): full Linux reference comparison against RAW and native Android Cuttlefish runs.
- [QEMU non-target UID and route twin qualification](2026-11-28-qemu-non-target-and-route-twin.md): scoped Linux backend checks and comparison against RAW on reference kmod.
- [Diagnostic coverage matrix qualification](2026-11-26-diagnostic-coverage-matrix.md): LSPosed-only Android KVM runs, missing-hook control and ARM64 TCG limits; native control replacement remains pending.
- [KPM NULL-ifconf qualification](2026-11-03-kpm-ifconf-qualification.md)
- [Owned UP route prototype](2026-11-03-native-route-prototype.md)
- [Controlled interface-path lookup qualification](2026-11-03-native-filesystem-fixture-qualification.md)
- [Capture logging limits across suspend](2026-11-03-capture-boot-clock-qualification.md)
- [KPM lock lifetime and shared owner](2026-11-03-kpm-lock-lifetime.md)
- [Maintenance lock lifetime under fork](2026-11-03-maintenance-lock-lifetime.md)
- [Shared PackageManager package/UID codec](2026-11-03-package-inventory-codec.md)
- [Shared snapshot codec and validation](2026-11-03-shared-probe-frames.md)
- [GKI modpost qualification experiment](2026-11-03-gki-modpost-qualification.md)
- [Current roadmap](../../ROADMAP.md)
- [Current contracts](../README.md)
- [RFC decisions](../rfcs/README.md)
- [Implementation history](2026-11-02-unified-core-implementation.md)
- [Previous roadmap and retained ideas](2026-11-02-ROADMAP.md)
- [Kotlin/Core audit](2026-11-02-kotlin-core-architecture-audit.md)
- [Host tooling record](2026-11-02-host-tooling-audit.md)
- [Prior state-transition contract](2026-11-02-app-state-transitions.md)
- [State-transition history](2026-11-02-app-state-transitions-history.md)
- [Old observations/VPN listener contract](2026-11-02-core-2.0-observations.md)
- [Activator cutover history](2026-11-02-core-2.0-activator-cutover.md)
- [Hardening plan](2026-11-02-core-v2-hardening-plan.md)
- [Earlier state design](2026-11-02-app-state-design.md)
- [Device validation at the time](2026-11-02-vpn-poll-device-validation.md)
- [UI review](2026-11-02-ui-state-presentation-review.md)
- [Diagnostics analysis](2026-11-02-diagnostics-state-analysis.md)
- [Builtin integration audit](2026-11-02-builtin-app-integration-audit.md)
- [Setup wizard proposal](2026-11-02-setup-wizard-design.md)
- [Release-candidate proposal](2026-11-02-release-candidates.md)

Archive dates identify the documentation reorganization. Original source pins and
assessment dates remain in the documents; an archive date does not claim a fresh
device test. Code links use retained repository snapshots where available.

- [Diagnostic worker ABI launcher source review](2026-11-03-diagnostic-worker-abi-launch.md): instrumentation restarts the target package; not a mixed-ABI implementation or device proof.
- [Suspend-aware diagnostic deadline qualification](2026-11-03-diagnostic-deadline-qualification.md): Core boot-time authority, retained evidence and inherited framework expiration.
- [KPM RAW lifecycle source review](2026-11-03-kpm-raw-lifecycle-review.md): disabled quarantined prototype; unresolved runtime control/unload lifetime, not device acceptance.
- [Clean `21cd31ee` bundle and unsigned APK](2026-11-03-clean-bundle-21cd31ee.md): seven fresh qualified KMI payloads, both Core/Zygisk ABIs, full assembly, R8 and scoped startup regression; no production signing or device acceptance.
- [Controlled interface-directory qualification](2026-11-03-native-directory-fixture-qualification.md): six libc/direct-getdents64 sysfs/proc-sys controls, real RAW/protected QEMU and retained evidence; stat/access/open and Android acceptance remain separate.
- [Historical mixed bundle guide](2026-11-03-debug-bundle-legacy-reference.md): source-pinned old report/gate/verdict instructions for historical bundles; the current guide uses retained Core evidence.
- [Inert managed projection preparation](2026-11-04-managed-projection-preparation.md): shared closed format, sealed Root preparation and exact readback; production dispatch/boot controller remains incomplete.
- [Managed projection journal and recovery](2026-11-04-projection-journal.md): immutable receipts, before-effect dispatch and physical readback; public choice/bootstrap remains unconnected.
